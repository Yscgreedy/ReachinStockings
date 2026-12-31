use std::{
    env, fs,
    io::{BufWriter, ErrorKind, Write},
    path::{Path, PathBuf},
    process::ExitCode,
};

use reachin_core::{LightingPreset, Recipe};
use reachin_gpu::{
    OrbitCamera,
    renderer::{OpticalDiagnosticPair, capture_optical_diagnostic_pair},
};
use serde::{Deserialize, Serialize};
use serde_json::json;

#[path = "optical_diagnostic/linear.rs"]
mod linear;

const USAGE: &str =
    "Usage: optical_diagnostic [--linear-backplate] <recipe.rsk.json> <capture.json> <new-output-dir>";

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Capture {
    width: u32,
    height: u32,
    camera: Camera,
    lighting: Vec<LightingPreset>,
    regions: Vec<Region>,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Camera {
    target_m: [f32; 3],
    yaw_rad: f32,
    pitch_rad: f32,
    distance_m: f32,
}

impl From<&Camera> for OrbitCamera {
    fn from(camera: &Camera) -> Self {
        Self {
            target: camera.target_m.into(),
            yaw: camera.yaw_rad,
            pitch: camera.pitch_rad,
            distance: camera.distance_m,
        }
    }
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Region {
    label: String,
    x: u32,
    y: u32,
    width: u32,
    height: u32,
}

impl Capture {
    fn validate(&self) -> Result<(), &'static str> {
        if !(64..=1024).contains(&self.width) || !(64..=1024).contains(&self.height) {
            return Err("Capture dimensions must be 64..=1024");
        }
        if self.lighting.is_empty() || self.lighting.len() > LightingPreset::ALL.len() {
            return Err("Select one to six native lighting presets");
        }
        for (index, light) in self.lighting.iter().enumerate() {
            if self.lighting[..index].contains(light) {
                return Err("Lighting presets must be distinct");
            }
        }
        if !(1..=16).contains(&self.regions.len()) {
            return Err("Specify one to sixteen regions");
        }
        for (index, region) in self.regions.iter().enumerate() {
            if region.label.trim().is_empty()
                || region.label.len() > 64
                || self.regions[..index]
                    .iter()
                    .any(|r| r.label == region.label)
            {
                return Err("Region labels must be nonempty, distinct and at most 64 bytes");
            }
            if region.width == 0
                || region.height == 0
                || region.x.saturating_add(region.width) > self.width
                || region.y.saturating_add(region.height) > self.height
            {
                return Err("Regions must be nonempty and inside the capture");
            }
        }
        Ok(())
    }
}

#[derive(Debug, PartialEq, Serialize)]
struct RegionStats<'a> {
    label: &'a str,
    pixel_count: u32,
    changed_rgb_pixels: u32,
    bare_mean_srgb_codes: [f64; 3],
    stocking_mean_srgb_codes: [f64; 3],
    mean_delta_srgb_codes: [f64; 3],
}

fn compare_region<'a>(
    pair: &OpticalDiagnosticPair,
    image_width: u32,
    region: &'a Region,
) -> RegionStats<'a> {
    let mut changed_rgb_pixels = 0;
    let mut bare_sum = [0u32; 3];
    let mut stocking_sum = [0u32; 3];
    for y in region.y..region.y + region.height {
        for x in region.x..region.x + region.width {
            let start = ((y * image_width + x) * 4) as usize;
            let bare = &pair.bare_rgba[start..start + 3];
            let stocking = &pair.stocking_rgba[start..start + 3];
            changed_rgb_pixels += u32::from(bare != stocking);
            for channel in 0..3 {
                bare_sum[channel] += u32::from(bare[channel]);
                stocking_sum[channel] += u32::from(stocking[channel]);
            }
        }
    }
    let pixel_count = region.width * region.height;
    let bare_mean = bare_sum.map(|sum| f64::from(sum) / f64::from(pixel_count));
    let stocking_mean = stocking_sum.map(|sum| f64::from(sum) / f64::from(pixel_count));
    RegionStats {
        label: &region.label,
        pixel_count,
        changed_rgb_pixels,
        bare_mean_srgb_codes: bare_mean,
        stocking_mean_srgb_codes: stocking_mean,
        mean_delta_srgb_codes: std::array::from_fn(|i| stocking_mean[i] - bare_mean[i]),
    }
}

fn write_png(
    path: &Path,
    width: u32,
    height: u32,
    rgba: &[u8],
) -> Result<(), Box<dyn std::error::Error>> {
    let mut encoder = png::Encoder::new(BufWriter::new(fs::File::create_new(path)?), width, height);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    encoder.set_source_srgb(png::SrgbRenderingIntent::RelativeColorimetric);
    let mut writer = encoder.write_header()?;
    writer.write_image_data(rgba)?;
    writer.finish()?;
    Ok(())
}

