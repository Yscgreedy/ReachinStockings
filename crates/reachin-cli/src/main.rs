use std::{env, fs, path::PathBuf, process::ExitCode};

use reachin_core::{
    ACCESSORY_KITS, AccessoryKit, BodyInputOrientation, BodyInputUnits, ExportFitBasis,
    ExternalBodyInput, NormalConvention, PRESETS, PresetCutDefaults, Recipe,
    StyleProfile, create_design, find_accessory_kit, find_preset,
};
use reachin_core::industrial::IndustrialSpec;
use reachin_export::{DisplayCamera, export_package_with_blender_knit_axis, export_package_with_camera, export_package_with_contact_render_surface, export_package_with_toe_contact};

mod adaptive_refinement;
mod material_look;
mod charted_pair;
mod source_address;
mod mechanics;
mod pattern_layers;
mod product_commands;
mod single_leg;
mod damage_leg;
mod external_contact_eval;
mod external_contact_query;
mod regional_fit;
mod wear_targets;

fn print_usage() {
    eprintln!("ReachinStockings CLI 0.1.0");
    eprintln!("Usage:");
    eprintln!("  reachin-cli pattern-layers --input <layers.json> [--png <sha256> <path> | --svg <sha256> <path>]... [--edit <layers.json> [--png <sha256> <path> | --svg <sha256> <path>]... | --layout <id> <json-object> | --copy <id> <new-id> | --order <json-array>]... --out <new-dir>");
    eprintln!("  reachin-cli export-source-address --recipe <neutral-lod0.rsk.json> --map <authored-address-map.json> --out <new-dir>");
    eprintln!("  reachin-cli export-charted-pair --recipe <neutral-lod0.rsk.json> --out <new-dir> [--left-specular-roughness <0..1>] [--right-specular-roughness <0..1>]");
    eprintln!("  reachin-cli single-leg --wardrobe <wardrobe.json> --overrides <leg_overrides.json> --out <new-dir> [--chart-map <chart_map.json> [--chart-retained-lods [--zone-bands <bands.json>]]] [--dye-layers <retained-layers.json> [--dye-filter area]]");
    eprintln!("  reachin-cli single-leg-damage --wardrobe <wardrobe.json> --overrides <leg_overrides.json> --chart-map <chart_map.json> --damage-binding <damage_binding.json> --out <new-dir>");
    eprintln!("    single-leg-damage accepts zero or one active hole/thinning mark (severity > 0)");
    eprintln!("  reachin-cli external-contact-query --input <request.json>");
    eprintln!("  reachin-cli external-contact-static --input <request.json>");
    eprintln!("  reachin-cli external-contact-replay --input <request.json>");
    eprintln!("  reachin-cli regional-fit --package <single-leg-dir> --input <request.json> --out <new-regional_fit.json>");
    eprintln!("  reachin-cli wear-targets --package <single-leg-dir> --fit-input <regional-request.json> --input <wear-targets.json> --out <new-report.json>");
    eprintln!("  reachin-cli list-presets");
    eprintln!("  reachin-cli material-look list");
    eprintln!("  reachin-cli material-look apply --recipe <path.rsk.json> --out <new.rsk.json> [--profile <id>] [--specular-roughness <auto|0..1>] [--specular-weight <auto|0..1>]");
    eprintln!("  reachin-cli list-accessory-kits");
    eprintln!("  reachin-cli product-library <add|import-frozen|index|copy|copy-batch|freeze|resolve|snapshot-recipe> (see product-library --help)");
    eprintln!("  reachin-cli migrate-product --recipe <path.rsk.json> --namespace <id>");
    eprintln!("  reachin-cli export-product --document <product.json> --out <new-dir> [--external-body <path.obj|path.glb>] [export options, except --body/--body-axes/--body-units; no --preset/--recipe/--industrial]");
    eprintln!("  reachin-cli yarn-sample --spec <spec.json> --out <dir> [--stretch <0.75..2.75>]");
    eprintln!("  reachin-cli yarn-sample --staple <coupon.json> --out <new-dir>");
    eprintln!("  reachin-cli validate-industrial (--spec <spec.json> | --recipe <path.rsk.json>) [--coupon-json]");
    eprintln!(
        "  reachin-cli dynamic-experiment (--spec <spec.json> [--preset <id>] | --recipe <path.rsk.json>) --out <dir> [--region <knee|ankle>] [--dt <sec>] [--ablation]"
    );
    eprintln!(
        "  reachin-cli decoupled-dynamics (--spec <spec.json> [--preset <id>] | --recipe <path.rsk.json>) --out <dir> [--dt <sec>] [--max-level <0|1|2>]"
    );
    eprintln!(
        "  reachin-cli adaptive-refinement --out <new-dir> [--preset <id> | --recipe <path.rsk.json>] [--budget <4x|16x|u32>] [--max-level <1|2|3>] [--curvature-weight <f32>] [--contact-weight <f32>] [--strain-weight <f32>] [--geometry-only] [--contact-reconstruct] [--write-linear-objs] [--body <path.obj|path.glb> [--body-axes <axes|auto> [--body-units <m|dm|cm|mm>]]]"
    );
    eprintln!(
        "  reachin-cli export [--industrial <spec.json>] [--preset <id> | --recipe <path.rsk.json>] --out <dir> [--accessory-kit <id> | --accessories <path.rsk-acc.json>] [--resolution <u32>] [--normal <dx|gl>] [--fit-basis <preview|target-neutral>] [--style <photoreal|stylized|anime>] [--body <path.obj|path.glb>] [--body-axes <axes|auto> --body-units <m|dm|cm|mm>] [--runs <0.0..1.0>] [--optics-v1] [--blender-knit-axis | --toe-contact | --contact-render-surface] [--gltf-sheen <legacy|weighted>] [--coat-weight <auto|0..1>] [--specular-roughness <auto|0..1>] [--specular-weight <auto|0..1>] [--anisotropy <auto|0..1>] [--axis-rotation <auto|0..1>] [--micro-normal <auto|0..1>] [--roughness-variation <auto|0..1>] [--coat-roughness <auto|0..1>] [--strict-topology] [--display-scene [--display-camera <ex,ey,ez,tx,ty,tz>]]"
    );
    eprintln!(
        "  reachin-cli export-all --out <dir> [--resolution <u32>] [--normal <dx|gl>] [--fit-basis <preview|target-neutral>] [--style <photoreal|stylized|anime>] [--body <path.obj|path.glb>] [--body-axes <axes|auto> --body-units <m|dm|cm|mm>] [--runs <0.0..1.0>] [--optics-v1] [--gltf-sheen <legacy|weighted>] [--coat-weight <auto|0..1>] [--specular-roughness <auto|0..1>] [--specular-weight <auto|0..1>] [--anisotropy <auto|0..1>] [--axis-rotation <auto|0..1>] [--micro-normal <auto|0..1>] [--roughness-variation <auto|0..1>] [--coat-roughness <auto|0..1>] [--strict-topology] [--display-scene [--display-camera <ex,ey,ez,tx,ty,tz>]]"
    );
    eprintln!("  --toe-contact: guarded closed-pantyhose fit, neutral bundled Standard/Athletic only; use --fit-basis target-neutral and a new output directory");
    eprintln!("  --blender-knit-axis: use the baked UV line field in Blender 5.3+; requires a new output directory");
    eprintln!("  --body-axes: y_up_positive_z | y_up_negative_z | z_up_positive_y | z_up_negative_y (pair with --body-units), or auto alone");
}

