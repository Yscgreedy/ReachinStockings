//! Procedural accessory generation pipeline supporting all 8 primitives,
//! parent-child socket attachment, multi-band thigh squish, and LOD0/1/2 budgets.

pub mod anchors;
mod chain_frill;
mod garter;
mod ornaments;
mod straps;

use reachin_body::{BodyProfile, SquishBand};
use reachin_core::{AccessoryAnchor, AccessoryItem, AccessoryKind, AccessoryMaterial, GarmentCutTemplate, Recipe};

use crate::mesh_types::GeneratedMesh;
use anchors::{MeshBuilder, SocketRegistry, expand_symmetry, resolve_anchor_frame};

/// Detail level for procedural accessory meshes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AccessoryLod {
    Lod0,
    Lod1,
    Lod2,
}

/// A generated accessory sub-mesh bound to one material slot (`primary` or `hardware`).
#[derive(Debug, Clone)]
pub struct AccessoryPartMesh {
    pub item_id: String,
    pub name: String,
    pub is_hardware: bool,
    pub material: AccessoryMaterial,
    pub mesh: GeneratedMesh,
}

/// Collect all active squish indentation bands from the stocking welt and tight `LegStrap`s.
pub fn collect_squish_bands(recipe: &Recipe) -> Vec<SquishBand> {
    let mut bands = Vec::new();
    let sil = &recipe.silhouette;
    let [_, s_end] = sil.coverage_bounds();
    if sil.has_welt() && sil.thigh_squish > 0.001 {
        bands.push(SquishBand {
            side: None,
            s: s_end,
            width: 0.022,
            strength: sil.thigh_squish,
        });
    }
    for item in &recipe.accessories {
        if !item.enabled {
            continue;
        }
        if let AccessoryKind::LegStrap { squish, width, .. } = item.kind
            && squish > 0.001
        {
            let strap_s = match &item.anchor {
                AccessoryAnchor::Surface { s, .. } => Some(*s),
                AccessoryAnchor::TrackWelt { offset_s, .. } => Some((s_end + *offset_s).clamp(0.05, 0.96)),
                AccessoryAnchor::AttachTo { .. } => None,
            };
            if let Some(s) = strap_s {
                for side in expand_symmetry(item.symmetry) {
                    if side.is_some() {
                        bands.push(SquishBand {
                            side,
                            s,
                            width: (width * 0.95).clamp(0.012, 0.032),
                            strength: squish * 0.72,
                        });
                    }
                }
            }
        }
    }
    bands
}

/// Return indices into `items` ordered topologically (parents before children; cycle-safe).
fn topological_order(items: &[AccessoryItem]) -> Vec<usize> {
    let mut done = vec![false; items.len()];
    let mut visiting = vec![false; items.len()];
    let mut order = Vec::with_capacity(items.len());

    fn visit(
        idx: usize,
        items: &[AccessoryItem],
        done: &mut [bool],
        visiting: &mut [bool],
        order: &mut Vec<usize>,
    ) {
        if done[idx] || visiting[idx] {
            return;
        }
        visiting[idx] = true;
        if let AccessoryAnchor::AttachTo { parent_id, .. } = &items[idx].anchor
            && let Some(p_idx) = items.iter().position(|it| &it.id == parent_id)
        {
            visit(p_idx, items, done, visiting, order);
        }
        visiting[idx] = false;
        done[idx] = true;
        order.push(idx);
    }

    for i in 0..items.len() {
        visit(i, items, &mut done, &mut visiting, &mut order);
    }
    order
}

