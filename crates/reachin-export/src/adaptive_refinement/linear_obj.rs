//! Bounded static OBJ witnesses for the existing linear comparison.

use std::collections::BTreeMap;

use reachin_core::{BuiltinMannequin, CutType, ExportFitBasis, GarmentClass, PosePreset, Recipe};
use reachin_geometry::{
    GeneratedMesh,
    adaptive_subdivision::{AdaptiveSubdivisionPlan, FixedBudgetComparisonReport},
    render_subdivision::{LinearSubdivisionPlan, ReferenceTriangle, SubdivisionLimits},
};
use serde::Serialize;
use sha2::{Digest, Sha256};

use super::AdaptiveBenchmarkRequest;
use crate::obj::build_refined_obj;

const SOURCE_OBJ: &str = "coarse_source.obj";
const UNIFORM_OBJ: &str = "uniform_linear.obj";
const ADAPTIVE_OBJ: &str = "adaptive_linear.obj";
const RECEIPT: &str = "linear_obj_receipt.json";

pub(super) fn validate_request(
    recipe: &Recipe,
    request: &AdaptiveBenchmarkRequest,
) -> Result<(), String> {
    if !request.geometry_only || request.contact_reconstruct || !(1..=2).contains(&request.max_level) {
        return Err("--write-linear-objs requires --geometry-only, max-level 1 or 2, and no --contact-reconstruct".into());
    }
    if recipe.garment_class != GarmentClass::Stocking
        || recipe.pose.mannequin != BuiltinMannequin::Cc0FemaleStandard
        || recipe.body_mesh_path.is_some()
        || recipe.body_mesh_required
        || recipe.body_input.is_some()
        || recipe.pose.preset != PosePreset::Relaxed
        || recipe.pose.knee_bend != 0.0
        || recipe.pose.hip_shift != 0.0
        || recipe.pose.heel_arch != 0.0
        || recipe.pose.animate_walk
        || recipe.silhouette.cut_type != CutType::ThighHigh
        || recipe.silhouette.open_toe
        || !recipe.accessories.is_empty()
        || recipe.export.fit_basis != ExportFitBasis::PreviewShape
        || recipe.export.display_scene
        || recipe.export.render_triangle_budget.is_some()
    {
        return Err("--write-linear-objs supports only the bundled Standard relaxed closed thigh-high stocking on the existing preview-shape basis without accessories, display scenes or an export budget override".into());
    }
    recipe.validate_industrial()
}

#[derive(Serialize)]
struct FaceWitness {
    source_face: u32,
    barycentric_num: [[u8; 3]; 3],
}

#[derive(Serialize)]
struct ObjReceipt {
    file: &'static str,
    sha256: String,
    triangles: usize,
    vertices: usize,
}

#[derive(Serialize)]
struct RefinedReceipt {
    #[serde(flatten)]
    obj: ObjReceipt,
    denominator: u8,
    faces: Vec<FaceWitness>,
}

#[derive(Serialize)]
struct Receipt {
    schema_version: u8,
    kind: &'static str,
    axes: &'static str,
    units: &'static str,
    recipe_sha256: String,
    comparison_report_sha256: String,
    error_map_sha256: String,
    target_triangles: usize,
    equal_actual_triangle_counts: bool,
    source: ObjReceipt,
    uniform: RefinedReceipt,
    adaptive: RefinedReceipt,
}

