//! cargo run -p reachin-cli --example damage -- <output-directory> [edited-layer.json]
mod sample;
use reachin_core::{damage::DamageLayer, sizing::Region};
use reachin_textile::baker::bake_damage_swatch;
use std::{fs, path::PathBuf};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = std::env::args_os().skip(1);
    let dir = PathBuf::from(args.next().ok_or("expected output directory")?);
    let edit: Option<DamageLayer> = args
        .next()
        .map(fs::read)
        .transpose()?
        .map(|bytes| serde_json::from_slice(&bytes))
        .transpose()?;
    if args.next().is_some() {
        return Err("unexpected arguments".into());
    }
    if let Some(layer) = &edit {
        if !matches!(
            layer.chart.region,
            Region::Calf | Region::Knee | Region::Foot
        ) {
            return Err("unsupported coupon region".into());
        }
        layer.compile(&sample::chart(layer.chart.region))?;
    }
    fs::create_dir_all(&dir)?;
    let mut rgb = vec![0u8; 512 * 768 * 3];
    for (row, region) in [Region::Calf, Region::Knee, Region::Foot]
        .into_iter()
        .enumerate()
    {
        let chart = sample::chart(region);
        let recipe = sample::recipe(region);
        let demo = sample::demo(region);
        let layer = edit
            .as_ref()
            .filter(|l| l.chart.region == region)
            .unwrap_or(&demo);
        fs::write(
            dir.join(format!("{region:?}.json")),
            serde_json::to_vec_pretty(layer)?,
        )?;
        for (col, l) in [&DamageLayer::new(&chart), layer].into_iter().enumerate() {
            let (maps, _) = bake_damage_swatch(&recipe, |_| 1.2, &l.compile(&chart)?)?;
            for (i, p) in maps.base_color.pixels.as_chunks::<4>().0.iter().enumerate() {
                let offset = ((row * 256 + i / 256) * 512 + col * 256 + i % 256) * 3;
                // Diagnostic display composite, with relief from the baked tangent normal.
                let light = 1. + (f32::from(maps.normal.pixels[i * 4]) - 128.) / 220.;
                let alpha = f32::from(p[3]) / 255.;
                for (k, bg) in [194., 143., 116.].into_iter().enumerate() {
                    rgb[offset + k] = (bg * (1. - alpha)
                        + alpha * (f32::from(p[k]) + 40. * (light - 1.)))
                        .round() as u8;
                }
            }
        }
    }
    let mut encoder = png::Encoder::new(fs::File::create(dir.join("comparison.png"))?, 512, 768);
    encoder.set_color(png::ColorType::Rgb);
    let mut writer = encoder.write_header()?;
    writer.write_image_data(&rgb)?;
    writer.finish()?;
    Ok(())
}
