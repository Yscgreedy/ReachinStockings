//! CPU-only compilation of bind-pose geometry, material, textures and diagnostics.

use reachin_body::{BodyAlignment, BodyProfile, BodySource, ImportedBodyMesh, Skeleton};
use reachin_core::{
    ExportFitBasis, GarmentClass, OpenPbrSurface, Recipe, SCHEMA_VERSION,
    render_budget::{MAX_RENDER_TRIANGLES, RenderBudgetReport, RenderBudgetPlan},
    StockingSilhouette,
    strain::Reference,
};
use reachin_geometry::{
    GeneratedMesh, StockingAssetSet, generate_stocking_assets_for_body,
    render_subdivision::{CurvedRenderReport, LinearSubdivisionPlan, SubdivisionLimits},
    style_topology::{StyleTopology, inspect_style_topology, inspect_subdivision_style_topology},
};
use reachin_textile::{BakedOpticsV1, BakedTextureSet, baker::{DyeRaster, bake_with_field_and_dye}};

use crate::{
    garment_stretch, glb::PreparedGlb, style_topology_warning, validate_optics_v1_resolution,
};

/// Body geometry for a file-free call. No path is opened by either variant.
pub enum StaticBody<'a> {
    /// Select the embedded mannequin in recipe.pose. Reject external-body recipes.
    Bundled,
    /// Source-space positions and zero-based triangle list. Overrides any path
    /// and satisfies body_mesh_required. Set recipe.body_input for known axes/units.
    Mesh {
        positions: &'a [[f32; 3]],
        indices: &'a [u32],
    },
}

/// One requested LOD, in increasing order starting at zero.
pub struct StaticLod {
    pub topology: StyleTopology,
    /// Original proximity diagnostic on refined points; not the authoritative
    /// topology proof because tiny legitimate edges can be merged by it.
    pub proximity_diagnostic: Option<StyleTopology>,
    pub(crate) filename: &'static str,
    pub(crate) prepared: PreparedGlb,
}

impl StaticLod {
    /// Render vertices after tangent-domain splitting. V remains in the
    /// bottom-left mesh convention (convert to 1-V for glTF).
    pub fn mesh(&self) -> &GeneratedMesh {
        self.prepared.mesh()
    }

    /// False when degenerate external UVs require host tangent reconstruction.
    pub fn has_tangents(&self) -> bool {
        self.prepared.tangent_omission().is_none()
    }
}

/// Owned, host-independent bind-pose result. No encoded files or GPU resources.
pub struct StaticAssets {
    /// Original meshes before tangent splits, including accessory geometry,
    /// preview body and optional contact data in source mesh vertex order.
    pub assets: StockingAssetSet,
    pub lods: Vec<StaticLod>,
    /// LOD0 render density receipt. Coarse fit, bake and contact data keep their original indices.
    pub render_triangle_budget: Option<RenderBudgetReport>,
    pub skeleton: Skeleton,
    pub alignment: Option<BodyAlignment>,
    pub reference: Option<Reference>,
    pub pbr: OpenPbrSurface,
    /// OpenPBR slots in the same order as each LOD's accessory parts.
    pub accessory_materials: [Vec<OpenPbrSurface>; 3],
    /// Raw images using the requested standalone normal convention.
    pub textures: BakedTextureSet,
    pub optical_footprint: Option<BakedOpticsV1>,
    pub topology_warnings: Vec<String>,
    pub tangent_warnings: Vec<String>,
}

/// Generate static assets from an embedded or caller-supplied body. Host scene
/// settings, including the optional display camera, do not affect this result.
///
/// ```no_run
/// use reachin_core::Recipe;
/// use reachin_export::{StaticBody, generate_static_assets};
///
/// fn from_host(recipe: &Recipe, points: &[[f32; 3]], triangles: &[u32]) -> Result<(), String> {
///     let body = StaticBody::Mesh { positions: points, indices: triangles };
///     let output = generate_static_assets(recipe, body)?;
///     let lod = &output.lods[0];
///     assert!(!lod.mesh().indices.is_empty());
///     Ok(())
/// }
/// ```
pub fn generate_static_assets(
    recipe: &Recipe,
    body: StaticBody<'_>,
) -> Result<StaticAssets, String> {
    validate_recipe(recipe)?;
    match body {
        StaticBody::Bundled => {
            let source = BodySource::from_recipe(recipe)?;
            if source.is_external() {
                return Err("external mannequin recipe requires in-memory mesh data".into());
            }
            compile(recipe, source.load()?.as_ref(), false)
        }
        StaticBody::Mesh { positions, indices } => {
            let profile = ImportedBodyMesh::from_positions_with_input(
                positions
                    .iter()
                    .copied()
                    .map(glam::Vec3::from_array)
                    .collect(),
                indices.to_vec(),
                recipe.body_input,
            )?;
            compile(recipe, &profile, true)
        }
    }
}