fn sha256(bytes: &str) -> String {
    Sha256::digest(bytes.as_bytes())
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

fn triangle_obj(file: &'static str, mut mesh: GeneratedMesh) -> Result<(ObjReceipt, String), String> {
    let triangles = mesh.tri_count();
    let vertices = mesh.vertex_count();
    // The witness addresses OBJ triangle order, not a host's quad diagonal.
    mesh.quads.clear();
    let obj = build_refined_obj(&mesh);
    if obj.quads != 0 || obj.triangles != triangles {
        return Err(format!("{file}: emitted face count is not the witnessed triangle count"));
    }
    Ok((
        ObjReceipt {
            file,
            sha256: sha256(&obj.text),
            triangles,
            vertices,
        },
        obj.text,
    ))
}

fn weighted<const N: usize>(values: [[f32; N]; 3], numerators: [u8; 3], denominator: u8) -> [f32; N] {
    std::array::from_fn(|axis| {
        (values
            .iter()
            .zip(numerators)
            .map(|(v, n)| f64::from(v[axis]) * f64::from(n))
            .sum::<f64>()
            / f64::from(denominator)) as f32
    })
}

type Bary = [u8; 3];

#[derive(Default)]
struct ParentCover {
    doubled_area: i32,
    boundary: [[u8; 4]; 3],
    inner: BTreeMap<(Bary, Bary), (u8, u8)>,
}

impl ParentCover {
    fn add(&mut self, [a, b, c]: [Bary; 3]) -> Result<(), String> {
        let ab = std::array::from_fn::<_, 2, _>(|i| i32::from(b[i + 1]) - i32::from(a[i + 1]));
        let ac = std::array::from_fn::<_, 2, _>(|i| i32::from(c[i + 1]) - i32::from(a[i + 1]));
        let area = ab[0] * ac[1] - ab[1] * ac[0];
        if area <= 0 {
            return Err("non-positive dyadic face orientation".into());
        }
        self.doubled_area += area;
        for (from, to) in [(a, b), (b, c), (c, a)] {
            if let Some(zero) = (0..3).find(|&i| from[i] == 0 && to[i] == 0) {
                // Parent winding follows (zero+1) -> (zero+2) along this edge.
                let axis = (zero + 2) % 3;
                for cell in self.boundary[zero]
                    .get_mut(usize::from(from[axis])..usize::from(to[axis]))
                    .filter(|cells| !cells.is_empty())
                    .ok_or("reversed or empty dyadic boundary interval")?
                {
                    if *cell != 0 {
                        return Err("overlapping dyadic boundary intervals".into());
                    }
                    *cell = 1;
                }
            } else {
                let forward = from < to;
                let pair = if forward { (from, to) } else { (to, from) };
                let entry = self.inner.entry(pair).or_default();
                let count = if forward { &mut entry.0 } else { &mut entry.1 };
                if *count != 0 {
                    return Err("duplicate directed dyadic interior edge".into());
                }
                *count = 1;
            }
        }
        Ok(())
    }

    fn check(&self, denominator: u8) -> Result<(), String> {
        if self.doubled_area != i32::from(denominator).pow(2)
            || self.boundary.iter().any(|edge| edge[..denominator as usize].iter().any(|&count| count != 1))
            || self.inner.values().any(|&count| count != (1, 1))
        {
            return Err("dyadic parent coverage, boundary or interior pairing is incomplete".into());
        }
        Ok(())
    }
}

fn verify_cover(
    source: &GeneratedMesh,
    mesh: &GeneratedMesh,
    refs: &[ReferenceTriangle],
    denominator: u8,
) -> Result<(), String> {
    if !matches!(denominator, 1 | 2 | 4)
        || refs.len() != mesh.tri_count()
        || !mesh.indices.len().is_multiple_of(3)
    {
        return Err("bad dimensions for the bounded linear OBJ witness".into());
    }
    let faces = mesh.indices.as_chunks::<3>().0;
    let mut cursor = 0;
    for (fi, parent) in source.indices.as_chunks::<3>().0.iter().enumerate() {
        let parent = parent.map(|i| source.vertices[i as usize]);
        let mut cover = ParentCover::default();
        while let Some(reference) = refs.get(cursor).filter(|r| r.source_triangle as usize == fi) {
            for (&index, numerator) in faces[cursor].iter().zip(reference.corners) {
                if numerator.iter().map(|&v| u16::from(v)).sum::<u16>() != u16::from(denominator) {
                    return Err(format!("triangle {cursor}: invalid barycentric numerator"));
                }
                let vertex = mesh.vertices.get(index as usize).ok_or("unmapped refined vertex")?;
                if vertex.position != weighted(parent.map(|v| v.position), numerator, denominator)
                    || vertex.uv != weighted(parent.map(|v| v.uv), numerator, denominator)
                {
                    return Err(format!("triangle {cursor}: position or UV differs from its linear parent"));
                }
            }
            cover.add(reference.corners).map_err(|e| format!("source face {fi}: {e}"))?;
            cursor += 1;
        }
        cover.check(denominator).map_err(|e| format!("source face {fi}: {e}"))?;
    }
    if cursor != refs.len() {
        return Err("linear OBJ witness contains unclassified faces".into());
    }
    Ok(())
}

fn check_metrics(
    name: &str,
    mesh: &GeneratedMesh,
    report: &FixedBudgetComparisonReport,
) -> Result<(), String> {
    let metrics = report
        .variants
        .iter()
        .find(|variant| variant.name == name)
        .ok_or_else(|| format!("missing {name} benchmark variant"))?;
    if metrics.triangles != mesh.tri_count()
        || metrics.vertices != mesh.vertex_count()
        || metrics.triangles > report.target_triangles
        || !metrics.style_topology_matches
        || !metrics.skin_valid
        || !metrics.seam_valid
        || metrics.t_junction_count != 0
        || metrics.nonmanifold_edges != 0
        || metrics.flipped_or_collapsed_faces != 0
        || metrics.max_physical_level_delta > 1
    {
        return Err(format!("{name} failed the budget, topology, seam or attribute audit; no OBJ written"));
    }
    Ok(())
}

fn refined_obj(
    file: &'static str,
    source: &GeneratedMesh,
    mesh: GeneratedMesh,
    refs: &[ReferenceTriangle],
    denominator: u8,
) -> Result<(RefinedReceipt, String), String> {
    verify_cover(source, &mesh, refs, denominator).map_err(|e| format!("{file}: {e}"))?;
    let (obj, text) = triangle_obj(file, mesh)?;
    Ok((
        RefinedReceipt {
            obj,
            denominator,
            faces: refs
                .iter()
                .map(|r| FaceWitness { source_face: r.source_triangle, barycentric_num: r.corners })
                .collect(),
        },
        text,
    ))
}

pub(super) struct WitnessInputs<'a> {
    pub source: &'a GeneratedMesh,
    pub plan: &'a AdaptiveSubdivisionPlan,
    pub report: &'a FixedBudgetComparisonReport,
    pub recipe: &'a Recipe,
    pub comparison_json: &'a str,
    pub error_map_json: &'a str,
    pub limits: SubdivisionLimits,
}

