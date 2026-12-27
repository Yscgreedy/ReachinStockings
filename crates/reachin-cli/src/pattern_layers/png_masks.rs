//! Import only checked data planes. Paths never participate in sampling or export.
use png::ColorType;
use reachin_core::pattern_layer::{
    AssetKind, MaskAsset, MaskEncoding, PatternLayers, preview::AssetSampler,
};
use sha2::{Digest, Sha256};
use std::{collections::BTreeMap, fs, io::Read, path::Path, rc::Rc};

const MIB: usize = 1024 * 1024;
const VERSION: &str = "png-mask-v1";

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
                ColorType::Grayscale | ColorType::GrayscaleAlpha | ColorType::Rgba
            )
        {
            return Err(
                "expected non-interlaced 8-bit Gray, GrayAlpha or RGBA PNG (no RGB luminance)"
                    .into(),
            );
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

    fn channel(&self, encoding: MaskEncoding) -> Result<usize, String> {
        match (encoding, self.color) {
            (MaskEncoding::LinearGray, ColorType::Grayscale | ColorType::GrayscaleAlpha) => Ok(0),
            (MaskEncoding::LinearAlpha, ColorType::GrayscaleAlpha | ColorType::Rgba) => {
                Ok(self.color.samples() - 1)
            }
            _ => Err(format!(
                "{encoding:?} requires a matching explicit PNG channel, got {:?}",
                self.color
            )),
        }
    }
}

fn filename(hash: &str) -> String {
    format!("{VERSION}-{hash}.png")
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
pub(super) struct Masks(BTreeMap<String, Rc<Image>>);

impl Masks {
    pub(super) fn load<'a>(
        &mut self,
        doc: &PatternLayers,
        path: &str,
        args: &mut std::iter::Peekable<impl Iterator<Item = &'a str>>,
    ) -> Result<(), String> {
        let mut paths = BTreeMap::new();
        while args.next_if_eq(&"--png").is_some() {
            let hash = args.next().ok_or("missing PNG SHA-256")?;
            let file = args.next().ok_or("missing PNG path")?;
            if !doc.assets().iter().any(|a| a.content_sha256 == hash)
                || paths.insert(hash, Path::new(file)).is_some()
            {
                return Err("unknown or duplicate PNG mapping".into());
            }
        }
        let mut next = Self::default();
        let mut total = 0;
        for asset in doc.assets() {
            if asset.kind != AssetKind::PngMask {
                return Err(format!("unsupported mask kind {:?}", asset.kind));
            }
            let hash = &asset.content_sha256;
            if !next.0.contains_key(hash) {
                let sibling = Path::new(path).with_file_name(filename(hash));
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
                .channel(asset.encoding)
                .map_err(|e| format!("{:?}: {e}", asset.key))?;
        }
        *self = next;
        Ok(())
    }

    pub(super) fn files(&self) -> impl Iterator<Item = (String, &[u8])> {
        self.0
            .iter()
            .map(|(hash, img)| (filename(hash), img.original.as_slice()))
    }
}

impl AssetSampler for Masks {
    fn version(&self) -> &'static str {
        VERSION
    }
    fn sample(&self, asset: &MaskAsset, uv: [f64; 2]) -> Result<f32, String> {
        let image = self
            .0
            .get(&asset.content_sha256)
            .ok_or("missing verified PNG")?;
        let index = |q: f64, n: usize| ((q * n as f64) as usize).min(n - 1);
        let pixel = index(uv[1], image.height) * image.width + index(uv[0], image.width);
        Ok(
            image.pixels[pixel * image.color.samples() + image.channel(asset.encoding)?] as f32
                / 255.0,
        )
    }
}
