use super::{Capture, Region};
use half::f16;
use reachin_core::Recipe;
use reachin_gpu::renderer::{LinearBackplateCapture, capture_linear_backplate};
use serde::Serialize;
use serde_json::json;
use std::{
    fs,
    io::{BufWriter, Write},
    path::Path,
};

const PLATE_TOL: f64 = 0.0001;
const EFFECT_TOL: f64 = 0.001;

#[derive(Debug, Serialize)]
struct LinearRegionStats<'a> {
    label: &'a str,
    pixel_count: u32,
    affected_rgb_pixels: u32,
    bare_black_mean: [f64; 3],
    bare_white_mean: [f64; 3],
    bare_gray_mean: [f64; 3],
    stocking_black_mean: [f64; 3],
    stocking_white_mean: [f64; 3],
    plate_response_slope_rgb: [f64; 3],
}

fn rgb(bytes: &[u8]) -> [f64; 3] {
    std::array::from_fn(|c| {
        f16::from_bits(u16::from_le_bytes([bytes[2 * c], bytes[2 * c + 1]])).to_f64()
    })
}

fn frames(capture: &LinearBackplateCapture) -> [(&'static str, &[u8]); 5] {
    [
        ("bare-black", &capture.bare_black),
        ("bare-white", &capture.bare_white),
        ("bare-gray", &capture.bare_gray),
        ("stocking-black", &capture.stocking_black),
        ("stocking-white", &capture.stocking_white),
    ]
}

fn measure<'a>(
    capture: &LinearBackplateCapture,
    config: &'a Capture,
) -> Result<Vec<LinearRegionStats<'a>>, String> {
    let frames = frames(capture);
    for (i, (label, data)) in frames.iter().enumerate() {
        if data.len() != (8 * config.width * config.height) as usize {
            return Err(format!("{label}: incomplete RGBA16Float image"));
        }
        let expected = [Some(0.0), Some(1.0), Some(0.18), None, None][i];
        for rgba in data.as_chunks::<8>().0 {
            let color = rgb(rgba);
            if color.iter().any(|&v| {
                !v.is_finite() || expected.is_some_and(|level| (v - level).abs() > PLATE_TOL)
            }) {
                return Err(format!("{label}: nonfinite RGB or incorrect bare plate level"));
            }
        }
    }
    Ok(config
        .regions
        .iter()
        .map(|region| measure_region(&frames, config.width, region))
        .collect())
}

fn measure_region<'a>(
    frames: &[(&str, &[u8]); 5],
    image_width: u32,
    region: &'a Region,
) -> LinearRegionStats<'a> {
    let mut sums = [[0.0; 3]; 5];
    let mut affected_rgb_pixels = 0;
    for y in region.y..region.y + region.height {
        for x in region.x..region.x + region.width {
            let start = ((y * image_width + x) * 8) as usize;
            let colors = frames.map(|(_, frame)| rgb(&frame[start..start + 8]));
            for (sum, color) in sums.iter_mut().zip(colors) {
                for (total, channel) in sum.iter_mut().zip(color) {
                    *total += channel;
                }
            }
            affected_rgb_pixels += u32::from((0..3).any(|c| {
                (colors[3][c] - colors[0][c]).abs() > EFFECT_TOL
                    || (colors[4][c] - colors[1][c]).abs() > EFFECT_TOL
            }));
        }
    }
    let pixel_count = region.width * region.height;
    let [bare_black, bare_white, bare_gray, stocking_black, stocking_white] =
        sums.map(|sum| sum.map(|channel| channel / f64::from(pixel_count)));
    LinearRegionStats {
        label: &region.label,
        pixel_count,
        affected_rgb_pixels,
        bare_black_mean: bare_black,
        bare_white_mean: bare_white,
        bare_gray_mean: bare_gray,
        stocking_black_mean: stocking_black,
        stocking_white_mean: stocking_white,
        // Per-pixel bare calibration above guarantees a nonzero denominator.
        plate_response_slope_rgb: std::array::from_fn(|c| {
            (stocking_white[c] - stocking_black[c]) / (bare_white[c] - bare_black[c])
        }),
    }
}