pub(crate) fn validate_recipe(recipe: &Recipe) -> Result<(), String> {
    recipe.validate_industrial()?;
    if recipe.schema_version != SCHEMA_VERSION {
        return Err(format!(
            "Unsupported schema_version {:?}; this exporter expects {:?}",
            recipe.schema_version, SCHEMA_VERSION
        ));
    }
    if recipe.garment_class != GarmentClass::Stocking {
        return Err(format!(
            "Unsupported garment_class {:?}; only 'stocking' can be exported",
            recipe.garment_class
        ));
    }

    validate_optics_v1_resolution(&recipe.export)?;
    for (field, value) in [
        ("coat_weight_override", recipe.textile.coat_weight_override),
        (
            "specular_roughness_override",
            recipe.textile.specular_roughness_override,
        ),
        ("specular_weight_override", recipe.textile.specular_weight_override),
        ("coat_roughness_override", recipe.textile.coat_roughness_override),
        ("anisotropy_override", recipe.textile.anisotropy_override),
        (
            "axis_rotation_override",
            recipe.textile.axis_rotation_override,
        ),
        (
            "micro_normal_override",
            recipe.textile.micro_normal_override,
        ),
        (
            "roughness_variation_override",
            recipe.textile.roughness_variation_override,
        ),
    ] {
        if value.is_some_and(|value| !(0.0..=1.0).contains(&value)) {
            return Err(format!("{field} must be null or a finite number in 0..=1"));
        }
    }

    Ok(())
}

const SUBDIVISION_LIMITS: SubdivisionLimits = SubdivisionLimits {
    max_triangles: MAX_RENDER_TRIANGLES,
    max_vertices: MAX_RENDER_TRIANGLES,
    max_bytes: 64 * 1024 * 1024,
};
const MAX_TANGENT_SPLIT_VERTICES: usize = 480_000;

fn lod0_plan(budget: RenderBudgetPlan, basis: &GeneratedMesh) -> Result<LinearSubdivisionPlan, String> {
    let plan = LinearSubdivisionPlan::new(
        &basis.indices,
        basis.vertices.len(),
        budget.subdivision_levels(),
        SUBDIVISION_LIMITS,
    )
    .map_err(|err| format!("static render subdivision preflight: {err}"))?;
    let stats = plan.stats();
    // Bound later tangent and ABI vertex streams independently of the helper.
    // Mikk may split every corner off its original vertex. This is a count
    // bound, not a process-memory measurement.
    if stats
        .triangles
        .checked_mul(3)
        .and_then(|corners| stats.vertices.checked_add(corners))
        .is_none_or(|vertices| vertices > MAX_TANGENT_SPLIT_VERTICES)
    {
        return Err(format!(
            "static render subdivision: tangent-split vertex bound exceeds {MAX_TANGENT_SPLIT_VERTICES}"
        ));
    }
    Ok(plan)
}

fn refine_lod0(
    budget: RenderBudgetPlan,
    basis: &GeneratedMesh,
    released: Option<&GeneratedMesh>,
    silhouette: &StockingSilhouette,
) -> Result<(GeneratedMesh, Option<GeneratedMesh>, StyleTopology), String> {
    let plan = lod0_plan(budget, basis)?;
    let (refined, refined_released) = plan.apply_pair(basis, released)
        .map_err(|err| format!("static render subdivision: {err}"))?;
    let refined_topology = inspect_subdivision_style_topology(basis, &refined, &plan, silhouette)
        .map_err(|err| format!("static render subdivision topology: {err}"))?;
    if let (Some(source_release), Some(render_release)) = (released, &refined_released) {
        inspect_subdivision_style_topology(source_release, render_release, &plan, silhouette)
            .map_err(|err| format!("static render subdivision released topology: {err}"))?;
    }
    Ok((refined, refined_released, refined_topology))
}

pub(crate) fn compile(
    recipe: &Recipe,
    body: &dyn BodyProfile,
    external: bool,
) -> Result<StaticAssets, String> {
    let neutral_recipe = (recipe.export.fit_basis == ExportFitBasis::TargetNeutral).then(|| {
        let mut neutral = recipe.clone();
        neutral.silhouette.thigh_squish = 0.0;
        neutral
    });
    let fit_recipe = neutral_recipe.as_ref().unwrap_or(recipe);
    let assets = generate_stocking_assets_for_body(fit_recipe, body);
    compile_assets(recipe, fit_recipe, body, external, assets, false)
}