#[derive(Debug, Clone, Copy)]
enum BodyAxesOverride {
    Auto,
    Explicit(BodyInputOrientation),
}

#[derive(Debug, Default)]
struct ExportOverrides {
    resolution: Option<u32>,
    normal: Option<NormalConvention>,
    fit_basis: Option<ExportFitBasis>,
    style: Option<StyleProfile>,
    body: Option<String>,
    body_axes: Option<BodyAxesOverride>,
    body_units: Option<BodyInputUnits>,
    runs: Option<f32>,
    accessory_kit: Option<String>,
    accessories_file: Option<String>,
    // Outer None preserves the recipe; Some(None) explicitly restores auto.
    coat_weight: Option<Option<f32>>,
    specular_roughness: Option<Option<f32>>,
    specular_weight: Option<Option<f32>>,
    coat_roughness: Option<Option<f32>>,
    anisotropy: Option<Option<f32>>,
    axis_rotation: Option<Option<f32>>,
    micro_normal: Option<Option<f32>>,
    roughness_variation: Option<Option<f32>>,
    optics_v1: bool,
    gltf_weighted_sheen: Option<bool>,
    strict_topology: bool,
    display_scene: bool,
    display_camera: Option<DisplayCamera>,
}

impl ExportOverrides {
    fn new_recipe(&self, preset: Option<&str>) -> Option<Recipe> {
        let cut = if self.body.is_some() {
            PresetCutDefaults::Nominal
        } else {
            PresetCutDefaults::BundledCc0
        };
        create_design(preset, cut)
    }

    fn apply(&self, recipe: &mut Recipe) -> Result<(), String> {
        if let Some(res) = self.resolution {
            recipe.export.macro_resolution = res;
        }
        if let Some(norm) = self.normal {
            recipe.export.normal_convention = norm;
        }
        if let Some(basis) = self.fit_basis {
            recipe.export.fit_basis = basis;
        }
        if let Some(style) = self.style {
            recipe.style.profile = style;
        }
        if let Some(ref body) = self.body {
            recipe.body_mesh_path = Some(body.clone());
        }
        if (self.body_axes.is_some() || self.body_units.is_some())
            && recipe.body_mesh_path.as_ref().is_none_or(|p| p.trim().is_empty())
        {
            return Err("--body-axes and --body-units require an external body (pass --body or an external recipe)".into());
        }
        match (self.body_axes, self.body_units) {
            (None, None) => {}
            (Some(BodyAxesOverride::Auto), None) => recipe.body_input = None,
            (Some(BodyAxesOverride::Explicit(orientation)), Some(units)) => {
                recipe.body_input = Some(ExternalBodyInput { orientation, units });
            }
            _ => {
                return Err("Specify --body-axes and --body-units together, or --body-axes auto alone".into());
            }
        }
        if let Some(runs) = self.runs {
            recipe.textile.damage_runs = runs;
        }
        if let Some(ref kit_id) = self.accessory_kit {
            let kit = find_accessory_kit(kit_id)
                .ok_or_else(|| format!("Unknown accessory kit '{kit_id}'"))?;
            recipe.accessories = kit.accessories;
        } else if let Some(ref acc_path) = self.accessories_file {
            let raw = fs::read_to_string(acc_path)
                .map_err(|e| format!("Failed to read accessories '{acc_path}': {e}"))?;
            let kit = AccessoryKit::from_json(&raw)
                .map_err(|e| format!("Invalid accessory kit JSON '{acc_path}': {e}"))?;
            recipe.accessories = kit.accessories;
        }
        if let Some(weight) = self.coat_weight {
            recipe.textile.coat_weight_override = weight;
        }
        if let Some(roughness) = self.specular_roughness {
            recipe.textile.specular_roughness_override = roughness;
        }
        if let Some(weight) = self.specular_weight {
            recipe.textile.specular_weight_override = weight;
        }
        if let Some(roughness) = self.coat_roughness {
            recipe.textile.coat_roughness_override = roughness;
        }
        if let Some(value) = self.anisotropy {
            recipe.textile.anisotropy_override = value;
        }
        if let Some(value) = self.axis_rotation {
            recipe.textile.axis_rotation_override = value;
        }
        if let Some(value) = self.micro_normal {
            recipe.textile.micro_normal_override = value;
        }
        if let Some(value) = self.roughness_variation {
            recipe.textile.roughness_variation_override = value;
        }
        if self.optics_v1 {
            recipe.export.optics_v1 = true;
        }
        if let Some(weighted) = self.gltf_weighted_sheen {
            recipe.export.gltf_weighted_sheen = weighted;
        }
        if self.strict_topology {
            recipe.export.require_style_topology = true;
        }
        recipe.export.display_scene |= self.display_scene;
        if self.display_camera.is_some() && !recipe.export.display_scene {
            return Err("--display-camera requires --display-scene or export.display_scene in the recipe".into());
        }
        recipe.sanitize();
        Ok(())
    }
}

fn parse_body_axes(val: &str) -> Result<BodyAxesOverride, String> {
    use BodyInputOrientation::*;
    let orientation = match val {
        "auto" => return Ok(BodyAxesOverride::Auto),
        "y_up_positive_z" => YUpPositiveZ,
        "y_up_negative_z" => YUpNegativeZ,
        "z_up_positive_y" => ZUpPositiveY,
        "z_up_negative_y" => ZUpNegativeY,
        _ => return Err(format!("Invalid --body-axes value '{val}'")),
    };
    Ok(BodyAxesOverride::Explicit(orientation))
}

fn parse_body_units(val: &str) -> Result<BodyInputUnits, String> {
    match val {
        "m" => Ok(BodyInputUnits::M),
        "dm" => Ok(BodyInputUnits::Dm),
        "cm" => Ok(BodyInputUnits::Cm),
        "mm" => Ok(BodyInputUnits::Mm),
        _ => Err(format!("Invalid --body-units value '{val}' (expected 'm', 'dm', 'cm' or 'mm')")),
    }
}

fn parse_normal(val: &str) -> Result<NormalConvention, String> {
    match val.to_ascii_lowercase().as_str() {
        "dx" | "directx" => Ok(NormalConvention::DirectX),
        "gl" | "opengl" => Ok(NormalConvention::OpenGL),
        other => Err(format!(
            "Invalid --normal value '{other}' (expected 'dx' or 'gl')"
        )),
    }
}

