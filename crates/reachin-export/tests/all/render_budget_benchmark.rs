//! Reproducible #109 render-budget benchmark (bundled + imported bodies) and
//! #111 tangent/endpoint export audits for closed-toe, open-toe, degenerate-UV
//! and paired squish endpoints. Wall times are printed, never asserted.

use std::time::Instant;

use glam::Vec3;
use reachin_core::{
    BodyInputOrientation, BodyInputUnits, BuiltinMannequin, ExportFitBasis, ExternalBodyInput,
    Recipe,
    adaptive_refinement::{
        AdaptiveMetricWeights, AdaptivePriorityMultipliers, AdaptiveRefinementConfig,
    },
    render_budget::{MAX_RENDER_TRIANGLES, RenderBudgetShortfall, RenderTriangleBudget, RenderTriangleCount},
};
use reachin_export::{
    StaticAssets, StaticBody, generate_static_assets,
    attribute_audit::{audit_orthogonal_tangents, audit_paired_endpoint_tangents},
};
use reachin_geometry::{
    GarmentVertex, GeneratedMesh,
    adaptive_subdivision::{AdaptiveSignalInputs, AdaptiveSubdivisionPlan},
    render_subdivision::SubdivisionLimits,
};

const OBJ: &str = include_str!("../../../reachin-body/assets/mannequins/cc0_female_lower.obj");

fn fast_recipe(open_toe: bool) -> Recipe {
    let mut recipe = Recipe::default();
    recipe.silhouette.open_toe = open_toe;
    recipe.export.macro_resolution = 128;
    recipe.export.micro_resolution = 32;
    recipe
}

/// Deterministic synthetic imported body: the CC0 lower-body OBJ re-expressed
/// as an external Z-up, centimetre mesh (rotate Y-up -> Z-up, scale x100,
/// translate) so the full external-axis/unit normalization path is exercised.
fn synthetic_imported_body() -> (Vec<[f32; 3]>, Vec<u32>) {
    let (mut positions, mut indices) = (Vec::new(), Vec::new());
    for line in OBJ.lines() {
        let mut f = line.split_whitespace();
        match f.next() {
            Some("v") => {
                let p: Vec<f32> = f.map(|s| s.parse().unwrap()).collect();
                // (x, y, z) Y-up -> (x, -z, y) Z-up with +Y forward becoming -Z.
                positions.push([p[0] * 100.0 + 12.0, -p[2] * 100.0 - 7.0, p[1] * 100.0 + 3.0]);
            }
            Some("f") => {
                let v: Vec<u32> = f
                    .map(|s| s.split('/').next().unwrap().parse::<u32>().unwrap() - 1)
                    .collect();
                match v.as_slice() {
                    [a, b, c] => indices.extend([*a, *b, *c]),
                    [a, b, c, d] => indices.extend([*a, *b, *c, *a, *c, *d]),
                    _ => panic!("unexpected OBJ face"),
                }
            }
            _ => {}
        }
    }
    (positions, indices)
}

fn imported_recipe() -> Recipe {
    let mut recipe = fast_recipe(false);
    recipe.body_mesh_required = true;
    recipe.body_mesh_path = None;
    recipe.body_input = Some(ExternalBodyInput {
        orientation: BodyInputOrientation::ZUpNegativeY,
        units: BodyInputUnits::Cm,
    });
    recipe.export.fit_basis = ExportFitBasis::TargetNeutral;
    recipe
}

fn mesh_bytes(assets: &StaticAssets) -> Vec<u8> {
    let mut bytes = Vec::new();
    for lod in &assets.lods {
        let mesh = lod.mesh();
        bytes.extend_from_slice(bytemuck::cast_slice::<u32, u8>(&mesh.indices));
        bytes.extend_from_slice(bytemuck::cast_slice::<GarmentVertex, u8>(&mesh.vertices));
    }
    bytes
}