/// Bounded, explicit consumer of the guarded toe-fit implementation.
pub(crate) fn compile_toe_contact(
    recipe: &Recipe,
    body: &dyn BodyProfile,
) -> Result<(StaticAssets, reachin_geometry::toe_contact::ToeFit), String> {
    use reachin_core::{BuiltinMannequin, CutType, PosePreset};
    if recipe.pose.mannequin == BuiltinMannequin::Cc0FemaleGeneric
        || recipe.silhouette.cut_type != CutType::Pantyhose
        || recipe.silhouette.open_toe
        || recipe.pose.preset != PosePreset::Relaxed
        || recipe.pose.knee_bend != 0.0
        || recipe.pose.hip_shift != 0.0
        || recipe.pose.heel_arch != 0.0
        || recipe.pose.animate_walk
        || recipe.export.display_scene
        || !recipe.accessories.is_empty()
    {
        return Err("Toe-contact export supports neutral bundled Standard/Athletic closed pantyhose without accessories or display scenes".into());
    }
    // For this bounded opt-in, expose only exact uniform levels. The normal
    // exporter keeps its broader custom target/shortfall semantics unchanged.
    if matches!(recipe.export.render_triangle_budget, Some(reachin_core::render_budget::RenderTriangleBudget::Custom { .. })) {
        return Err("Toe-contact export supports only original, 4x and 16x render budgets; custom targets are not supported".into());
    }
    let mut fit_recipe = recipe.clone();
    if recipe.export.fit_basis == ExportFitBasis::TargetNeutral {
        fit_recipe.silhouette.thigh_squish = 0.0;
    }
    if fit_recipe.silhouette.thigh_squish != 0.0 {
        return Err("Toe-contact export requires zero generation thigh squish (use --fit-basis target-neutral)".into());
    }
    let (assets, fit) = reachin_geometry::toe_contact::generate_with_toe_contact(&fit_recipe, body);
    if let Some(reason) = fit.fallback {
        return Err(format!("Toe-contact fit refused: {reason}"));
    }
    let compiled = compile_assets(recipe, &fit_recipe, body, false, assets, false)?;
    Ok((compiled, fit))
}

pub(crate) fn validate_contact_render_recipe(recipe: &Recipe) -> Result<(), String> {
    use reachin_core::{BuiltinMannequin, CutType, PosePreset, render_budget::RenderTriangleBudget};
    if !recipe.uses_bundled_cc0()
        || recipe.pose.mannequin != BuiltinMannequin::Cc0FemaleStandard
        || recipe.pose.preset != PosePreset::Relaxed
        || recipe.pose.knee_bend != 0.0
        || recipe.pose.hip_shift != 0.0
        || recipe.pose.heel_arch != 0.0
        || recipe.pose.animate_walk
        || recipe.silhouette.cut_type != CutType::Pantyhose
        || recipe.silhouette.open_toe
        || recipe.export.fit_basis != ExportFitBasis::TargetNeutral
        || recipe.export.render_triangle_budget != Some(RenderTriangleBudget::Fourfold {})
        || recipe.export.display_scene
        || recipe.export.export_body_squish_morph
        || !recipe.accessories.is_empty()
    {
        return Err("Contact render surface requires bundled Standard Relaxed closed pantyhose, target-neutral fit, 4x render budget, and no display, accessories or morph delivery".into());
    }
    Ok(())
}

pub(crate) fn compile_contact_render_surface(
    recipe: &Recipe,
    body: &dyn BodyProfile,
) -> Result<(StaticAssets, CurvedRenderReport), String> {
    validate_contact_render_recipe(recipe)?;
    let mut fit = recipe.clone();
    fit.silhouette.thigh_squish = 0.0;
    let (assets, provenance) = reachin_geometry::generate_stocking_assets_with_provenance(&fit, body);
    let (assets, curved) = compile_assets_inner(
        recipe, &fit, body, false, assets, false, CompileOptions { dye: None, curved: Some(&provenance) },
    )?;
    Ok((assets, curved.ok_or("Missing curved render receipt")?))
}

struct CompileOptions<'a> {
    dye: Option<&'a DyeRaster>,
    curved: Option<&'a reachin_geometry::mesher::AssetProvenance>,
}

