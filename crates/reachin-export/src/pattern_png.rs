//! Import only checked data planes. Paths never participate in sampling or export.
use png::ColorType;
use reachin_core::pattern_layer::{
    AssetKind, MaskAsset, MaskEncoding, PatternLayers, preview::AssetSampler,
};
use sha2::{Digest, Sha256};
use std::{collections::BTreeMap, fs, io::Read, path::Path, rc::Rc};

const MIB: usize = 1024 * 1024;
const RESOURCE_VERSION: &str = "png-mask-v1";

struct Image {
    original: Vec<u8>,
    pixels: Vec<u8>,
    width: usize,
    height: usize,
    color: ColorType,
}

// Restrict V1 to bare static PNGs. In particular no animation, transparency
// keys, profiles or compressed metadata. png checks CRC and the image stream.
fn check_chunks(bytes: &[u8]) -> Result<Vec<u8>, String> {
    let Some(mut tail) = bytes.strip_prefix(b"\x89PNG\r\n\x1a\n") else {
        return Err("invalid PNG signature".into());
    };
    let mut idat = Vec::with_capacity(bytes.len());
    for i in 0..4096 {
        if tail.len() < 12 {
            return Err("truncated PNG".into());
        }
        let len = u32::from_be_bytes(tail[..4].try_into().unwrap()) as usize;
        if len > tail.len() - 12 {
            return Err("truncated PNG chunk".into());
        }
        match &tail[4..8] {
            b"IHDR" if i == 0 && len == 13 => {}
            b"IDAT" if i > 0 => idat.extend_from_slice(&tail[8..8 + len]),
            b"IEND" if !idat.is_empty() && len == 0 && tail.len() == 12 => return Ok(idat),
            chunk => {
                return Err(format!(
                    "unsupported or misplaced PNG chunk {:?}",
                    String::from_utf8_lossy(chunk)
                ));
            }
        }
        tail = &tail[12 + len..];
    }
    Err("PNG exceeds 4096 chunks".into())
}

// png can finish the requested rows without detecting surplus decompressed
// bytes. Check the whole first zlib stream with space for one overflow byte.
// Raw IDAT bytes after that stream do not count as filtered image data.
fn check_scanlines(
    idat: &[u8],
    width: usize,
    height: usize,
    color: ColorType,
) -> Result<(), String> {
    let expected = width
        .checked_mul(color.samples())
        .and_then(|row| row.checked_add(1))
        .and_then(|row| row.checked_mul(height))
        .ok_or("PNG scanline size overflow")?;
    let mut filtered = vec![
        0;
        expected
            .checked_add(1)
            .ok_or("PNG scanline size overflow")?
    ];
    let mut zlib = fdeflate::Decompressor::new();
    let (_, produced) = zlib
        .read(idat, &mut filtered, 0, true)
        .map_err(|e| format!("invalid PNG zlib stream: {e:?}"))?;
    if produced != expected {
        return Err("incorrect PNG filtered scanline length".into());
    }
    if !zlib.is_done() {
        return Err("incomplete PNG zlib stream".into());
    }
    Ok(())
}

impl Image {
    fn decode(original: Vec<u8>) -> Result<Self, String> {
        let idat = check_chunks(&original)?;
        let mut decoder = png::Decoder::new(original.as_slice());
        decoder.ignore_checksums(false);
        decoder.set_limits(png::Limits { bytes: 8 * MIB });
        let header = decoder.read_header_info().map_err(|e| e.to_string())?;
        let (width, height, color) = (
            header.width as usize,
            header.height as usize,
            header.color_type,
        );
        if width > 2048 || height > 2048 || width * height > MIB {
            return Err("PNG exceeds 2048 per axis or 1048576 pixels".into());
        }
        if header.interlaced
            || header.bit_depth != png::BitDepth::Eight
            || !matches!(
                color,
                ColorType::Grayscale | ColorType::GrayscaleAlpha | ColorType::Rgb | ColorType::Rgba
            )
        {
            return Err("expected non-interlaced 8-bit Gray, GrayAlpha, RGB or RGBA PNG".into());
        }
        check_scanlines(&idat, width, height, color)?;
        drop(idat);
        let mut reader = decoder.read_info().map_err(|e| e.to_string())?;
        let mut pixels = vec![0; reader.output_buffer_size()];
        reader.next_frame(&mut pixels).map_err(|e| e.to_string())?;
        reader.finish().map_err(|e| e.to_string())?;
        Ok(Self {
            original,
            pixels,
            width,
            height,
            color,
        })
    }