struct Source {
    label: &'static str,
    recipe: Recipe,
    external: Option<(Vec<[f32; 3]>, Vec<u32>)>,
}

impl Source {
    fn run(&self, budget: Option<RenderTriangleBudget>) -> (StaticAssets, u128) {
        let mut recipe = self.recipe.clone();
        recipe.export.render_triangle_budget = budget;
        recipe.export.require_style_topology = true;
        let body = match &self.external {
            Some((positions, indices)) => StaticBody::Mesh { positions, indices },
            None => StaticBody::Bundled,
        };
        let start = Instant::now();
        let assets = generate_static_assets(&recipe, body)
            .unwrap_or_else(|e| panic!("{} {budget:?}: {e}", self.label));
        (assets, start.elapsed().as_millis())
    }
}

fn sources() -> Vec<Source> {
    let bundled = |label, mannequin| {
        let mut recipe = fast_recipe(false);
        recipe.pose.mannequin = mannequin;
        Source { label, recipe, external: None }
    };
    vec![
        bundled("cc0_standard", BuiltinMannequin::Cc0FemaleStandard),
        bundled("cc0_generic", BuiltinMannequin::Cc0FemaleGeneric),
        Source {
            label: "imported_synthetic",
            recipe: imported_recipe(),
            external: Some(synthetic_imported_body()),
        },
    ]
}

#[test]
fn render_budget_benchmark_bundled_and_imported() {
    eprintln!("source                budget      target  actual  lvls shortfall                 vtx     ms");
    for source in sources() {
        let (original, _) = source.run(None);
        let orig = original.lods[0].mesh().indices.len() / 3;
        assert!(original.render_triangle_budget.is_none(), "{}", source.label);
        // 4x of a ~7k mesh stays under the cap; Custom picks between-step and
        // beyond-level-limit targets relative to the measured original.
        let between = (orig * 6) as u32;
        let beyond = (orig * 17).min(MAX_RENDER_TRIANGLES) as u32;
        assert!(orig * 16 < beyond as usize, "{}: original too large", source.label);
        let custom = |triangles: u32| RenderTriangleBudget::Custom {
            triangles: triangles.try_into().unwrap(),
        };
        let cases = [
            (RenderTriangleBudget::Original {}, orig, 0, None),
            (RenderTriangleBudget::Fourfold {}, orig * 4, 1, None),
            (RenderTriangleBudget::Sixteenfold {}, orig * 16, 2, None),
            (
                custom(between),
                orig * 4,
                1,
                Some(RenderBudgetShortfall::BetweenUniformSteps),
            ),
            (
                custom(beyond),
                orig * 16,
                2,
                Some(RenderBudgetShortfall::ExperimentalLevelLimit),
            ),
        ];
        for (budget, expected, levels, shortfall) in cases {
            let (assets, ms) = source.run(Some(budget));
            let report = assets.render_triangle_budget.expect("budget receipt");
            assert_eq!(report.original_triangles, orig);
            assert_eq!(report.actual_triangles, expected);
            assert_eq!(report.subdivision_levels, levels);
            assert_eq!(report.shortfall, shortfall);
            assert_eq!(report.shortfall.is_none(), report.actual_triangles == report.target_triangles);
            assert!(report.actual_triangles <= report.target_triangles);
            let lod0 = &assets.lods[0];
            let mesh = lod0.mesh();
            assert_eq!(mesh.indices.len() / 3, expected);
            assert!(lod0.topology.matches_style(), "{} {budget:?}: {:?}", source.label, lod0.topology);
            assert!(lod0.has_tangents());
            // Coarse LODs are never refined.
            for (lod, base) in assets.lods[1..].iter().zip(&original.lods[1..]) {
                assert_eq!(lod.mesh().indices.len(), base.mesh().indices.len());
            }
            eprintln!(
                "{:<21} {:<11} {:>6} {:>7} {:>4} {:<22} {:>7} {:>6}",
                source.label,
                format!("{budget:?}").split([' ', '{']).next().unwrap(),
                report.target_triangles,
                report.actual_triangles,
                report.subdivision_levels,
                format!("{:?}", report.shortfall),
                mesh.vertices.len(),
                ms,
            );
        }
    }
}