type SingleLegCompilation = (
    StaticAssets,
    reachin_geometry::SingleLegSource,
    Option<Vec<reachin_geometry::SourceFaceReference>>,
    Option<reachin_geometry::RetainedLodReference>,
);

pub(crate) fn compile_single_leg(
    recipe: &Recipe,
    side: reachin_core::leg_override::LegSide,
    chart_map: Option<&crate::chart_reference::ChartMap>,
    retained_lods: bool,
) -> Result<SingleLegCompilation, String> {
    compile_single_leg_with_dye(recipe, side, chart_map, retained_lods, None)
}

pub(crate) fn compile_single_leg_with_dye(
    recipe: &Recipe,
    side: reachin_core::leg_override::LegSide,
    chart_map: Option<&crate::chart_reference::ChartMap>,
    retained_lods: bool,
    dye: Option<&DyeRaster>,
) -> Result<SingleLegCompilation, String> {
    validate_recipe(recipe)?;
    if recipe.export.render_triangle_budget.is_some() || recipe.export.display_scene {
        return Err("single-leg export does not yet support render subdivision or display scenes".into());
    }
    let (assets, receipt, faces, retained) = if let Some(map)=chart_map {
        let (assets, receipt, faces, retained)=if retained_lods {
            let (assets,receipt,faces,retained)=reachin_geometry::generate_single_leg_assets_with_retained_reference(recipe,side)?;
            (assets,receipt,faces,Some(retained))
        } else {
            let (assets,receipt,faces)=reachin_geometry::generate_single_leg_assets_with_reference(recipe,side)?;
            (assets,receipt,faces,None)
        };
        // Reject missing, wrong-side or stale authored data before the costly
        // render/tangent preparation and material bake.
        map.validate_source(&assets.body_preview,&faces)?;
        (assets, receipt, Some(faces), retained)
    } else {
        if retained_lods { return Err("retained LOD chart requires a chart map".into()); }
        let (assets, receipt) = reachin_geometry::generate_single_leg_assets(recipe, side)?;
        (assets, receipt, None, None)
    };
    let mut neutral = recipe.clone();
    neutral.silhouette.thigh_squish = 0.0;
    let body = BodySource::Bundled(neutral.pose.mannequin).load()?;
    Ok((compile_assets_with_dye(recipe, &neutral, body.as_ref(), false, assets, true, dye)?, receipt, faces, retained))
}

pub(crate) fn compile_assets(
    recipe: &Recipe,
    fit_recipe: &Recipe,
    body: &dyn BodyProfile,
    external: bool,
    assets: StockingAssetSet,
    single_leg: bool,
) -> Result<StaticAssets, String> {
    compile_assets_with_dye(recipe, fit_recipe, body, external, assets, single_leg, None)
}

pub(crate) fn compile_assets_with_dye(
    recipe: &Recipe,
    fit_recipe: &Recipe,
    body: &dyn BodyProfile,
    external: bool,
    assets: StockingAssetSet,
    single_leg: bool,
    dye: Option<&DyeRaster>,
) -> Result<StaticAssets, String> {
    compile_assets_inner(recipe, fit_recipe, body, external, assets, single_leg,
        CompileOptions { dye, curved: None }).map(|(assets, _)| assets)
}