fn parse_fit_basis(val: &str) -> Result<ExportFitBasis, String> {
    match val.to_ascii_lowercase().as_str() {
        "preview" => Ok(ExportFitBasis::PreviewShape),
        "target-neutral" => Ok(ExportFitBasis::TargetNeutral),
        other => Err(format!(
            "Invalid --fit-basis value '{other}' (expected 'preview' or 'target-neutral')"
        )),
    }
}

fn parse_style(val: &str) -> Result<StyleProfile, String> {
    match val.to_ascii_lowercase().as_str() {
        "photoreal" | "photoreal_pbr" => Ok(StyleProfile::PhotorealPbr),
        "stylized" | "stylized_pbr" => Ok(StyleProfile::StylizedPbr),
        "anime" | "anime_npr" => Ok(StyleProfile::AnimeNpr),
        other => Err(format!(
            "Invalid --style value '{other}' (expected 'photoreal', 'stylized', or 'anime')"
        )),
    }
}

fn parse_unit_override(flag: &str, value: &str) -> Result<Option<f32>, String> {
    if value == "auto" {
        return Ok(None);
    }
    let unit = value
        .parse::<f64>()
        .ok()
        .filter(|v| (0.0..=1.0).contains(v))
        .ok_or_else(|| format!("Invalid {flag} value '{value}' (expected 'auto' or 0..=1)"))?;
    Ok(Some(unit as f32))
}

fn parse_display_camera(value: &str) -> Result<DisplayCamera, String> {
    let invalid = || "Expected --display-camera ex,ey,ez,tx,ty,tz with finite metre coordinates";
    let coordinates: [f32; 6] = value
        .split(',')
        .map(|coordinate| coordinate.parse::<f32>().ok().filter(|value| value.is_finite()))
        .collect::<Option<Vec<_>>>()
        .and_then(|values| values.try_into().ok())
        .ok_or_else(invalid)?;
    let [ex, ey, ez, tx, ty, tz] = coordinates;
    Ok(DisplayCamera {
        eye_m: [ex, ey, ez],
        target_m: [tx, ty, tz],
    })
}

fn parse_common_flag(
    args: &[String],
    i: &mut usize,
    overrides: &mut ExportOverrides,
) -> Result<bool, String> {
    match args[*i].as_str() {
        "--resolution" => {
            let val = args
                .get(*i + 1)
                .ok_or_else(|| "Missing value for --resolution".to_string())?;
            let res: u32 = val
                .parse()
                .map_err(|_| format!("Invalid --resolution value '{val}' (expected integer)"))?;
            if !(256..=4096).contains(&res) {
                return Err(format!(
                    "Invalid --resolution value {res} (expected 256..=4096)"
                ));
            }
            overrides.resolution = Some(res);
            *i += 2;
            Ok(true)
        }
        "--normal" => {
            let val = args
                .get(*i + 1)
                .ok_or_else(|| "Missing value for --normal".to_string())?;
            overrides.normal = Some(parse_normal(val)?);
            *i += 2;
            Ok(true)
        }
        "--fit-basis" => {
            let val = args
                .get(*i + 1)
                .ok_or_else(|| "Missing value for --fit-basis".to_string())?;
            overrides.fit_basis = Some(parse_fit_basis(val)?);
            *i += 2;
            Ok(true)
        }
        "--style" => {
            let val = args
                .get(*i + 1)
                .ok_or_else(|| "Missing value for --style".to_string())?;
            overrides.style = Some(parse_style(val)?);
            *i += 2;
            Ok(true)
        }
        "--body" => {
            let val = args
                .get(*i + 1)
                .ok_or_else(|| "Missing value for --body".to_string())?;
            overrides.body = Some(val.clone());
            *i += 2;
            Ok(true)
        }
        "--body-axes" => {
            let val = args
                .get(*i + 1)
                .ok_or_else(|| "Missing value for --body-axes".to_string())?;
            overrides.body_axes = Some(parse_body_axes(val)?);
            *i += 2;
            Ok(true)
        }
        "--body-units" => {
            let val = args
                .get(*i + 1)
                .ok_or_else(|| "Missing value for --body-units".to_string())?;
            overrides.body_units = Some(parse_body_units(val)?);
            *i += 2;
            Ok(true)
        }
        "--display-scene" => {
            overrides.display_scene = true;
            *i += 1;
            Ok(true)
        }
        "--display-camera" => {
            let value = args.get(*i + 1).ok_or("Missing value for --display-camera")?;
            if overrides.display_camera.is_some() {
                return Err("Duplicate --display-camera".to_owned());
            }
            overrides.display_camera = Some(parse_display_camera(value)?);
            *i += 2;
            Ok(true)
        }
        "--strict-topology" => {
            overrides.strict_topology = true;
            *i += 1;
            Ok(true)
        }
        "--runs" => {
            let val = args
                .get(*i + 1)
                .ok_or_else(|| "Missing value for --runs".to_string())?;
            let runs: f32 = val
                .parse()
                .map_err(|_| format!("Invalid --runs value '{val}' (expected 0.0..1.0)"))?;
            if !(0.0..=1.0).contains(&runs) {
                return Err(format!("Invalid --runs value {runs} (expected 0.0..=1.0)"));
            }
            overrides.runs = Some(runs);
            *i += 2;
            Ok(true)
        }
        "--accessory-kit" => {
            let val = args
                .get(*i + 1)
                .ok_or_else(|| "Missing value for --accessory-kit".to_string())?;
            overrides.accessory_kit = Some(val.clone());
            *i += 2;
            Ok(true)
        }
        "--accessories" => {
            let val = args
                .get(*i + 1)
                .ok_or_else(|| "Missing value for --accessories".to_string())?;
            overrides.accessories_file = Some(val.clone());
            *i += 2;
            Ok(true)
        }
        "--optics-v1" => {
            overrides.optics_v1 = true;
            *i += 1;
            Ok(true)
        }
        flag @ ("--coat-weight"
        | "--specular-roughness"
        | "--specular-weight"
        | "--coat-roughness"
        | "--anisotropy"
        | "--axis-rotation"
        | "--micro-normal"
        | "--roughness-variation") => {
            let value = args
                .get(*i + 1)
                .ok_or_else(|| format!("Missing value for {flag}"))?;
            let parsed = Some(parse_unit_override(flag, value)?);
            match flag {
                "--coat-weight" => overrides.coat_weight = parsed,
                "--specular-roughness" => overrides.specular_roughness = parsed,
                "--specular-weight" => overrides.specular_weight = parsed,
                "--coat-roughness" => overrides.coat_roughness = parsed,
                "--anisotropy" => overrides.anisotropy = parsed,
                "--axis-rotation" => overrides.axis_rotation = parsed,
                "--micro-normal" => overrides.micro_normal = parsed,
                "--roughness-variation" => overrides.roughness_variation = parsed,
                _ => unreachable!("only unit overrides match the arm"),
            }
            *i += 2;
            Ok(true)
        }
        "--gltf-sheen" => {
            let value = args
                .get(*i + 1)
                .ok_or_else(|| "Missing value for --gltf-sheen".to_string())?;
            let weighted = match value.as_str() {
                "legacy" => false,
                "weighted" => true,
                _ => return Err(format!(
                    "Invalid --gltf-sheen value '{value}' (expected 'legacy' or 'weighted')"
                )),
            };
            overrides.gltf_weighted_sheen = Some(weighted);
            *i += 2;
            Ok(true)
        }
        _ => Ok(false),
    }
}