/// Generate all enabled accessory meshes for `recipe` conformed to `body` at `lod`.
pub fn generate_accessories_for_body(
    recipe: &Recipe,
    body: &dyn BodyProfile,
    squish_bands: &[SquishBand],
    lod: AccessoryLod,
) -> Vec<AccessoryPartMesh> {
    let items = &recipe.accessories;
    if items.is_empty() {
        return Vec::new();
    }
    let [_, stocking_s_end] = recipe.silhouette.coverage_bounds();
    let order = topological_order(items);
    let mut sockets = SocketRegistry::default();
    let mut out = Vec::new();

    for idx in order {
        let item = &items[idx];
        if !item.enabled {
            continue;
        }

        let mut primary = MeshBuilder::new(format!("Acc_{}", item.id));
        let mut hardware = MeshBuilder::new(format!("Acc_{}_HW", item.id));
        let primary_side = expand_symmetry(item.symmetry).into_iter().next().flatten();
        let base_frame = resolve_anchor_frame(
            &item.anchor,
            primary_side,
            stocking_s_end,
            body,
            squish_bands,
            &sockets,
        );

        match &item.kind {
            AccessoryKind::LegStrap {
                width,
                thickness,
                layers,
                layer_gap,
                profile,
                ..
            } => straps::build_leg_strap(
                item,
                &base_frame,
                *width,
                *thickness,
                *layers,
                *layer_gap,
                *profile,
                body,
                squish_bands,
                lod,
                &mut primary,
                &mut sockets,
            ),
            AccessoryKind::GarterBelt {
                waist_s,
                belt_width,
                strap_count,
                strap_width,
                track_welt,
                target_s,
                include_hardware,
            } => garter::build_garter_belt(
                item,
                *waist_s,
                *belt_width,
                *strap_count,
                *strap_width,
                *track_welt,
                *target_s,
                *include_hardware,
                stocking_s_end,
                body,
                squish_bands,
                lod,
                &mut primary,
                &mut hardware,
                &mut sockets,
            ),
            AccessoryKind::CrossLacing {
                s_start,
                s_end,
                span_deg,
                crossings,
                ribbon_width,
                thickness,
                include_eyelets,
            } => straps::build_cross_lacing(
                item,
                &base_frame,
                *s_start,
                *s_end,
                *span_deg,
                *crossings,
                *ribbon_width,
                *thickness,
                *include_eyelets,
                body,
                squish_bands,
                lod,
                &mut primary,
                &mut hardware,
                &mut sockets,
            ),
            AccessoryKind::BowRibbon {
                loop_width,
                loop_puff,
                double_layer,
                tail_length,
                tail_spread_deg,
                knot_size,
                tilt_deg,
            } => {
                for side in expand_symmetry(item.symmetry) {
                    let frame = resolve_anchor_frame(
                        &item.anchor,
                        side,
                        stocking_s_end,
                        body,
                        squish_bands,
                        &sockets,
                    );
                    ornaments::build_bow_ribbon(
                        item,
                        &frame,
                        *loop_width,
                        *loop_puff,
                        *double_layer,
                        *tail_length,
                        *tail_spread_deg,
                        *knot_size,
                        *tilt_deg,
                        lod,
                        &mut primary,
                        &mut sockets,
                    );
                }
            }
            AccessoryKind::Hardware {
                shape,
                radius,
                tube_radius,
                tilt_deg,
            } => {
                for side in expand_symmetry(item.symmetry) {
                    let frame = resolve_anchor_frame(
                        &item.anchor,
                        side,
                        stocking_s_end,
                        body,
                        squish_bands,
                        &sockets,
                    );
                    ornaments::build_hardware(
                        item,
                        &frame,
                        *shape,
                        *radius,
                        *tube_radius,
                        *tilt_deg,
                        lod,
                        &mut primary,
                        &mut sockets,
                    );
                }
            }
            AccessoryKind::ChainDrape {
                end_s_offset,
                end_theta_offset_deg,
                full_wrap,
                link_count,
                sag,
                thickness,
            } => chain_frill::build_chain_drape(
                item,
                &base_frame,
                *end_s_offset,
                *end_theta_offset_deg,
                *full_wrap,
                *link_count,
                *sag,
                *thickness,
                body,
                squish_bands,
                lod,
                &mut primary,
            ),
            AccessoryKind::LaceFrill {
                width,
                pleats,
                flare_deg,
                layers,
                scallop,
            } => chain_frill::build_lace_frill(
                item,
                &base_frame,
                *width,
                *pleats,
                *flare_deg,
                *layers,
                *scallop,
                body,
                squish_bands,
                lod,
                &mut primary,
                &mut sockets,
            ),
            AccessoryKind::Charm {
                shape,
                size,
                drop_length,
            } => {
                for side in expand_symmetry(item.symmetry) {
                    let frame = resolve_anchor_frame(
                        &item.anchor,
                        side,
                        stocking_s_end,
                        body,
                        squish_bands,
                        &sockets,
                    );
                    ornaments::build_charm(frame_ref(&frame), *shape, *size, *drop_length, lod, &mut primary);
                }
            }
        }

        if !primary.is_empty() {
            out.push(AccessoryPartMesh {
                item_id: item.id.clone(),
                name: item.name.clone(),
                is_hardware: false,
                material: item.material.clone(),
                mesh: primary.build(),
            });
        }
        if !hardware.is_empty() {
            out.push(AccessoryPartMesh {
                item_id: item.id.clone(),
                name: format!("{} 五金", item.name),
                is_hardware: true,
                material: item.effective_hardware_material(),
                mesh: hardware.build(),
            });
        }
    }

    out
}