fn compile_assets_inner(
    recipe: &Recipe,
    fit_recipe: &Recipe,
    body: &dyn BodyProfile,
    external: bool,
    assets: StockingAssetSet,
    single_leg: bool,
    options: CompileOptions<'_>,
) -> Result<(StaticAssets, Option<CurvedRenderReport>), String> {
    if assets.lod0.indices.is_empty()
        || (recipe.export.export_lods
            && (assets.lod1.indices.is_empty() || assets.lod2.indices.is_empty()))
    {
        return Err("No garment triangles at this cut range on the selected body".to_owned());
    }
    let render_plan = recipe
        .export
        .render_triangle_budget
        .map(|budget| budget.plan(assets.lod0.tri_count()))
        .transpose()?;
    let lods = [
        ("stocking_lod0.glb", &assets.lod0),
        ("stocking_lod1.glb", &assets.lod1),
        ("stocking_lod2.glb", &assets.lod2),
    ];
    let lod_count = if recipe.export.export_lods {
        lods.len()
    } else {
        1
    };
    let lods = &lods[..lod_count];
    let topology: Vec<_> = lods
        .iter()
        .map(|&(name, mesh)| (name, if single_leg {
            reachin_geometry::style_topology::inspect_single_leg_style_topology(mesh, &fit_recipe.silhouette)
        } else { inspect_style_topology(mesh, &fit_recipe.silhouette) }))
        .collect();
    let topology_warnings: Vec<_> = topology
        .iter()
        .filter(|(_, status)| !status.matches_style())
        .map(|(name, status)| style_topology_warning(name, status))
        .collect();
    if (single_leg || recipe.export.require_style_topology) && !topology_warnings.is_empty() {
        return Err(format!(
            "Style topology mismatch: {}",
            topology_warnings.join("; ")
        ));
    }
    let release_assets = if !single_leg && recipe.export.export_body_squish_morph
        && !external
        && lods
            .iter()
            .any(|(_, mesh)| mesh.squish_morph_deltas.iter().flatten().any(|&d| d != 0.0))
    {
        let mut release_recipe = fit_recipe.clone();
        release_recipe.silhouette.thigh_squish = 0.0;
        Some(generate_stocking_assets_for_body(&release_recipe, body))
    } else {
        None
    };
    let release_lods = release_assets
        .as_ref()
        .map(|assets| [&assets.lod0, &assets.lod1, &assets.lod2]);

    let mut tangent_warnings = Vec::new();
    let mut prepared_lods = Vec::with_capacity(lod_count);
    let mut curved_report = None;
    for (i, ((filename, topology), (_, basis))) in topology.into_iter().zip(lods).enumerate() {
        let released = release_lods.map(|meshes| meshes[i]);
        let (prepared, topology, proximity_diagnostic) = if let Some(plan) =
            render_plan.filter(|plan| i == 0 && plan.subdivision_levels() > 0)
        {
            let (refined, refined_released, refined_topology) = if let Some(provenance) = options.curved {
                if released.is_some() {
                    return Err("Contact render surface does not accept a released endpoint".into());
                }
                let result = lod0_plan(plan, basis)?.reconstruct_closed_calf_knee(
                    basis, &assets.body_preview, &fit_recipe.silhouette, provenance,
                )?;
                curved_report = Some(result.report);
                (result.mesh, None, result.topology)
            } else {
                refine_lod0(plan, basis, released, &fit_recipe.silhouette)?
            };
            let proximity = inspect_style_topology(&refined, &fit_recipe.silhouette);
            let prepared = PreparedGlb::new(&refined, refined_released.as_ref(), false)
                .map_err(|err| format!("static render subdivision tangent rebuild: {err}"))?;
            (prepared, refined_topology, Some(proximity))
        } else {
            (PreparedGlb::new(basis, released, external)?, topology, None)
        };
        if let Some(report) = prepared.tangent_omission() {
            tangent_warnings.push(format!(
                "{filename}: omitted TANGENT because {} UV-degenerate triangles have {} corners without a MikkTSpace basis. The importer may reconstruct tangents, but a collapsed UV chart cannot provide reliable directional normal mapping.",
                report.missing_triangles, report.missing_corners
            ));
        }
        prepared_lods.push(StaticLod {
            filename,
            topology,
            proximity_diagnostic,
            prepared,
        });
    }

    let render_triangle_budget = render_plan
        .map(|plan| plan.verify(prepared_lods[0].mesh().tri_count()))
        .transpose()?;
    drop(release_assets);

    let stretch_at = garment_stretch(&assets.lod0.vertices);
    let reference = reachin_core::strain::Reference::from_recipe(fit_recipe);
    let field = reference.map(|r| {
        reachin_geometry::strain::RestField::new(
            &assets.lod0,
            r,
            fit_recipe.export.macro_resolution.clamp(256, 4096),
        )
    });
    let (textures, optical_footprint) = bake_with_field_and_dye(
        fit_recipe,
        stretch_at,
        |y, row| {
            if let Some(field) = &field {
                field.row(y, row);
            }
        },
        recipe.export.optics_v1,
        options.dye,
    )?;
    let pbr = OpenPbrSurface::from_recipe(fit_recipe);

    let accessory_materials = [
        &assets.accessories_lod0,
        &assets.accessories_lod1,
        &assets.accessories_lod2,
    ]
    .map(|parts| {
        parts
            .iter()
            .map(|part| {
                OpenPbrSurface::from_accessory_material(&part.material, fit_recipe.style.profile)
            })
            .collect()
    });
    Ok((StaticAssets {
        assets,
        lods: prepared_lods,
        render_triangle_budget,
        skeleton: body.skeleton().clone(),
        alignment: body.source_alignment().copied(),
        reference,
        pbr,
        accessory_materials,
        textures,
        optical_footprint,
        topology_warnings,
        tangent_warnings,
    }, curved_report))
}