fn load_industrial(path: &str) -> Result<IndustrialSpec, String> {
    let json = fs::read_to_string(path).map_err(|e| format!("{path}: {e}"))?;
    IndustrialSpec::parse(&json)
}

fn run_dynamic_experiment(args: &[String]) -> Result<(), String> {
    use reachin_core::dynamics::DynamicRegion;

    let mut spec_path: Option<String> = None;
    let mut recipe_path: Option<String> = None;
    let mut out_dir: Option<PathBuf> = None;
    let mut preset_id: Option<String> = None;
    let mut region = None;
    let mut dt_sec = 1.0_f32 / 60.0;
    let mut ablation = false;

    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--spec" => {
                spec_path = Some(args.get(i + 1).ok_or("Missing value for --spec")?.clone());
                i += 2;
            }
            "--recipe" => {
                recipe_path = Some(args.get(i + 1).ok_or("Missing value for --recipe")?.clone());
                i += 2;
            }
            "--out" => {
                out_dir = Some(PathBuf::from(
                    args.get(i + 1).ok_or("Missing value for --out")?,
                ));
                i += 2;
            }
            "--preset" => {
                preset_id = Some(args.get(i + 1).ok_or("Missing value for --preset")?.clone());
                i += 2;
            }
            "--region" => {
                let raw = args.get(i + 1).ok_or("Missing value for --region")?;
                region = Some(match raw.as_str() {
                    "knee" => DynamicRegion::Knee,
                    "ankle" => DynamicRegion::Ankle,
                    _ => return Err(format!("Unknown --region '{raw}' (expected knee|ankle)")),
                });
                i += 2;
            }
            "--dt" => {
                let raw = args.get(i + 1).ok_or("Missing value for --dt")?;
                dt_sec = raw
                    .parse::<f32>()
                    .map_err(|_| format!("Invalid --dt value '{raw}'"))?;
                i += 2;
            }
            "--ablation" => {
                ablation = true;
                i += 1;
            }
            other => return Err(format!("Unknown flag '{other}' for dynamic-experiment")),
        }
    }

    let out_dir = out_dir.ok_or("Missing --out <dir>")?;
    let from_recipe = recipe_path.is_some();
    let (mut recipe, label) = match (recipe_path, spec_path, preset_id) {
        (Some(path), None, None) => {
            let json = fs::read_to_string(&path).map_err(|e| format!("{path}: {e}"))?;
            (
                Recipe::from_json(&json).map_err(|e| e.to_string())?,
                "recipe".to_owned(),
            )
        }
        (None, Some(path), preset) => {
            let id = preset.unwrap_or_else(|| "sheer_20d_black".to_owned());
            let mut recipe = find_preset(&id).ok_or_else(|| format!("Unknown preset '{id}'"))?;
            recipe.industrial = load_industrial(&path)?;
            (recipe, id)
        }
        (Some(_), _, _) => return Err("--recipe cannot be combined with --spec or --preset".into()),
        _ => return Err("Specify --spec <spec.json> or --recipe <path.rsk.json>".into()),
    };
    let mut dyn_cfg = recipe.industrial.dynamics.unwrap_or_default();
    let region = region.unwrap_or(if from_recipe {
        dyn_cfg.region
    } else {
        DynamicRegion::Knee
    });
    dyn_cfg.enabled = true;
    dyn_cfg.region = region;
    dyn_cfg.validate()?;
    recipe.industrial.dynamics = Some(dyn_cfg);

    let report = reachin_export::dynamics::export_dynamic_experiment(
        &recipe,
        &label,
        region,
        dt_sec,
        ablation,
        &out_dir,
    )?;

    let b = &report.baseline;
    println!(
        "Dynamic experiment ({:?}, preset={}): {} free / {} total verts, {} stretch, {} bend, {} collider tris",
        report.region,
        report.preset,
        b.active_free_vertices,
        b.total_vertices,
        b.stretch_edges,
        b.bending_edges,
        b.collider_triangles
    );
    for run in [&report.baseline, &report.primary].into_iter()
        .chain(report.ablations.iter())
        .chain(report.timestep_sweep.iter())
        .chain(report.history_runs.iter())
    {
        println!(
            "  {:<22} dt={:.4}s mu={:.2} hyst={} damp={:.2} | {:.2} ms/frame | marker slip={:.2} mm | wrinkle={:.2} mm | vertex envelope pen={:.3} mm | residual={:.2} mm",
            run.label,
            run.dt_sec,
            run.friction,
            run.hysteresis,
            run.damping,
            run.ms_per_frame,
            run.peak_max_slip_mm,
            run.peak_compression_wrinkle_mm,
            run.worst_penetration_mm,
            run.return_residual_mean_mm
        );
    }
    for run in [b, &report.primary] {
        if let Some(contact) = run
            .keyframes
            .iter()
            .find(|frame| frame.label == "flex_peak")
            .and_then(|frame| frame.surface_contact)
        {
            println!(
                "  {} flex peak body-surface contacts: active {}/{}, transition {}/{}, pinned {}/{} triangles",
                run.label,
                contact.active_band.body_surface_contacts,
                contact.active_band.triangles,
                contact.transition.body_surface_contacts,
                contact.transition.triangles,
                contact.pinned.body_surface_contacts,
                contact.pinned.triangles,
            );
        }
    }
    for pair in &report.refinement {
        println!(
            "  {} -> {} Hz | marker RMS={:.4} mm | delta slip={:.4} mm | delta wrinkle={:.4} mm | delta residual={:.4} mm",
            pair.coarse_hz,
            pair.fine_hz,
            pair.trajectory_rms_mm,
            pair.peak_slip_delta_mm,
            pair.wrinkle_delta_mm,
            pair.return_residual_delta_mm
        );
    }
    for pair in &report.history_comparison {
        let mm = |v: Option<f32>| v.map_or_else(|| "n/a".into(), |value| format!("{value:.5}"));
        println!(
            "  {} vs direct {} | position RMS={:.5} mm (refinement {:.5} mm) | wrinkle RMS={} mm (refinement {} mm)",
            pair.alternative, pair.keyframe, pair.position_rms_mm, pair.position_refinement_rms_mm,
            mm(pair.wrinkle_rms_mm), mm(pair.wrinkle_refinement_rms_mm)
        );
    }
    println!("Wrote report to {}", out_dir.join("report.json").display());
    Ok(())
}