    fn plane(&self, encoding: MaskEncoding) -> Result<Plane, String> {
        match (encoding, self.color) {
            (MaskEncoding::LinearGray, ColorType::Grayscale | ColorType::GrayscaleAlpha) => {
                Ok(Plane::Data(0))
            }
            (MaskEncoding::LinearAlpha, ColorType::GrayscaleAlpha | ColorType::Rgba) => {
                Ok(Plane::Data(self.color.samples() - 1))
            }
            (MaskEncoding::SrgbLuminanceV1, ColorType::Rgb | ColorType::Rgba) => Ok(Plane::Srgb),
            (MaskEncoding::LinearRgbLuminanceV1, ColorType::Rgb | ColorType::Rgba) => {
                Ok(Plane::LinearRgb)
            }
            (_, ColorType::Rgb) => Err(format!(
                "{encoding:?} unavailable on RGB PNG (no RGB luminance fallback)"
            )),
            _ => Err(format!(
                "{encoding:?} requires a matching explicit PNG channel, got {:?}",
                self.color
            )),
        }
    }
}

fn filename(hash: &str) -> String {
    format!("{RESOURCE_VERSION}-{hash}.png")
}

fn read(path: &Path, hash: &str) -> Result<Vec<u8>, String> {
    let meta = fs::symlink_metadata(path)
        .map_err(|e| format!("external mask unavailable {}: {e}", path.display()))?;
    if !meta.is_file() {
        return Err("expected regular PNG file".into());
    }
    let mut bytes = Vec::new();
    fs::File::open(path)
        .and_then(|f| f.take((4 * MIB + 1) as u64).read_to_end(&mut bytes))
        .map_err(|e| e.to_string())?;
    if bytes.len() > 4 * MIB {
        return Err("PNG exceeds 4 MiB".into());
    }
    if Sha256::digest(&bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect::<String>()
        != hash
    {
        return Err("PNG SHA-256 mismatch".into());
    }
    Ok(bytes)
}

#[derive(Default)]
pub struct PngMasks(BTreeMap<String, Rc<Image>>);

impl PngMasks {
    /// Reopen a self-contained layer document without external path overrides.
    pub fn retained(doc: &PatternLayers, path: &Path) -> Result<Self, String> {
        let mut masks = Self::default();
        masks.load(doc, path, &BTreeMap::new())?;
        Ok(masks)
    }

    /// Verify exact declared resources before replacing the current inputs.
    /// Explicit path overrides are an authoring utility, never part of a package.
    pub fn load(
        &mut self,
        doc: &PatternLayers,
        path: &Path,
        paths: &BTreeMap<&str, &Path>,
    ) -> Result<(), String> {
        if paths.keys().any(|hash| !doc.assets().iter().any(|a| &a.content_sha256 == hash)) {
            return Err("unknown PNG mapping".into());
        }
        let mut next = Self::default();
        let mut total = 0;
        for asset in doc.assets() {
            if asset.kind != AssetKind::PngMask {
                return Err(format!("unsupported mask kind {:?}", asset.kind));
            }
            let hash = &asset.content_sha256;
            if !next.0.contains_key(hash) {
                let sibling = path.with_file_name(filename(hash));
                let file = paths.get(hash.as_str()).copied().unwrap_or(&sibling);
                let bytes = read(file, hash).map_err(|e| format!("{:?}: {e}", asset.key))?;
                let image = match self.0.get(hash) {
                    Some(old) => Rc::clone(old),
                    None => {
                        Rc::new(Image::decode(bytes).map_err(|e| format!("{:?}: {e}", asset.key))?)
                    }
                };
                total += image.original.len() + image.pixels.len();
                if total > 32 * MIB {
                    return Err("PNG resources exceed 32 MiB".into());
                }
                next.0.insert(hash.clone(), image);
            }
            next.0[hash]
                .plane(asset.encoding)
                .map_err(|e| format!("{:?}: {e}", asset.key))?;
        }
        *self = next;
        Ok(())
    }

    pub(crate) fn dimensions(&self, asset: &MaskAsset) -> Result<[u32; 2], String> {
        let image = self.0.get(&asset.content_sha256).ok_or("missing verified PNG")?;
        Ok([image.width as u32, image.height as u32])
    }

    pub fn files(&self) -> impl Iterator<Item = (String, &[u8])> {
        self.0
            .iter()
            .map(|(hash, img)| (filename(hash), img.original.as_slice()))
    }
}

impl AssetSampler for PngMasks {
    fn version(&self) -> &'static str {
        "png-mask-v1+rgb-luminance-v1"
    }
    fn sample(&self, asset: &MaskAsset, uv: [f64; 2]) -> Result<f32, String> {
        let image = self
            .0
            .get(&asset.content_sha256)
            .ok_or("missing verified PNG")?;
        let index = |q: f64, n: usize| ((q * n as f64) as usize).min(n - 1);
        let pixel = index(uv[1], image.height) * image.width + index(uv[0], image.width);
        let start = pixel * image.color.samples();
        Ok(image
            .plane(asset.encoding)?
            .coverage(&image.pixels[start..]))
    }
}

// Cache unmodified samples by file digest. Encoding belongs to the asset,
// so two sides can interpret a single RGBA resource independently.
enum Plane {
    Data(usize),
    Srgb,
    LinearRgb,
}

