//! Opt-in Blender experiment. Rebuild the fixed open-toe pair from source each
//! time. Never accept caller-supplied garment geometry or cached bindings.
use reachin_body::{
    host_rig::{HostPose, HostRigV1},
    semantic::{BodySemanticV1, PoseDeclaration, SemanticSide},
};
use reachin_core::{CutType, ExportFitBasis, Recipe, leg_override::LegSide};
use reachin_geometry::{
    GeneratedMesh, LodSimplificationMap,
    mesher::generate_single_leg_with_provenance,
    rig_transfer::{
        TransferPolicy, bindings_from_source_faces, transfer_rig_to_lod0, transfer_to_retained_lod,
    },
};
use serde::Deserialize;
use serde_json::json;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Probe {
    semantic: BodySemanticV1,
    semantic_revision: u32,
    rig: HostRigV1,
    pose: HostPose,
    expected_topology: String,
}

fn positions(mesh: &GeneratedMesh) -> Vec<[f64; 3]> {
    mesh.vertices
        .iter()
        .map(|v| v.position.map(f64::from))
        .collect()
}

// Only the exact surviving root is an authority. A collapsed neighbour may
// point at the same destination but cannot supply weights or shape deltas.
fn roots(
    base: &GeneratedMesh,
    lod: &GeneratedMesh,
    map: &LodSimplificationMap,
) -> Result<Vec<usize>, String> {
    if map.vertex_destinations.len() != base.vertices.len() {
        return Err("wrong source count".into());
    }
    let mut out = vec![None; lod.vertices.len()];
    for (src, dest) in map.vertex_destinations.iter().enumerate() {
        let Some(dest) = dest else { continue };
        let i = dest.vertex as usize;
        let slot = out.get_mut(i).ok_or("destination out of bounds")?;
        if dest.exact
            && (slot.replace(src).is_some() || base.vertices[src].uv != lod.vertices[i].uv)
        {
            return Err("duplicate or inconsistent exact root".into());
        }
    }
    out.into_iter()
        .collect::<Option<Vec<_>>>()
        .ok_or("missing exact root".into())
}