fn run_decoupled_dynamics(args: &[String]) -> Result<(), String> {
    let mut spec_path: Option<String> = None;
    let mut recipe_path: Option<String> = None;
    let mut out_dir: Option<PathBuf> = None;
    let mut preset_id: Option<String> = None;
    let mut dt_sec = 1.0_f32 / 60.0;
    let mut max_level = 2u8;

    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--spec" => {
                spec_path = Some(args.get(i + 1).ok_or("Missing value for --spec")?.clone());
                i += 2;
            }
            "--recipe" => {
                recipe_path = Some(args.get(i + 1).ok_or("Missing value for --recipe")?.clone());
                i += 2;
            }
            "--out" => {
                out_dir = Some(PathBuf::from(
                    args.get(i + 1).ok_or("Missing value for --out")?,
                ));
                i += 2;
            }
            "--preset" => {
                preset_id = Some(args.get(i + 1).ok_or("Missing value for --preset")?.clone());
                i += 2;
            }
            "--dt" => {
                let raw = args.get(i + 1).ok_or("Missing value for --dt")?;
                dt_sec = raw
                    .parse::<f32>()
                    .map_err(|_| format!("Invalid --dt value '{raw}'"))?;
                i += 2;
            }
            "--max-level" => {
                let raw = args.get(i + 1).ok_or("Missing value for --max-level")?;
                max_level = raw
                    .parse::<u8>()
                    .map_err(|_| format!("Invalid --max-level value '{raw}'"))?;
                i += 2;
            }
            other => return Err(format!("Unknown flag '{other}' for decoupled-dynamics")),
        }
    }

    if max_level > 2 {
        return Err("max-level must be 0, 1, or 2".into());
    }
    let out_dir = out_dir.ok_or("Missing --out <dir>")?;
    let (recipe, label) = match (recipe_path, spec_path, preset_id) {
        (Some(path), None, None) => {
            let json = fs::read_to_string(&path).map_err(|e| format!("{path}: {e}"))?;
            (
                Recipe::from_json(&json).map_err(|e| e.to_string())?,
                "recipe".to_owned(),
            )
        }
        (None, Some(path), preset) => {
            let id = preset.unwrap_or_else(|| "sheer_20d_black".to_owned());
            let mut recipe = find_preset(&id).ok_or_else(|| format!("Unknown preset '{id}'"))?;
            recipe.industrial = load_industrial(&path)?;
            (recipe, id)
        }
        (Some(_), _, _) => return Err("--recipe cannot be combined with --spec or --preset".into()),
        _ => return Err("Specify --spec <spec.json> or --recipe <path.rsk.json>".into()),
    };

    let report = reachin_export::dynamics::export_decoupled_dynamics_report(
        &recipe,
        &label,
        dt_sec,
        max_level,
        &out_dir,
    )?;

    for s in &report.scenarios {
        println!(
            "Scenario {:?} ({} frames, {} substeps, {} phys tris): traj_inv={} dt_inv={} switch_inv={}",
            s.scenario,
            s.frames,
            s.total_substeps,
            s.physical_triangles,
            s.trajectory_invariant_across_budgets,
            s.timestep_invariant_across_budgets,
            s.mid_sequence_switch_invariant,
        );
        for b in &s.budgets {
            println!(
                "  {:<3} same={} {:>6} requested tris | bind={:.2}ms xfer={:.2}ms/f (max {:.2}ms) mem={:.1}KB | seam={:.4}mm pen={:.3}mm adj={:.3}mm ({} samples, {} switches) contacts={}/{}/{} ({} frames)",
                b.budget_label,
                b.same_mesh_path,
                b.render_triangles,
                b.binding_time_ms,
                b.mean_transfer_time_ms,
                b.max_transfer_time_ms,
                b.binding_memory_bytes as f64 / 1024.0,
                b.max_seam_gap_mm,
                b.worst_physical_penetration_mm,
                b.max_adjacent_frame_displacement_mm,
                b.adjacent_frame_samples,
                b.adjacent_topology_switches,
                b.peak_render_surface_contacts.active_band.body_surface_contacts,
                b.peak_render_surface_contacts.transition.body_surface_contacts,
                b.peak_render_surface_contacts.pinned.body_surface_contacts,
                b.contact_sampled_frames,
            );
            if let Some(fallback) = &b.fallback {
                println!(
                    "      fallback={} frame(s) at {} tris; contacts={}/{}/{} ({} frames)",
                    fallback.frames,
                    fallback.render_triangles,
                    fallback.peak_render_surface_contacts.active_band.body_surface_contacts,
                    fallback.peak_render_surface_contacts.transition.body_surface_contacts,
                    fallback.peak_render_surface_contacts.pinned.body_surface_contacts,
                    fallback.contact_sampled_frames,
                );
            }
        }
    }
    println!(
        "Wrote decoupled report to {}",
        out_dir.join("decoupled_report.json").display()
    );
    Ok(())
}

fn validate_industrial(args: &[String]) -> Result<(), String> {
    let (args, coupon_json) = match args.split_last() {
        Some((option, prefix)) if option == "--coupon-json" => (prefix, true),
        _ => (args, false),
    };
    let [flag, path] = args else {
        return Err("Expected --spec <file> or --recipe <file>, with optional --coupon-json".into());
    };
    let spec = match flag.as_str() {
        "--spec" => load_industrial(path)?,
        "--recipe" => {
            let json = fs::read_to_string(path).map_err(|e| format!("{path}: {e}"))?;
            Recipe::from_json(&json)
                .map_err(|e| e.to_string())?
                .industrial
        }
        _ => return Err("Expected --spec or --recipe".into()),
    };
    if coupon_json {
        let report = mechanics::coupon_report(&spec)?;
        println!("{}", serde_json::to_string_pretty(&report).map_err(|e| e.to_string())?);
        return Ok(());
    }
    use reachin_core::industrial::Covering;

    println!(
        "Industrial V1 · {:?} · relaxed fabric source: {:?}",
        spec.covering, spec.fabric_source
    );
    for (i, yarn) in spec.components.iter().enumerate() {
        println!("Component {} ({}F) {}", i + 1, yarn.filaments, yarn.summary());
    }
    println!("Relaxed {} mm circumference x {} mm length, {} wales/cm, {} courses/cm, loop {} mm",
        spec.relaxed_circumference_mm, spec.relaxed_length_mm, spec.wales_per_cm,
        spec.courses_per_cm, spec.loop_length_mm);

    if let Some(p) = spec.scy {
        println!(
            "SCY {:?}, draft {}x, {} turns/m, reference {} mm, core/cover {} / {} kg/m³",
            p.hand, p.draft, p.turns_per_m, p.reference_mm, p.core_kg_m3, p.cover_kg_m3
        );
    } else if let Some(p) = spec.dcy {
        println!(
            "DCY inner {:?} {} turns/m, outer {:?} {} turns/m, draft {}x, reference {} mm, core/inner/outer {} / {} / {} kg/m³",
            p.inner_hand, p.inner_turns_per_m, p.outer_hand, p.outer_turns_per_m,
            p.draft, p.reference_mm, p.core_kg_m3, p.inner_kg_m3, p.outer_kg_m3
        );
    } else if let Some(p) = spec.acy {
        println!(
            "ACY {} nips/m, entangle factor {}, draft {}x, reference {} mm, core/cover {} / {} kg/m³",
            p.nips_per_m, p.entangle_factor, p.draft, p.reference_mm, p.core_kg_m3, p.cover_kg_m3
        );
    } else if spec.covering != Covering::Plain {
        println!("No authored {:?} process; no bundle estimate.", spec.covering);
    }
    if let Some(b) = reachin_core::covered::Bundle::from_spec(&spec) {
        // ACY uses intermingled nips, not winding or a helical pitch.
        if matches!(spec.covering, Covering::SCY | Covering::DCY) {
            for (i, layer) in b.layers.iter().enumerate() {
                println!("Modeled layer {} pitch at 1x: {:.4} mm", i + 1, layer.pitch(1.));
            }
        }
        println!("Modeled finished density (estimate): {:.2} D", b.finished_denier());
    }
    if let Some(t) = spec.effective_tension_profile() {
        let table = t.table().ok_or("Invalid tension model")?;
        let [u, v] = table.loads([1.5; 2]);
        println!("Tension at 1.5x biaxial stretch: hoop {u:.2} N/m, axial {v:.2} N/m, prior peaks {:?}", t.previous_peak);
    }
    if let Some(needles) = spec.needle_count {
        println!("Machine needles: {needles}");
    }
    if let Some(diameter) = spec.cylinder_diameter_in {
        println!("Machine cylinder: {diameter} in");
    }
    if let Some(gauge) = spec.machine_gauge() {
        println!("Machine gauge {gauge:.2} needles/in");
    }
    Ok(())
}