impl Plane {
    fn coverage(self, pixel: &[u8]) -> f32 {
        // Rec.709 weights in linear light. Alpha never scales luminance.
        let weighted = |r: u64, g: u64, b: u64| 2126 * r + 7152 * g + 722 * b;
        match self {
            Self::Data(i) => pixel[i] as f32 / 255.0,
            Self::LinearRgb => {
                let [r, g, b] = [pixel[0], pixel[1], pixel[2]].map(u64::from);
                (weighted(r, g, b) as f64 / 2_550_000.0) as f32
            }
            Self::Srgb => {
                let [r, g, b] =
                    [pixel[0], pixel[1], pixel[2]].map(|v| SRGB_LINEAR[v as usize] as u64);
                (weighted(r, g, b) as f64 / 10_000_000_000_000.0) as f32
            }
        }
    }
}

// Frozen v1 table avoids platform-dependent powf at sample time.
// x = byte / 255. Round 1e9 * (x / 12.92 if x <= 0.04045,
// otherwise ((x + 0.055) / 1.055)^2.4) to the nearest integer.
#[rustfmt::skip]
const SRGB_LINEAR: [u32; 256] = [
    0, 303527, 607054, 910581, 1214108, 1517635, 1821162, 2124689,
    2428216, 2731743, 3035270, 3346536, 3676507, 4024717, 4391442, 4776953,
    5181517, 5605392, 6048833, 6512091, 6995410, 7499032, 8023193, 8568126,
    9134059, 9721217, 10329823, 10960094, 11612245, 12286488, 12983032, 13702083,
    14443844, 15208514, 15996293, 16807376, 17641954, 18500220, 19382361, 20288563,
    21219010, 22173885, 23153366, 24157632, 25186860, 26241222, 27320892, 28426040,
    29556834, 30713444, 31896033, 33104767, 34339807, 35601315, 36889450, 38204372,
    39546235, 40915197, 42311411, 43735029, 45186204, 46665086, 48171824, 49706566,
    51269458, 52860647, 54480276, 56128490, 57805430, 59511238, 61246054, 63010018,
    64803267, 66625939, 68478170, 70360096, 72271851, 74213568, 76185381, 78187422,
    80219820, 82282707, 84376212, 86500462, 88655586, 90841711, 93058963, 95307467,
    97587347, 99898728, 102241733, 104616484, 107023103, 109461711, 111932428, 114435374,
    116970668, 119538428, 122138772, 124771818, 127437680, 130136477, 132868322, 135633330,
    138431615, 141263291, 144128471, 147027266, 149959790, 152926152, 155926464, 158960835,
    162029376, 165132195, 168269400, 171441101, 174647404, 177888416, 181164244, 184474995,
    187820772, 191201683, 194617830, 198069320, 201556254, 205078736, 208636870, 212230757,
    215860500, 219526200, 223227957, 226965874, 230740049, 234550582, 238397574, 242281122,
    246201327, 250158285, 254152094, 258182853, 262250658, 266355605, 270497791, 274677312,
    278894263, 283148740, 287440838, 291770650, 296138271, 300543794, 304987314, 309468923,
    313988713, 318546778, 323143209, 327778098, 332451536, 337163615, 341914425, 346704056,
    351532600, 356400144, 361306780, 366252596, 371237680, 376262123, 381326011, 386429434,
    391572478, 396755231, 401977780, 407240212, 412542613, 417885071, 423267670, 428690497,
    434153636, 439657174, 445201195, 450785783, 456411023, 462077000, 467783796, 473531496,
    479320183, 485149940, 491020850, 496932995, 502886458, 508881321, 514917665, 520995573,
    527115126, 533276404, 539479489, 545724461, 552011402, 558340390, 564711506, 571124829,
    577580440, 584078418, 590618841, 597201788, 603827339, 610495571, 617206562, 623960392,
    630757136, 637596874, 644479682, 651405637, 658374817, 665387298, 672443157, 679542470,
    686685312, 693871761, 701101892, 708375780, 715693501, 723055129, 730460740, 737910409,
    745404210, 752942217, 760524505, 768151147, 775822218, 783537792, 791297940, 799102738,
    806952258, 814846572, 822785754, 830769877, 838799012, 846873232, 854992608, 863157213,
    871367119, 879622397, 887923118, 896269353, 904661174, 913098652, 921581856, 930110858,
    938685728, 947306537, 955973353, 964686248, 973445290, 982250550, 991102097, 1000000000,
];

#[test]
fn srgb_v1_table_matches_transfer_function() {
    for (byte, value) in SRGB_LINEAR.into_iter().enumerate() {
        let x = byte as f64 / 255.0;
        let linear = if x <= 0.04045 {
            x / 12.92
        } else {
            ((x + 0.055) / 1.055).powf(2.4)
        };
        assert_eq!(value, (linear * 1e9).round() as u32, "byte {byte}");
    }
}