fn recipe() -> Result<Recipe, String> {
    let mut recipe = Recipe::from_json(include_str!("../../../validation/asset-v1/black.rsk.json"))
        .map_err(|e| e.to_string())?;
    recipe.silhouette.cut_type = CutType::OverKnee;
    recipe.silhouette.s_end = 0.62;
    recipe.silhouette.open_toe = true;
    recipe.export.fit_basis = ExportFitBasis::TargetNeutral;
    recipe.silhouette.thigh_squish = 0.0;
    Ok(recipe)
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let recipe = recipe()?;
    let left = generate_single_leg_with_provenance(&recipe, LegSide::Left)?;
    let right = generate_single_leg_with_provenance(&recipe, LegSide::Right)?;
    let body = &left.0.body_preview;
    let points = positions(body);
    if std::env::args().nth(1).as_deref() == Some("--body") {
        println!(
            "{}",
            json!({"positions":points,"indices":body.indices,
            "left":left.1.body_vertex_ids,"right":right.1.body_vertex_ids})
        );
        return Ok(());
    }
    let Probe {
        semantic,
        semantic_revision,
        rig,
        pose,
        expected_topology,
    } = serde_json::from_reader(std::io::stdin().lock())?;
    rig.require_external_host_rig()?;
    rig.validate_pose(&pose)?;
    let doc = semantic.input();
    let input = rig.as_input();
    if doc.source != input.source
        || doc.semantic_revision != semantic_revision
        || doc.pose != PoseDeclaration::NeutralBind
    {
        return Err("neutral source identity mismatch".into());
    }
    for (p, q) in [
        ([0., 0., 0.], [0., 0., 0.]),
        ([1., 0., 0.], [1., 0., 0.]),
        ([0., 1., 0.], [0., 0., -1.]),
        ([0., 0., 1.], [0., 1., 0.]),
    ] {
        if doc.frame.to_canonical_m(p)? != q {
            return Err("unsupported frame".into());
        }
    }
    let mesh = &input.bind_mesh;
    if mesh.indices != body.indices
        || mesh.positions.len() != points.len()
        || mesh
            .positions
            .iter()
            .flatten()
            .zip(points.iter().flatten())
            .any(|(a, b)| (a - b).abs() > 1e-12)
    {
        return Err("expected exact neutral reference body".into());
    }
    let policy = TransferPolicy {
        expected_topology_sha256: Some(expected_topology),
        fail_on_unavailable: true,
        ..Default::default()
    };
    let mut items = Vec::new();
    for (side, (assets, _, faces, maps)) in
        [(SemanticSide::Left, left), (SemanticSide::Right, right)]
    {
        let bindings = bindings_from_source_faces(&assets.lod0, &faces, side)?;
        let base = transfer_rig_to_lod0(&rig, &bindings, &[], &policy)?;
        for (level, lod) in [&assets.lod0, &assets.lod1, &assets.lod2]
            .into_iter()
            .enumerate()
        {
            let (ids, retained) = if level == 0 {
                ((0..lod.vertices.len()).collect(), None)
            } else {
                let map = &maps[level - 1];
                let ids = roots(&assets.lod0, lod, map)?;
                let mapped = transfer_to_retained_lod(
                    level as u8,
                    &assets.lod0,
                    &base,
                    lod,
                    &map.face_retentions,
                    false,
                )?;
                for (&id, row) in ids.iter().zip(&mapped.vertices) {
                    use reachin_geometry::rig_transfer::TransferredProvenance;
                    if let TransferredProvenance::RetainedFromLod0 { lod0_vertex } = row.provenance
                        && lod0_vertex as usize != id
                    {
                        return Err("retained face contradicts vertex root".into());
                    }
                }
                (ids, Some(mapped.bound_count))
            };
            let bind = positions(lod);
            let rows: Vec<_> = ids.iter().map(|&id| &base.vertices[id]).collect();
            let mut posed = Vec::new();
            for (p, v) in bind.iter().zip(&rows) {
                let deltas: Vec<_> = v
                    .shape_deltas
                    .iter()
                    .map(|d| (d.target_id.as_str(), d.position_delta))
                    .collect();
                posed.push(rig.evaluate_point(*p, &v.influences, &deltas, &pose)?);
            }
            items.push(
                json!({"side":side,"lod":level,"positions":bind,"indices":lod.indices,
                "roots":ids,"vertices":rows,"source_rig_sha256":base.source_rig_sha256,
                "posed":posed,"retained_face_vertices":retained}),
            );
        }
    }
    println!("{}", json!(items));
    Ok(())
}

#[test]
fn exact_roots_preserve_production_meshes_and_reject_invalid_maps() {
    use reachin_geometry::generate_single_leg_assets_with_retained_reference;
    let recipe = recipe().unwrap();
    for side in [LegSide::Left, LegSide::Right] {
        let (a, _, _, maps) = generate_single_leg_with_provenance(&recipe, side).unwrap();
        let (b, _, _, legacy) =
            generate_single_leg_assets_with_retained_reference(&recipe, side).unwrap();
        for (x, y) in [(&a.lod0, &b.lod0), (&a.lod1, &b.lod1), (&a.lod2, &b.lod2)] {
            assert_eq!(x.indices, y.indices);
            assert_eq!(
                bytemuck::cast_slice::<_, u8>(&x.vertices),
                bytemuck::cast_slice::<_, u8>(&y.vertices)
            );
        }
        for (lod, mut map, fates) in [
            (&a.lod1, maps[0].clone(), legacy.lod1),
            (&a.lod2, maps[1].clone(), legacy.lod2),
        ] {
            assert_eq!(map.face_retentions, fates);
            let ids = roots(&a.lod0, lod, &map).unwrap();
            let first = map.vertex_destinations[ids[0]];
            map.vertex_destinations[ids[0]] = None;
            assert!(roots(&a.lod0, lod, &map).is_err());
            map.vertex_destinations[ids[0]] = first;
            map.vertex_destinations[ids[1]] = first;
            assert!(roots(&a.lod0, lod, &map).is_err());
            map.vertex_destinations[ids[1]].as_mut().unwrap().vertex = u32::MAX;
            assert!(roots(&a.lod0, lod, &map).is_err());
        }
    }
}