fn yarn_sample(args:&[String])->Result<(),String>{
    let (mut path,mut out,mut stretch,mut staple)=(None,None,None,None);
    for pair in args.chunks(2){
        let [key,value]=pair else{return Err("Missing argument value".into());};
        match key.as_str(){
            "--spec" if path.is_none()=>path=Some(value),
            "--staple" if staple.is_none()=>staple=Some(value),
            "--out" if out.is_none()=>out=Some(PathBuf::from(value)),
            "--stretch" if stretch.is_none()=>stretch=Some(value.parse::<f64>().map_err(|_|"Invalid stretch")?),
            _=>return Err(format!("Unknown or duplicate option {key}")),
        }
    }
    if let Some(coupon) = staple {
        use std::io::Read;
        if path.is_some() || stretch.is_some() {
            return Err("--staple cannot be combined with --spec or --stretch".into());
        }
        let mut bytes = Vec::new();
        fs::File::open(coupon)
            .and_then(|file| file.take(2 * 1024 * 1024 + 1).read_to_end(&mut bytes))
            .map_err(|e| format!("{coupon}: {e}"))?;
        return reachin_export::staple_sample::export(&bytes, &out.ok_or("Missing --out")?);
    }
    let spec=load_industrial(path.ok_or("Missing --spec")?)?;
    reachin_export::yarn::export_sample(&spec,stretch.unwrap_or(1.),&out.ok_or("Missing --out")?)
}