pub(super) fn build(inputs: WitnessInputs<'_>) -> Result<Vec<(&'static str, String)>, String> {
    let WitnessInputs { source, plan, report, recipe, comparison_json, error_map_json, limits } = inputs;
    let (adaptive, _) = plan.apply_pair(source, None).map_err(|e| e.to_string())?;
    let uniform_plan = LinearSubdivisionPlan::new(
        &source.indices, source.vertex_count(), report.uniform_level, limits,
    ).map_err(|e| e.to_string())?;
    let (uniform, _) = uniform_plan.apply_pair(source, None).map_err(|e| e.to_string())?;
    check_metrics("coarse_1x", source, report)?;
    check_metrics("adaptive_linear", &adaptive, report)?;
    check_metrics("uniform_linear", &uniform, report)?;
    let (adaptive, adaptive_text) =
        refined_obj(ADAPTIVE_OBJ, source, adaptive, plan.reference_triangles(), plan.denominator())?;
    let (uniform, uniform_text) = refined_obj(
        UNIFORM_OBJ, source, uniform, uniform_plan.reference_triangles(), uniform_plan.denominator(),
    )?;
    let (source, source_text) = triangle_obj(SOURCE_OBJ, source.clone())?;
    let recipe_json = recipe.to_json_pretty().map_err(|e| format!("cannot serialize witness recipe: {e}"))?;
    let receipt = Receipt {
        schema_version: 1,
        kind: "static_linear_lod0_geometry_comparison",
        axes: "right_handed_y_up",
        units: "m",
        recipe_sha256: sha256(&recipe_json),
        comparison_report_sha256: sha256(comparison_json),
        error_map_sha256: sha256(error_map_json),
        target_triangles: report.target_triangles,
        equal_actual_triangle_counts: uniform.obj.triangles == adaptive.obj.triangles,
        source,
        uniform,
        adaptive,
    };
    let receipt = serde_json::to_string(&receipt).map_err(|e| format!("cannot serialize linear OBJ receipt: {e}"))?;
    Ok(vec![
        (SOURCE_OBJ, source_text),
        (UNIFORM_OBJ, uniform_text),
        (ADAPTIVE_OBJ, adaptive_text),
        (RECEIPT, receipt),
    ])
}

#[cfg(test)]
mod tests {
    use super::ParentCover;

    #[test]
    fn parent_coverage_refuses_holes_overlaps_and_reversed_faces() {
        let [a, b, c] = [[2, 0, 0], [0, 2, 0], [0, 0, 2]];
        let [ab, bc, ca] = [[1, 1, 0], [0, 1, 1], [1, 0, 1]];
        let faces = [[a, ab, ca], [ab, b, bc], [ca, bc, c], [ab, bc, ca]];
        let mut cover = ParentCover::default();
        for face in faces[..3].iter().copied() {
            cover.add(face).unwrap();
        }
        assert!(cover.check(2).is_err());
        cover.add(faces[3]).unwrap();
        cover.check(2).unwrap();
        assert!(cover.add(faces[3]).is_err());

        let mut cover = ParentCover::default();
        assert!(cover.add([a, c, b]).is_err());
    }
}