pub(super) fn run(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    adapter: &wgpu::AdapterInfo,
    authored_recipe: &str,
    config: Capture,
    output: &Path,
) -> Result<(), Box<dyn std::error::Error>> {
    match output.symlink_metadata() {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(error) => return Err(error.into()),
        Ok(_) => return Err("Output directory already exists".into()),
    }
    let recipe = Recipe::from_json(authored_recipe)?;
    config.validate()?;
    let mut captures = Vec::with_capacity(config.lighting.len());
    for (index, &light) in config.lighting.iter().enumerate() {
        let capture = capture_linear_backplate(
            device,
            queue,
            recipe.clone(),
            (&config.camera).into(),
            light,
            config.width,
            config.height,
        )?;
        let regions = measure(&capture, &config)?;
        if index == 0 {
            fs::create_dir(output)?;
            fs::File::create_new(output.join("authored-recipe.rsk.json"))?
                .write_all(authored_recipe.as_bytes())?;
        }
        let prefix = format!("{:02}-{}", index + 1, light.label().to_ascii_lowercase());
        let mut raw_files = serde_json::Map::new();
        for (name, data) in frames(&capture) {
            let file = format!("{prefix}-{name}.rgba16le");
            fs::File::create_new(output.join(&file))?.write_all(data)?;
            raw_files.insert(name.into(), json!(file));
        }
        captures.push(json!({"lighting": light, "raw_files": raw_files, "regions": regions}));
    }

    let hardware = matches!(
        adapter.device_type,
        wgpu::DeviceType::IntegratedGpu | wgpu::DeviceType::DiscreteGpu
    );
    let manifest = json!({
        "schema": "reachin.studio-linear-backplate.v1",
        "kind": "synthetic_screen_space_plate_differential",
        "adapter": {
            "name": adapter.name,
            "backend": format!("{:?}", adapter.backend),
            "device_type": format!("{:?}", adapter.device_type),
            "hardware": hardware,
            "driver": adapter.driver,
            "driver_info": adapter.driver_info,
        },
        "output": {
            "stage": "production_beauty_scene_hdr_before_post",
            "raw_format": "row-major RGBA16Float little-endian, no padding",
            "display_transform_applied": false,
            "exposure": "native lighting preset; same for each matched plate set",
            "fov_y_deg": 40,
        },
        "controls": {
            "plate_levels": {"black": 0.0, "white": 1.0, "gray": 0.18},
            "bare_plate_rgb_abs_tolerance": PLATE_TOL,
            "effect_rgb_abs_tolerance": EFFECT_TOL,
            "depth_and_shadow": "production opaque body depth and key shadow retained; floor depth behavior unchanged",
            "opaque_color": "replaced with the fixed plate; no opaque skin SSS",
            "garment_color": "production front/back beauty shader; not isolated transmission or reflectance",
            "scene": "same shaped body, garment geometry (when enabled), static t=0, camera and lights",
            "disabled": ["walking", "dynamics", "accessories", "depth_of_field", "bloom", "flyaway_fuzz", "debug_overlays"],
            "region_origin": "top-left; all pixels included",
        },
        "recipe_source": {
            "file": "authored-recipe.rsk.json",
            "kind": "exact_authored_input_before_parse_or_capture_normalization",
            "effective_capture_overrides": "see controls, capture and per-light receipts",
        },
        "parsed_material_controls_before_capture_sanitize": {
            "specular_roughness_override": recipe.textile.specular_roughness_override,
            "specular_weight_override": recipe.textile.specular_weight_override,
            "roughness_variation_override": recipe.textile.roughness_variation_override,
        },
        "capture": config,
        "captures": captures,
    });
    let mut report = BufWriter::new(fs::File::create_new(output.join("linear-backplate.json"))?);
    serde_json::to_writer_pretty(&mut report, &manifest)?;
    writeln!(report)?;
    report.flush()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use reachin_core::LightingPreset;
    use reachin_gpu::OrbitCamera;

    struct TestDir(std::path::PathBuf);

    impl TestDir {
        fn new() -> Self {
            let nonce = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos();
            let path = std::env::temp_dir().join(format!(
                "reachin-linear-backplate-{}-{nonce}",
                std::process::id()
            ));
            fs::create_dir(&path).unwrap();
            Self(path)
        }
    }

    impl Drop for TestDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn frame(level: f64, pixels: usize) -> Vec<u8> {
        let rgb = f16::from_f64(level).to_bits().to_le_bytes();
        [rgb, rgb, rgb, f16::from_f32(1.0).to_bits().to_le_bytes()].concat().repeat(pixels)
    }

    fn fixture() -> Capture {
        serde_json::from_str(r#"{
            "width":129,"height":127,
            "camera":{"target_m":[0.185,0.25,0],"yaw_rad":0,"pitch_rad":0,"distance_m":0.45},
            "lighting":["fashion_softbox"],
            "regions":[
                {"label":"calf_center","x":56,"y":56,"width":16,"height":16},
                {"label":"background","x":4,"y":4,"width":8,"height":8}
            ]
        }"#).unwrap()
    }

    #[test]
    fn linear_backplate_measure_guards_controls_and_reports_unclamped_slope() {
        let config = fixture();
        let pixels = (config.width * config.height) as usize;
        let mut capture = LinearBackplateCapture {
            bare_black: frame(0.0, pixels),
            bare_white: frame(1.0, pixels),
            bare_gray: frame(0.18, pixels),
            stocking_black: frame(0.25, pixels),
            stocking_white: frame(1.5, pixels),
        };
        let result = measure(&capture, &config).unwrap();
        assert_eq!(result[0].plate_response_slope_rgb, [1.25; 3]);
        assert_eq!(result[0].affected_rgb_pixels, result[0].pixel_count);

        capture.bare_gray = frame(0.2, pixels);
        assert!(measure(&capture, &config).unwrap_err().contains("bare-gray"));
        capture.bare_gray = frame(0.18, pixels);
        capture.stocking_white[0..2].copy_from_slice(&f16::NAN.to_bits().to_le_bytes());
        assert!(measure(&capture, &config).unwrap_err().contains("stocking-white"));
        capture.stocking_white.pop();
        assert!(measure(&capture, &config).unwrap_err().contains("incomplete"));
    }

    #[test]
    fn linear_backplate_measures_production_beauty_and_primary_control() {
        let instance =
            wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env());
        let adapter = match pollster::block_on(instance.request_adapter(&Default::default())) {
            Ok(adapter) => adapter,
            Err(error) => {
                assert!(
                    std::env::var_os("REACHIN_REQUIRE_LINEAR_BACKPLATE_ADAPTER").is_none(),
                    "required Studio linear backplate adapter missing: {error}"
                );
                eprintln!("Studio linear backplate not observed: {error}");
                return;
            }
        };
        let info = adapter.get_info();
        let hardware = matches!(
            info.device_type,
            wgpu::DeviceType::IntegratedGpu | wgpu::DeviceType::DiscreteGpu
        );
        let (device, queue) = pollster::block_on(adapter.request_device(&Default::default())).unwrap();
        let config = fixture();
        let mut recipe = Recipe::from_json(include_str!("../../../../validation/asset-v1/black.rsk.json")).unwrap();
        recipe.textile.coat_weight_override = Some(0.6);
        recipe.textile.coat_roughness_override = Some(0.3);
        recipe.textile.specular_weight_override = Some(1.0);
        recipe.textile.specular_roughness_override = Some(0.18);
        let authored_recipe = recipe.to_json_pretty().unwrap();
        let dir = TestDir::new();
        let invalid = dir.0.join("invalid-camera");
        let mut invalid_camera = fixture();
        invalid_camera.camera.distance_m = 0.1;
        let error = run(&device, &queue, &info, &authored_recipe, invalid_camera, &invalid)
            .unwrap_err().to_string();
        assert!(error.contains("Invalid capture camera"));
        assert!(!invalid.exists());

        let output = dir.0.join("observed");
        run(&device, &queue, &info, &authored_recipe, fixture(), &output).unwrap();
        let read = |name: &str| fs::read(output.join(name)).unwrap();
        assert_eq!(fs::read_dir(&output).unwrap().count(), 7);
        let manifest_bytes = read("linear-backplate.json");
        let manifest: serde_json::Value = serde_json::from_slice(&manifest_bytes).unwrap();
        assert_eq!(manifest["schema"], "reachin.studio-linear-backplate.v1");
        assert_eq!(manifest["adapter"]["hardware"], hardware);
        assert_eq!(manifest["output"]["display_transform_applied"], false);
        assert_eq!(manifest["output"]["stage"], "production_beauty_scene_hdr_before_post");
        let recipe_path = manifest["recipe_source"]["file"].as_str().unwrap();
        assert_eq!(read(recipe_path), authored_recipe.as_bytes());
        assert!(
            run(&device, &queue, &info, &authored_recipe, fixture(), &output)
                .unwrap_err().to_string().contains("already exists")
        );
        assert_eq!(read("linear-backplate.json"), manifest_bytes);
        assert_eq!(read(recipe_path), authored_recipe.as_bytes());

        let files = &manifest["captures"][0]["raw_files"];
        let raw = |role: &str| {
            let name = files[role].as_str().unwrap();
            read(name)
        };
        let glossy = LinearBackplateCapture {
            bare_black: raw("bare-black"),
            bare_white: raw("bare-white"),
            bare_gray: raw("bare-gray"),
            stocking_black: raw("stocking-black"),
            stocking_white: raw("stocking-white"),
        };
        let actual = measure(&glossy, &config).unwrap();
        let reported = &manifest["captures"][0]["regions"][0];
        assert_eq!(reported["affected_rgb_pixels"], actual[0].affected_rgb_pixels);
        for channel in 0..3 {
            let slope = reported["plate_response_slope_rgb"][channel].as_f64().unwrap();
            assert!((slope - actual[0].plate_response_slope_rgb[channel]).abs() <= 1e-12);
        }

        let mut capture = |weight, roughness| {
            recipe.textile.specular_weight_override = Some(weight);
            recipe.textile.specular_roughness_override = Some(roughness);
            capture_linear_backplate(
                &device,
                &queue,
                recipe.clone(),
                OrbitCamera::from(&config.camera),
                LightingPreset::FashionSoftbox,
                config.width,
                config.height,
            )
            .unwrap()
        };
        let rough = capture(1.0, 0.65);
        let off_glossy = capture(0.0, 0.18);
        let off_rough = capture(0.0, 0.65);
        for sample in [&glossy, &rough, &off_glossy, &off_rough] {
            let stats = measure(sample, &config).unwrap();
            assert!(stats[0].affected_rgb_pixels > stats[0].pixel_count / 2);
            assert_eq!(stats[1].affected_rgb_pixels, 0);
            assert_eq!(stats[1].plate_response_slope_rgb, [1.0; 3]);
            assert_eq!(sample.bare_black, glossy.bare_black);
            assert_eq!(sample.bare_white, glossy.bare_white);
            assert_eq!(sample.bare_gray, glossy.bare_gray);
            assert!(stats[0].plate_response_slope_rgb.iter().any(|slope| (slope - 1.0).abs() > 0.01));
        }
        let count_changes = |a: &LinearBackplateCapture, b: &LinearBackplateCapture| {
            a.stocking_black.chunks_exact(8).zip(b.stocking_black.chunks_exact(8))
                .filter(|(x,y)| rgb(x).into_iter().zip(rgb(y)).any(|(u,v)| {
                    (u-v).abs() > 0.00003 + 0.002 * u.abs().max(v.abs())
                }))
                .count()
        };
        let enabled = count_changes(&glossy, &rough);
        let disabled = count_changes(&off_glossy, &off_rough);
        assert!(enabled > 30, "primary roughness did not change black-plate radiance: {enabled}");
        assert!(disabled <= 24, "primary roughness changed retained coat: {disabled}");
        let stats = measure(&glossy, &config).unwrap();
        eprintln!(
            "STUDIO_LINEAR_BACKPLATE adapter={:?} backend={:?} hardware={hardware} calf_affected={} calf_slope={:?} gray={:?} roughness_enabled={enabled} roughness_disabled={disabled}",
            info.name, info.backend, stats[0].affected_rgb_pixels, stats[0].plate_response_slope_rgb,
            stats[0].bare_gray_mean,
        );
    }
}