fn run(
    recipe_path: &Path,
    config_path: &Path,
    output: &Path,
    linear_backplate: bool,
) -> Result<(), Box<dyn std::error::Error>> {
    match output.symlink_metadata() {
        Err(e) if e.kind() == ErrorKind::NotFound => {}
        Ok(_) => return Err("Output directory already exists".into()),
        Err(e) => return Err(e.into()),
    }
    let authored_recipe = fs::read_to_string(recipe_path)?;
    let recipe = Recipe::from_json(&authored_recipe)?;
    let config: Capture = serde_json::from_str(&fs::read_to_string(config_path)?)?;
    config.validate()?;
    let instance =
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env());
    let adapter = pollster::block_on(instance.request_adapter(&Default::default()))
        .map_err(|e| format!("Optical diagnostic requires a wgpu adapter: {e}"))?;
    let (device, queue) = pollster::block_on(adapter.request_device(&Default::default()))?;
    if linear_backplate {
        return linear::run(
            &device, &queue, &adapter.get_info(), &authored_recipe, config, output,
        );
    }
    let mut captures = Vec::with_capacity(config.lighting.len());
    for (index, &light) in config.lighting.iter().enumerate() {
        let pair = capture_optical_diagnostic_pair(
            &device,
            &queue,
            recipe.clone(),
            (&config.camera).into(),
            light,
            config.width,
            config.height,
        )?;
        let name = format!("{:02}-{}", index + 1, light.label().to_ascii_lowercase());
        let bare_file = format!("{name}-bare.png");
        let stocking_file = format!("{name}-stocking.png");
        let regions: Vec<_> = config
            .regions
            .iter()
            .map(|region| compare_region(&pair, config.width, region))
            .collect();
        let entry = json!({
            "lighting": light,
            "bare_png": bare_file,
            "stocking_png": stocking_file,
            "regions": regions,
        });
        captures.push((bare_file, stocking_file, pair, entry));
    }
    fs::create_dir(output)?;
    for (bare_file, stocking_file, pair, _) in &captures {
        write_png(
            &output.join(bare_file),
            config.width,
            config.height,
            &pair.bare_rgba,
        )?;
        write_png(
            &output.join(stocking_file),
            config.width,
            config.height,
            &pair.stocking_rgba,
        )?;
    }
    let adapter = adapter.get_info();
    let manifest = json!({
        "schema": "reachin.optical-diagnostic.v1",
        "kind": "synthetic_studio_display_referred",
        "output": {
            "color_space": "sRGB",
            "code_values": "0..255 after Studio tone mapping",
            "exposure": "fixed per native lighting preset; presets may vary exposure, no automatic exposure",
            "fov_y_deg": 40
        },
        "controls": {
            "pose_and_body": "same recipe and shaped body mesh, static pose at t=0",
            "bare_control": "garment draw and analytic welt shadow omitted; static body indentation retained",
            "disabled": ["walking", "dynamics", "accessories", "depth_of_field", "bloom", "flyaway_fuzz", "debug_overlays"],
            "region_origin": "top-left; all pixels included"
        },
        "adapter": {
            "name": adapter.name,
            "backend": format!("{:?}", adapter.backend),
            "driver": adapter.driver,
            "driver_info": adapter.driver_info,
        },
        "capture": config,
        "pairs": captures.into_iter().map(|(_, _, _, entry)| entry).collect::<Vec<_>>()
    });
    let mut receipt = BufWriter::new(fs::File::create_new(output.join("optical-diagnostic.json"))?);
    serde_json::to_writer_pretty(&mut receipt, &manifest)?;
    writeln!(receipt)?;
    receipt.flush()?;
    Ok(())
}

fn main() -> ExitCode {
    let args: Vec<_> = env::args_os().skip(1).map(PathBuf::from).collect();
    if matches!(&args[..], [arg] if arg == Path::new("--help")) {
        println!("{USAGE}");
        return ExitCode::SUCCESS;
    }
    let (linear_backplate, paths) = match &args[..] {
        [flag, paths @ ..] if flag == Path::new("--linear-backplate") => (true, paths),
        paths => (false, paths),
    };
    let [recipe, config, output] = paths else {
        eprintln!("{USAGE}");
        return ExitCode::FAILURE;
    };
    match run(recipe, config, output, linear_backplate) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("Optical diagnostic failed: {e}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn region_rejects_overflow_outside_image() {
        let mut config: Capture = serde_json::from_str(r#"{
            "width": 128, "height": 128,
            "camera": {"target_m": [0, 0.5, 0], "yaw_rad": 0, "pitch_rad": 0, "distance_m": 1.5},
            "lighting": ["fashion_softbox"],
            "regions": [{"label": "shin", "x": 1, "y": 4, "width": 5, "height": 10}]
        }"#).unwrap();
        assert!(config.validate().is_ok());
        config.regions[0].width = u32::MAX;
        assert!(config.validate().is_err());
        config.regions[0].width = 5;
        config.lighting.push(config.lighting[0]);
        assert!(config.validate().is_err());
    }

    #[test]
    fn region_crops_rgb_and_ignores_alpha() {
        let pair = OpticalDiagnosticPair {
            bare_rgba: vec![99, 99, 99, 255, 10, 20, 30, 255, 10, 20, 30, 255, 99, 99, 99, 255],
            stocking_rgba: vec![0, 0, 0, 255, 8, 14, 34, 255, 10, 20, 30, 1, 0, 0, 0, 255],
        };
        let region = Region { label: "crop".into(), x: 1, y: 0, width: 2, height: 1 };
        assert_eq!(
            compare_region(&pair, 4, &region),
            RegionStats {
                label: "crop",
                pixel_count: 2,
                changed_rgb_pixels: 1,
                bare_mean_srgb_codes: [10., 20., 30.],
                stocking_mean_srgb_codes: [9., 17., 32.],
                mean_delta_srgb_codes: [-1., -3., 2.]
            }
        );
    }
}