#[test]
fn legacy_recipe_without_budget_is_bit_identical_and_has_no_receipt() {
    for source in sources() {
        let (a, _) = source.run(None);
        let (b, _) = source.run(None);
        assert!(a.render_triangle_budget.is_none() && b.render_triangle_budget.is_none());
        assert_eq!(mesh_bytes(&a), mesh_bytes(&b), "{}", source.label);
        // `Original` is a receipt-bearing mode but must not change geometry.
        let (o, _) = source.run(Some(RenderTriangleBudget::Original {}));
        assert_eq!(o.render_triangle_budget.unwrap().actual_triangles, a.lods[0].mesh().indices.len() / 3);
        assert_eq!(mesh_bytes(&a), mesh_bytes(&o), "{} Original differs from legacy", source.label);
    }
}

#[test]
fn tangent_audit_closed_and_open_toe_bundled_garments() {
    for open_toe in [false, true] {
        for budget in [None, Some(RenderTriangleBudget::Fourfold {})] {
            let mut recipe = fast_recipe(open_toe);
            recipe.export.render_triangle_budget = budget;
            let assets = generate_static_assets(&recipe, StaticBody::Bundled).unwrap();
            let sources = [&assets.assets.lod0, &assets.assets.lod1, &assets.assets.lod2];
            for mesh in sources.into_iter().chain(assets.lods.iter().map(|l| l.mesh())) {
                let audit = audit_orthogonal_tangents(mesh).unwrap();
                assert!(audit.is_valid_complete(), "open_toe={open_toe} {budget:?}: {audit:?}");
                assert_eq!(audit.degenerate_uv_triangles, 0);
                assert_eq!(audit.missing_corners, 0);
                assert!(audit.corner_order_verified);
            }
        }
    }
}

#[test]
fn degenerate_uv_triangle_is_reported_without_fabricated_bases() {
    let v = |position: [f32; 3], uv: [f32; 2]| GarmentVertex {
        position,
        normal: [0.0, 0.0, 1.0],
        tangent: [1.0, 0.0, 0.0, 1.0],
        uv,
        stretch: 1.0,
        s_param: uv[1],
        joints: [0; 4],
        weights: [1.0, 0.0, 0.0, 0.0],
    };
    let mesh = GeneratedMesh {
        name: "degenerate_uv".into(),
        vertices: vec![
            v([0.0, 0.0, 0.0], [0.0, 0.0]),
            v([1.0, 0.0, 0.0], [1.0, 0.0]),
            v([0.0, 1.0, 0.0], [0.0, 1.0]),
            v([2.0, 0.0, 0.0], [0.25, 0.25]),
            v([3.0, 0.0, 0.0], [0.25, 0.25]),
            v([2.0, 1.0, 0.0], [0.25, 0.25]),
        ],
        quads: Vec::new(),
        indices: vec![0, 1, 2, 3, 4, 5],
        squish_morph_deltas: Vec::new(),
    };
    let audit = audit_orthogonal_tangents(&mesh).unwrap();
    assert!(!audit.has_complete_tangents);
    assert!(!audit.is_valid_complete());
    assert_eq!(audit.degenerate_uv_triangles, 1);
    assert_eq!(audit.missing_corners, 3);
    // Nothing was invented: all frame counters stay at their omitted zero state.
    assert_eq!(audit.vertex_count, mesh.vertices.len());
    assert_eq!(
        (audit.non_unit_tangents, audit.non_orthogonal_frames, audit.invalid_handedness),
        (0, 0, 0)
    );
    // The input mesh is untouched (no fabricated tangent writeback).
    assert!(mesh.vertices.iter().all(|vertex| vertex.tangent == [1.0, 0.0, 0.0, 1.0]));
    assert!(Vec3::from_array(mesh.vertices[0].normal).is_normalized());
}