#[inline]
fn frame_ref(frame: &anchors::SocketFrame) -> &anchors::SocketFrame {
    frame
}

#[cfg(test)]
mod tests {
    use super::*;
    use reachin_body::BodySource;
    use reachin_core::{ACCESSORY_KITS, BuiltinMannequin, find_accessory_kit};

    fn validate_parts(parts: &[AccessoryPartMesh]) {
        assert!(!parts.is_empty());
        for part in parts {
            let vc = part.mesh.vertex_count() as u32;
            assert!(vc > 0 && !part.mesh.indices.is_empty());
            for &idx in &part.mesh.indices {
                assert!(idx < vc);
            }
            for v in &part.mesh.vertices {
                assert!(v.position.iter().all(|c| c.is_finite()));
                assert!(v.normal.iter().all(|c| c.is_finite()));
                assert!(v.uv.iter().all(|c| c.is_finite()));
                let wsum: f32 = v.weights.iter().sum();
                assert!((wsum - 1.0).abs() < 1e-3, "weights must sum to 1 (got {wsum})");
            }
        }
    }

    #[test]
    fn all_builtin_kits_generate_valid_lods_on_all_cc0_bodies() {
        for mannequin in BuiltinMannequin::ALL {
            let body = BodySource::Bundled(mannequin)
                .load()
                .expect("bundled CC0 mannequin");

            for info in ACCESSORY_KITS {
                let kit = find_accessory_kit(info.id).expect("kit");
                let recipe = Recipe {
                    accessories: kit.accessories,
                    ..Default::default()
                };
                let bands = collect_squish_bands(&recipe);

                let l0 =
                    generate_accessories_for_body(&recipe, body.as_ref(), &bands, AccessoryLod::Lod0);
                let l1 =
                    generate_accessories_for_body(&recipe, body.as_ref(), &bands, AccessoryLod::Lod1);
                let l2 =
                    generate_accessories_for_body(&recipe, body.as_ref(), &bands, AccessoryLod::Lod2);
                validate_parts(&l0);
                validate_parts(&l1);
                validate_parts(&l2);

                let t0: usize = l0.iter().map(|p| p.mesh.tri_count()).sum();
                let t1: usize = l1.iter().map(|p| p.mesh.tri_count()).sum();
                let t2: usize = l2.iter().map(|p| p.mesh.tri_count()).sum();
                assert!(
                    t0 >= t1 && t1 >= t2,
                    "LOD budget order failed for {mannequin:?}/{}: {t0} {t1} {t2}",
                    info.id
                );
            }
        }
    }

    #[test]
    fn track_welt_moves_accessory_when_stocking_height_changes() {
        let body = BodySource::BUNDLED_DEFAULT.load().unwrap();
        let mut r = Recipe::default();
        r.silhouette.s_end = 0.55;
        r.accessories.push(AccessoryItem::new(
            "bow",
            "Bow",
            AccessoryKind::default_bow_ribbon(),
        ));
        let p_low = generate_accessories_for_body(&r, body.as_ref(), &[], AccessoryLod::Lod0);
        let y_low = p_low[0].mesh.vertices[0].position[1];

        r.silhouette.s_end = 0.75;
        let p_high = generate_accessories_for_body(&r, body.as_ref(), &[], AccessoryLod::Lod0);
        let y_high = p_high[0].mesh.vertices[0].position[1];
        assert!(y_high > y_low + 0.12, "expected bow to track welt: {y_low} vs {y_high}");
    }
}