fn main() -> ExitCode {
    let args: Vec<String> = env::args().skip(1).collect();
    if args.is_empty() {
        print_usage();
        return ExitCode::FAILURE;
    }

    match args[0].as_str() {
        "product-library" | "migrate-product" | "export-product" => {
            match product_commands::run(&args[0], &args[1..]) {
                Ok(()) => ExitCode::SUCCESS,
                Err(error) => {
                    eprintln!("{error}");
                    ExitCode::FAILURE
                }
            }
        }
        "material-look" => match material_look::run(&args[1..]) {
            Ok(()) => ExitCode::SUCCESS,
            Err(e) => { eprintln!("Material look: {e}"); ExitCode::FAILURE }
        },
        "pattern-layers" => match pattern_layers::run(&args[1..]) {
            Ok(()) => ExitCode::SUCCESS,
            Err(e) => { eprintln!("Pattern layers: {e}"); ExitCode::FAILURE }
        },
        "export-source-address" => match source_address::run(&args[1..]) {
            Ok(()) => ExitCode::SUCCESS,
            Err(error) => {
                eprintln!("{error}");
                ExitCode::FAILURE
            }
        },
        "export-charted-pair" => match charted_pair::run(&args[1..]) {
            Ok(()) => ExitCode::SUCCESS,
            Err(error) => {
                eprintln!("{error}");
                ExitCode::FAILURE
            }
        },
        "single-leg" => match single_leg::run(&args[1..]) {
            Ok(()) => ExitCode::SUCCESS,
            Err(e) => { eprintln!("Single-leg export: {e}"); ExitCode::FAILURE }
        },
        "single-leg-damage" => match damage_leg::run(&args[1..]) {
            Ok(()) => ExitCode::SUCCESS,
            Err(e) => { eprintln!("Local damage: {e}"); ExitCode::FAILURE }
        },
        "external-contact-query" => match external_contact_query::run(&args[1..]) {
            Ok(()) => ExitCode::SUCCESS,
            Err(error) => {
                eprintln!("External collider query: {error}");
                ExitCode::FAILURE
            }
        },
        "external-contact-static" => match external_contact_eval::run_static(&args[1..]) {
            Ok(()) => ExitCode::SUCCESS,
            Err(error) => {
                eprintln!("External contact static: {error}");
                ExitCode::FAILURE
            }
        },
        "external-contact-replay" => match external_contact_eval::run_replay(&args[1..]) {
            Ok(()) => ExitCode::SUCCESS,
            Err(error) => {
                eprintln!("External contact replay: {error}");
                ExitCode::FAILURE
            }
        },
        "regional-fit" => match regional_fit::run(&args[1..]) {
            Ok(()) => ExitCode::SUCCESS,
            Err(e) => { eprintln!("Regional fit: {e}"); ExitCode::FAILURE }
        },
        "wear-targets" => match wear_targets::run(&args[1..]) {
            Ok(()) => ExitCode::SUCCESS,
            Err(e) => { eprintln!("Wear targets: {e}"); ExitCode::FAILURE }
        },
        "yarn-sample" => match yarn_sample(&args[1..]){
            Ok(())=>ExitCode::SUCCESS,
            Err(e)=>{eprintln!("{e}");ExitCode::FAILURE}
        },
        "validate-industrial" => match validate_industrial(&args[1..]) {
            Ok(()) => ExitCode::SUCCESS,
            Err(e) => {
                eprintln!("Invalid industrial specification: {e}");
                ExitCode::FAILURE
            }
        },
        "dynamic-experiment" => match run_dynamic_experiment(&args[1..]) {
            Ok(()) => ExitCode::SUCCESS,
            Err(e) => {
                eprintln!("{e}");
                ExitCode::FAILURE
            }
        },
        "decoupled-dynamics" => match run_decoupled_dynamics(&args[1..]) {
            Ok(()) => ExitCode::SUCCESS,
            Err(e) => {
                eprintln!("{e}");
                ExitCode::FAILURE
            }
        },
        "adaptive-refinement" => match adaptive_refinement::run(&args[1..]) {
            Ok(()) => ExitCode::SUCCESS,
            Err(e) => {
                eprintln!("Adaptive refinement: {e}");
                ExitCode::FAILURE
            }
        },
        "list-presets" => {
            for p in PRESETS {
                println!("{:<22} {:<14} {}", p.id, p.label, p.description);
            }
            ExitCode::SUCCESS
        }
        "list-accessory-kits" => {
            for k in ACCESSORY_KITS {
                println!("{:<22} {:<18} {}", k.id, k.name, k.description);
            }
            ExitCode::SUCCESS
        }
        "export" => {
            let mut preset_id: Option<String> = None;
            let mut industrial_path = None;
            let mut recipe_path: Option<PathBuf> = None;
            let mut out_dir: Option<PathBuf> = None;
            let mut overrides = ExportOverrides::default();
            let mut blender_knit_axis = false;
            let mut toe_contact = false;
            let mut contact_render_surface = false;

            let mut i = 1;
            while i < args.len() {
                match parse_common_flag(&args, &mut i, &mut overrides) {
                    Ok(true) => continue,
                    Ok(false) => {}
                    Err(e) => {
                        eprintln!("{e}");
                        print_usage();
                        return ExitCode::FAILURE;
                    }
                }
                match args[i].as_str() {
                    "--contact-render-surface" if !contact_render_surface => {
                        contact_render_surface = true;
                        i += 1;
                    }
                    "--toe-contact" if !toe_contact => {
                        toe_contact = true;
                        i += 1;
                    }
                    "--blender-knit-axis" if !blender_knit_axis => {
                        blender_knit_axis = true;
                        i += 1;
                    }
                    "--industrial" if i + 1 < args.len() && industrial_path.is_none() => {
                        industrial_path = Some(&args[i + 1]);
                        i += 2;
                    }
                    "--preset" if i + 1 < args.len() => {
                        preset_id = Some(args[i + 1].clone());
                        i += 2;
                    }
                    "--recipe" if i + 1 < args.len() => {
                        recipe_path = Some(PathBuf::from(&args[i + 1]));
                        i += 2;
                    }
                    "--out" if i + 1 < args.len() => {
                        out_dir = Some(PathBuf::from(&args[i + 1]));
                        i += 2;
                    }
                    other => {
                        eprintln!("Unknown or incomplete argument: {other}");
                        print_usage();
                        return ExitCode::FAILURE;
                    }
                }
            }

            let Some(out_dir) = out_dir else {
                eprintln!("Missing required --out <dir>");
                return ExitCode::FAILURE;
            };

            let mut recipe = if let Some(path) = recipe_path {
                match fs::read_to_string(&path).and_then(|s| {
                    Recipe::from_json(&s)
                        .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))
                }) {
                    Ok(r) => r,
                    Err(e) => {
                        eprintln!("Failed to load recipe {}: {e}", path.display());
                        return ExitCode::FAILURE;
                    }
                }
            } else if let Some(id) = preset_id {
                match overrides.new_recipe(Some(&id)) {
                    Some(r) => r,
                    None => {
                        eprintln!("Unknown preset: {id}");
                        return ExitCode::FAILURE;
                    }
                }
            } else {
                overrides.new_recipe(None).unwrap()
            };

            if let Some(path) = industrial_path {
                match load_industrial(path) {
                    Ok(spec) => recipe.industrial = spec,
                    Err(e) => {
                        eprintln!("Invalid industrial specification: {e}");
                        return ExitCode::FAILURE;
                    }
                }
            }
            if let Err(err) = overrides.apply(&mut recipe) {
                eprintln!("{err}");
                return ExitCode::FAILURE;
            }

            let camera = overrides.display_camera.unwrap_or_default();
            if contact_render_surface && (toe_contact || blender_knit_axis) {
                eprintln!("--contact-render-surface cannot be combined with --toe-contact or --blender-knit-axis");
                return ExitCode::FAILURE;
            }
            if toe_contact && blender_knit_axis {
                eprintln!("--toe-contact and --blender-knit-axis cannot be combined");
                return ExitCode::FAILURE;
            }
            let result = if toe_contact {
                export_package_with_toe_contact(&recipe, &out_dir, camera)
            } else if contact_render_surface {
                export_package_with_contact_render_surface(&recipe, &out_dir)
            } else if blender_knit_axis {
                export_package_with_blender_knit_axis(&recipe, &out_dir, camera)
            } else {
                export_package_with_camera(&recipe, &out_dir, camera)
            };
            match result {
                Ok(report) => {
                    println!(
                        "Exported {} files to {}",
                        report.files.len(),
                        report.out_dir.display()
                    );
                    println!(
                        "LOD0: {} tris ({} quads) | LOD1: {} tris | LOD2: {} tris",
                        report.lod0_tris, report.lod0_quads, report.lod1_tris, report.lod2_tris
                    );
                    for warning in &report.topology_warnings {
                        eprintln!("Topology warning: {warning}");
                    }
                    for warning in &report.tangent_warnings {
                        eprintln!("Tangent warning: {warning}");
                    }
                    ExitCode::SUCCESS
                }
                Err(e) => {
                    eprintln!("Export failed: {e}");
                    ExitCode::FAILURE
                }
            }
        }
        "export-all" => {
            let mut out_dir: Option<PathBuf> = None;
            let mut overrides = ExportOverrides::default();

            let mut i = 1;
            while i < args.len() {
                match parse_common_flag(&args, &mut i, &mut overrides) {
                    Ok(true) => continue,
                    Ok(false) => {}
                    Err(e) => {
                        eprintln!("{e}");
                        print_usage();
                        return ExitCode::FAILURE;
                    }
                }
                match args[i].as_str() {
                    "--out" if i + 1 < args.len() => {
                        out_dir = Some(PathBuf::from(&args[i + 1]));
                        i += 2;
                    }
                    other => {
                        eprintln!("Unknown or incomplete argument: {other}");
                        print_usage();
                        return ExitCode::FAILURE;
                    }
                }
            }

            let Some(out_dir) = out_dir else {
                eprintln!("Missing required --out <dir>");
                return ExitCode::FAILURE;
            };

            let mut total_files = 0usize;
            for preset in PRESETS {
                let mut recipe = match overrides.new_recipe(Some(preset.id)) {
                    Some(r) => r,
                    None => {
                        eprintln!("Failed to resolve preset '{}'", preset.id);
                        return ExitCode::FAILURE;
                    }
                };
                if let Err(err) = overrides.apply(&mut recipe) {
                    eprintln!("{err}");
                    return ExitCode::FAILURE;
                }
                let preset_dir = out_dir.join(preset.id);
                match export_package_with_camera(&recipe, &preset_dir, overrides.display_camera.unwrap_or_default()) {
                    Ok(report) => {
                        total_files += report.files.len();
                        println!(
                            "Exported preset '{}' ({} files) to {}",
                            preset.id,
                            report.files.len(),
                            report.out_dir.display()
                        );
                        for warning in &report.topology_warnings {
                            eprintln!("Topology warning for '{}': {warning}", preset.id);
                        }
                        for warning in &report.tangent_warnings {
                            eprintln!("Tangent warning for '{}': {warning}", preset.id);
                        }
                    }
                    Err(e) => {
                        eprintln!("Export failed for preset '{}': {e}", preset.id);
                        return ExitCode::FAILURE;
                    }
                }
            }
            println!(
                "Batch export complete: {} presets, {} total files",
                PRESETS.len(),
                total_files
            );
            ExitCode::SUCCESS
        }
        _ => {
            print_usage();
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use reachin_core::{find_preset, find_preset_with_nominal_cut};

    #[test]
    fn external_body_override_keeps_nominal_cuts_for_new_presets_and_default() {
        let external = ExportOverrides {
            body: Some("custom.obj".into()),
            ..Default::default()
        };
        let bundled = ExportOverrides::default();
        for descriptor in PRESETS {
            let custom = external.new_recipe(Some(descriptor.id)).unwrap();
            assert_eq!(custom, find_preset_with_nominal_cut(descriptor.id).unwrap());
            assert_eq!(
                bundled.new_recipe(Some(descriptor.id)).unwrap(),
                find_preset(descriptor.id).unwrap(),
            );
        }
        assert_eq!(
            external.new_recipe(None).unwrap().silhouette.s_end,
            0.78
        );
        assert_eq!(
            bundled.new_recipe(None).unwrap().silhouette.s_end,
            0.66
        );
        let mut authored = Recipe::default();
        authored.silhouette.s_end = 0.77;
        external.apply(&mut authored).unwrap();
        assert_eq!(authored.silhouette.s_end, 0.77);

        let explicit = ExportOverrides {
            body: Some("custom.obj".into()),
            body_axes: Some(BodyAxesOverride::Explicit(BodyInputOrientation::ZUpPositiveY)),
            body_units: Some(BodyInputUnits::Mm),
            ..Default::default()
        };
        let mut fresh = explicit.new_recipe(Some("sheer_20d_black")).unwrap();
        let bundled_fresh = ExportOverrides::default().new_recipe(Some("sheer_20d_black")).unwrap();
        assert_eq!(fresh.industrial, bundled_fresh.industrial);
        explicit.apply(&mut fresh).unwrap();
        assert_eq!(fresh.silhouette.s_end, 0.78);
        assert_eq!(fresh.body_input, Some(ExternalBodyInput {
            orientation: BodyInputOrientation::ZUpPositiveY,
            units: BodyInputUnits::Mm,
        }));
    }

    #[test]
    fn explicit_body_overrides_are_atomic_and_can_reset_to_auto() {
        let mut recipe = Recipe::default();
        let mut over = ExportOverrides {
            body_axes: Some(parse_body_axes("z_up_positive_y").unwrap()),
            body_units: Some(parse_body_units("mm").unwrap()),
            ..Default::default()
        };
        assert!(over.apply(&mut recipe).is_err());
        over.body = Some("body.obj".into());
        over.apply(&mut recipe).unwrap();
        assert_eq!(recipe.body_input, Some(ExternalBodyInput {
            orientation: BodyInputOrientation::ZUpPositiveY,
            units: BodyInputUnits::Mm,
        }));
        ExportOverrides::default().apply(&mut recipe).unwrap();
        assert!(recipe.body_input.is_some());
        over.body_units = None;
        assert!(over.apply(&mut recipe).is_err());
        over.body_axes = Some(parse_body_axes("auto").unwrap());
        over.apply(&mut recipe).unwrap();
        assert!(recipe.body_input.is_none());
        over.body_axes = None;
        over.body_units = Some(BodyInputUnits::Cm);
        assert!(over.apply(&mut recipe).is_err());
        assert!(parse_body_axes("x_up").is_err());
        assert!(parse_body_units("inches").is_err());
    }

    #[test]
    fn cli_flag_parsers_and_overrides_work() {
        assert_eq!(parse_normal("dx").unwrap(), NormalConvention::DirectX);
        assert_eq!(parse_normal("gl").unwrap(), NormalConvention::OpenGL);
        assert!(parse_normal("vulkan").is_err());
        assert_eq!(parse_fit_basis("preview").unwrap(), ExportFitBasis::PreviewShape);
        assert_eq!(parse_fit_basis("target-neutral").unwrap(), ExportFitBasis::TargetNeutral);
        assert!(parse_fit_basis("guess").is_err());

        assert_eq!(parse_style("photoreal").unwrap(), StyleProfile::PhotorealPbr);
        assert_eq!(parse_style("stylized").unwrap(), StyleProfile::StylizedPbr);
        assert_eq!(parse_style("anime").unwrap(), StyleProfile::AnimeNpr);
        assert!(parse_style("toon").is_err());

        let args: Vec<String> = [
            "--resolution",
            "512",
            "--normal",
            "gl",
            "--fit-basis",
            "target-neutral",
            "--style",
            "anime",
            "--body",
            "assets/metahuman.obj",
            "--runs",
            "0.65",
            "--anisotropy",
            "0",
            "--axis-rotation",
            "0.5",
            "--micro-normal",
            "0.25",
            "--roughness-variation",
            "1",
            "--optics-v1",
            "--strict-topology",
        ]
        .iter()
        .map(|s| s.to_string())
        .collect();
        let mut overrides = ExportOverrides::default();
        let mut i = 0;
        while i < args.len() {
            assert!(parse_common_flag(&args, &mut i, &mut overrides).unwrap());
        }

        assert!(overrides.optics_v1);
        let mut recipe = Recipe::default();
        overrides.apply(&mut recipe).unwrap();
        assert!(recipe.export.optics_v1);
        assert_eq!(recipe.export.macro_resolution, 512);
        assert_eq!(recipe.export.normal_convention, NormalConvention::OpenGL);
        assert_eq!(recipe.export.fit_basis, ExportFitBasis::TargetNeutral);
        assert_eq!(recipe.style.profile, StyleProfile::AnimeNpr);
        assert_eq!(
            recipe.body_mesh_path.as_deref(),
            Some("assets/metahuman.obj")
        );
        assert!((recipe.textile.damage_runs - 0.65).abs() < 1e-5);
        assert_eq!(recipe.textile.anisotropy_override, Some(0.0));
        assert_eq!(recipe.textile.axis_rotation_override, Some(0.5));
        assert_eq!(recipe.textile.micro_normal_override, Some(0.25));
        assert_eq!(recipe.textile.roughness_variation_override, Some(1.0));
        assert!(recipe.export.require_style_topology);

        let bad_runs: Vec<String> = ["--runs", "1.5"].iter().map(|s| s.to_string()).collect();
        let mut bad_ov = ExportOverrides::default();
        let mut j = 0;
        assert!(parse_common_flag(&bad_runs, &mut j, &mut bad_ov).is_err());
    }
}