#[test]
fn paired_squish_endpoints_share_handedness_and_topology() {
    for open_toe in [false, true] {
        let mut basis_recipe = fast_recipe(open_toe);
        basis_recipe.silhouette.thigh_squish = 0.5;
        basis_recipe.export.export_body_squish_morph = true;
        let mut released_recipe = basis_recipe.clone();
        released_recipe.silhouette.thigh_squish = 0.0;
        let basis = generate_static_assets(&basis_recipe, StaticBody::Bundled).unwrap();
        let released = generate_static_assets(&released_recipe, StaticBody::Bundled).unwrap();
        for (a, b) in [
            (&basis.assets.lod0, &released.assets.lod0),
            (&basis.assets.lod1, &released.assets.lod1),
            (&basis.assets.lod2, &released.assets.lod2),
        ] {
            assert_eq!(a.indices, b.indices);
            let audit = audit_paired_endpoint_tangents(a, b).unwrap();
            assert!(audit.is_valid_complete(), "open_toe={open_toe}: {audit:?}");
            assert_eq!(audit.endpoint_handedness_mismatches, 0);
            assert!(audit.corner_order_verified);
        }
    }
}

#[test]
fn adaptive_subdivision_passes_tangent_and_paired_endpoint_audits() {
    for open_toe in [false, true] {
        let mut basis_recipe = fast_recipe(open_toe);
        basis_recipe.silhouette.thigh_squish = 0.5;
        basis_recipe.export.export_body_squish_morph = true;
        let mut released_recipe = basis_recipe.clone();
        released_recipe.silhouette.thigh_squish = 0.0;
        let basis = generate_static_assets(&basis_recipe, StaticBody::Bundled).unwrap();
        let released = generate_static_assets(&released_recipe, StaticBody::Bundled).unwrap();

        let original_tris = basis.assets.lod0.tri_count();
        let target = RenderTriangleCount::try_from((original_tris * 3) as u32).unwrap();
        let config = AdaptiveRefinementConfig {
            target_triangles: target,
            max_level: 2,
            weights: AdaptiveMetricWeights::default(),
            zone_multipliers: AdaptivePriorityMultipliers::default(),
            contact_reconstruct: false,
        };
        let inputs = AdaptiveSignalInputs {
            body_collider: Some(&basis.assets.body_preview),
            contact_gap_m: None,
            representative_posed_meshes: &[],
            external_face_strain: None,
            strain_reference: None,
            silhouette: &basis_recipe.silhouette,
            toe_cap_faces: None,
        };
        let (plan, _error_map, report) = AdaptiveSubdivisionPlan::build(
            &basis.assets.lod0,
            &config,
            &inputs,
            SubdivisionLimits::default(),
        )
        .unwrap();
        assert!(report.actual_triangles <= report.target_triangles);
        assert!(report.green_transition_faces > 0);

        let (refined_basis, refined_released) = plan
            .apply_pair(&basis.assets.lod0, Some(&released.assets.lod0))
            .unwrap();
        let refined_released = refined_released.unwrap();

        let single_audit = audit_orthogonal_tangents(&refined_basis).unwrap();
        assert!(
            single_audit.is_valid_complete(),
            "open_toe={open_toe}: {single_audit:?}"
        );
        assert_eq!(single_audit.degenerate_uv_triangles, 0);
        assert!(single_audit.corner_order_verified);

        let paired_audit = audit_paired_endpoint_tangents(&refined_basis, &refined_released).unwrap();
        assert!(
            paired_audit.is_valid_complete(),
            "open_toe={open_toe}: {paired_audit:?}"
        );
        assert_eq!(paired_audit.endpoint_handedness_mismatches, 0);
        assert!(paired_audit.corner_order_verified);
    }
}
