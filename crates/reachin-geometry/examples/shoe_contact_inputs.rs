//! Generate deliberately separate, posed foot-local QA inputs; not an engineering export.
use glam::{Mat4, Vec3};
use reachin_body::{BodySource, SkinPalette, evaluate_pose, skeleton::bones};
use reachin_core::{BuiltinMannequin, CutType, ExportFitBasis, PosePreset, Recipe};
use reachin_geometry::{GeneratedMesh, generate_stocking_assets_for_body};
use std::{
    env, fs,
    io::{BufWriter, Write},
    path::{Path, PathBuf},
};

#[derive(Clone, Copy)]
enum Foot {
    Left,
    Right,
}
impl Foot {
    fn name(self) -> &'static str {
        match self {
            Self::Left => "L",
            Self::Right => "R",
        }
    }
    fn joint(self) -> usize {
        match self {
            Self::Left => bones::FOOT_L,
            Self::Right => bones::FOOT_R,
        }
    }
    fn anchor(self) -> usize {
        match self {
            Self::Left => 2,
            Self::Right => 5,
        }
    }
}

/// The OBJ vt records carry side membership and source longitudinal coordinate,
/// not display UVs; faces deliberately have position indices only.
fn dump(
    mesh: &GeneratedMesh,
    palette: &SkinPalette,
    output: &Path,
    side: Foot,
) -> Result<(), String> {
    let matrix = Mat4::from_cols_array_2d(&palette.matrices[side.joint()]);
    let anchor = palette.leg_joints[side.anchor()];
    let origin = Vec3::new(anchor[0], anchor[1], anchor[2]);
    let x = matrix.transform_vector3(Vec3::X).normalize();
    let y = matrix.transform_vector3(Vec3::Y).normalize();
    let z = matrix.transform_vector3(Vec3::Z).normalize();
    let mut file = BufWriter::new(fs::File::create(output).map_err(|e| e.to_string())?);
    for vertex in &mesh.vertices {
        let rest = Vec3::from_array(vertex.position);
        let sum: f32 = vertex.weights.iter().sum();
        if !sum.is_finite() || sum <= 0.0001 {
            return Err("non-finite or missing skin weights".into());
        }
        let p = vertex
            .joints
            .iter()
            .zip(vertex.weights)
            .fold(Vec3::ZERO, |q, (&i, weight)| {
                q + Mat4::from_cols_array_2d(&palette.matrices[i as usize]).transform_point3(rest)
                    * (weight / sum)
            });
        let d = p - origin;
        let local = Vec3::new(d.dot(x), d.dot(y), d.dot(z));
        if !local.is_finite() || !vertex.s_param.is_finite() {
            return Err("invalid posed triangle data".into());
        }
        writeln!(file, "v {:.9} {:.9} {:.9}", local.x, local.y, local.z)
            .map_err(|e| e.to_string())?;
    }
    for vertex in &mesh.vertices {
        writeln!(
            file,
            "vt {} {:.9}",
            u8::from(vertex.position[0] > 0.0),
            vertex.s_param
        )
        .map_err(|e| e.to_string())?;
    }
    for t in mesh.indices.as_chunks::<3>().0 {
        writeln!(file, "f {} {} {}", t[0] + 1, t[1] + 1, t[2] + 1).map_err(|e| e.to_string())?;
    }
    file.flush().map_err(|e| e.to_string())
}

fn sample(mut recipe: Recipe, side: Foot, out: &Path, case: &str) -> Result<(), String> {
    recipe.validate_industrial()?;
    if !recipe.uses_bundled_cc0()
        || recipe.pose.animate_walk
        || recipe.industrial.dynamics.is_some_and(|c| c.enabled)
        || !matches!(
            recipe.pose.preset,
            PosePreset::HighHeel | PosePreset::SeatedCrossed
        )
    {
        return Err("expected selected bundled CC0 HighHeel/SeatedCrossed static pose".into());
    }
    // Match the static export's selected fit basis, without turning these
    // posed QA meshes into an engineering asset. Preserve the authored input
    // alongside the effective bounded control; neither is a pressure measure.
    let authored_squish = recipe.silhouette.thigh_squish;
    if !authored_squish.is_finite() {
        return Err("expected finite authored thigh squish".into());
    }
    recipe.sanitize();
    let fit_basis = match recipe.export.fit_basis {
        ExportFitBasis::PreviewShape => "preview_shape",
        ExportFitBasis::TargetNeutral => {
            recipe.silhouette.thigh_squish = 0.0;
            "target_neutral"
        }
    };
    let effective_squish = recipe.silhouette.thigh_squish;
    let source = BodySource::from_recipe(&recipe)?;
    let body = source.load()?;
    let assets = generate_stocking_assets_for_body(&recipe, body.as_ref());
    if assets.lod0.indices.is_empty() {
        return Err("no stocking geometry".into());
    }
    let palette = evaluate_pose(body.skeleton(), &recipe.pose, 0.0);
    fs::create_dir(out).map_err(|e| e.to_string())?;
    dump(&assets.body_preview, &palette, &out.join("body.obj"), side)?;
    dump(&assets.lod0, &palette, &out.join("stocking.obj"), side)?;
    // The case label and side are fixed enum/CLI choices, not local file paths.
    fs::write(
        out.join("case.json"),
        format!(
            "{{\"schema\":2,\"case\":\"{case}\",\"side\":\"{}\",\"mannequin\":\"{}\",\"pose\":\"{:?}\",\"cut_type\":\"{:?}\",\"body_source\":\"bundled_cc0\",\"fit_basis\":\"{fit_basis}\",\"authored_thigh_squish\":{authored_squish},\"effective_thigh_squish\":{effective_squish},\"units\":\"metres\",\"coordinates\":\"posed_foot_local_xyz\",\"vertex_metadata\":\"vt_side_s_not_uv\"}}\n",
            side.name(),
            source.manifest_id(),
            recipe.pose.preset,
            recipe.silhouette.cut_type
        ),
    )
    .map_err(|e| e.to_string())?;
    Ok(())
}

fn fixture_recipe(mannequin: BuiltinMannequin, pose: PosePreset, cut: CutType) -> Recipe {
    let mut recipe = Recipe::default();
    recipe.pose.mannequin = mannequin;
    recipe.pose.preset = pose;
    recipe.pose.hip_shift = 0.0;
    recipe.pose.knee_bend = 0.0;
    recipe.pose.heel_arch = 0.0;
    recipe.silhouette.cut_type = cut;
    recipe.silhouette.s_end = recipe.default_s_end_for_cut(cut);
    recipe.silhouette.thigh_squish = 0.0;
    recipe.export.fit_basis = ExportFitBasis::PreviewShape;
    recipe
}

fn reference_suite(root: &Path) -> Result<(), String> {
    fs::create_dir(root).map_err(|e| e.to_string())?;
    for (mannequin, name) in [
        (BuiltinMannequin::Cc0FemaleStandard, "standard"),
        (BuiltinMannequin::Cc0FemaleGeneric, "generic"),
        (BuiltinMannequin::Cc0FemaleAthletic, "athletic"),
    ] {
        for (pose, pose_name) in [
            (PosePreset::HighHeel, "heel"),
            (PosePreset::SeatedCrossed, "seated"),
        ] {
            let recipe = fixture_recipe(mannequin, pose, CutType::Pantyhose);
            for side in [Foot::Left, Foot::Right] {
                let case = format!("{name}-{pose_name}-{}", side.name());
                sample(recipe.clone(), side, &root.join(&case), &case)?;
            }
        }
    }
    Ok(())
}

/// Thigh-high, rather than pantyhose, has a welt that exercises the
/// analytical preview indentation. Each OBJ contains the full posed mesh
/// in the selected foot frame; only the actual diagnostic patch is local.
fn fit_basis_suite(root: &Path) -> Result<(), String> {
    fs::create_dir(root).map_err(|e| e.to_string())?;
    for (name, basis, squish) in [
        ("preview-zero", ExportFitBasis::PreviewShape, 0.0),
        ("preview-authored", ExportFitBasis::PreviewShape, 0.65),
        ("target-neutral", ExportFitBasis::TargetNeutral, 0.65),
    ] {
        let mut recipe = fixture_recipe(
            BuiltinMannequin::Cc0FemaleStandard,
            PosePreset::HighHeel,
            CutType::ThighHigh,
        );
        recipe.export.fit_basis = basis;
        recipe.silhouette.thigh_squish = squish;
        sample(recipe, Foot::Left, &root.join(name), name)?;
    }
    Ok(())
}

fn run() -> Result<(), String> {
    let args: Vec<_> = env::args().skip(1).collect();
    match args.as_slice() {
        [suite, out] if suite == "--reference-suite" => reference_suite(Path::new(out)),
        [suite, out] if suite == "--fit-basis-suite" => fit_basis_suite(Path::new(out)),
        [arg_recipe, path, arg_side, side, arg_out, out]
            if arg_recipe == "--recipe" && arg_side == "--side" && arg_out == "--out" =>
        {
            let side = match side.as_str() {
                "left" => Foot::Left,
                "right" => Foot::Right,
                _ => return Err("side must be left or right".into()),
            };
            let path = PathBuf::from(path);
            let recipe = Recipe::from_json(&fs::read_to_string(path).map_err(|e| e.to_string())?)
                .map_err(|e| e.to_string())?;
            sample(recipe, side, Path::new(out), "custom")
        }
        _ => Err("usage: shoe_contact_inputs --reference-suite <new-directory> | --fit-basis-suite <new-directory> | --recipe <recipe.rsk.json> --side left|right --out <new-directory>".into()),
    }
}

fn main() {
    if let Err(error) = run() {
        eprintln!("{error}");
        std::process::exit(1);
    }
}
