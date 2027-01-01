//! Experimental per-LOD stitch stream. Expand only at the draw boundary so that
//! skinning, solver indices and area smoothing keep their original ownership.
use super::{GpuVertex, StockingRenderer};
use glam::{DMat3, DVec3};
use reachin_core::{Recipe, WeaveType, stitch_chart::IndexFraction};
pub use reachin_geometry::material_field::garment::Level;
use reachin_geometry::material_field::garment::{Coverage, Garment, Piece};
use reachin_geometry::{GeneratedMesh, StockingAssetSet};
use std::collections::HashMap;

pub(super) const DISABLED: [f32; 4] = [0., 0., 0., -4.];

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct KnitCoverage {
    pub leg_faces: usize,
    pub panel_faces: usize,
    pub fallback_faces: usize,
    /// Number of distinct (source vertex, lifted chart attributes) pairs.
    pub draw_vertices: usize,
}

impl StockingRenderer {
    /// Opt into chart-driven plain and micro-rib detail on the next draw.
    pub fn set_material_knit(&mut self, enabled: bool) {
        if self.knit_enabled != enabled {
            self.knit_enabled = enabled;
            self.fade = None;
            self.composite = None;
        }
    }

    /// Toggle the preview-only toe, normal and pixel footprint controls.
    /// The E2 comparison keeps material addressing enabled with this off.
    pub fn set_knit_stabilization(&mut self, enabled: bool) {
        if self.stabilize_knit != enabled {
            self.stabilize_knit = enabled;
            self.fade = None;
            self.composite = None;
        }
    }

    /// Last built shell. Rejected faces retain the original UV shading.
    pub fn knit_coverage(&self) -> Option<KnitCoverage> {
        self.streams
            .as_ref()
            .map(|s| s[self.draw_level as usize].coverage)
    }

    /// Pin the shell for matched-camera comparisons. The body and accessories
    /// stay fixed. Static contact still requires the original LOD0 order.
    pub fn set_shell_level(&mut self, level: Level) {
        self.requested_level = Some(level);
        self.fade = None;
        self.composite = None;
    }

    /// Use orbit distance in metres with hysteresis. Pinning a level exits auto mode.
    pub fn set_auto_shell_level(&mut self) {
        self.requested_level = None;
    }

    pub fn drawn_shell_level(&self) -> Option<Level> {
        self.stocking_mesh.as_ref().map(|_| self.draw_level)
    }

    /// Keep requesting frames until the automatic HDR blend has settled.
    pub fn shell_transition_active(&self) -> bool {
        self.fade.is_some()
    }

    pub(super) fn select_shell(
        &mut self,
        device: &wgpu::Device,
        distance: f32,
        dynamic: bool,
        force: bool,
        fade_time: Option<f32>,
    ) {
        if force || self.requested_level.is_some() || fade_time.is_none() {
            self.fade = None;
            self.composite = None;
        }
        let Some(assets) = &self.dynamic_assets else {
            self.fade = None;
            self.composite = None;
            return;
        };
        let requested = self
            .requested_level
            .unwrap_or_else(|| auto_level(self.draw_level, distance));
        let blocked = if dynamic {
            self.shell_bindings
                .as_ref()
                .is_none_or(|b| b.roots(requested).is_err())
        } else {
            assets.contact.is_some()
        };
        let level = if blocked || shell(assets, requested).indices.is_empty() {
            Level::Base
        } else {
            requested
        };
        if blocked || shell(assets, requested).indices.is_empty() {
            self.fade = None;
            self.composite = None;
        }
        let clock = fade_time
            .filter(|now| now.is_finite() && !force && !blocked && self.requested_level.is_none());
        // Reverse in place at the same weights. A third mesh waits for the
        // pair to settle, so fast scrolling never needs three scene draws.
        if let (Some(now), Some(fade)) = (clock, self.fade.as_mut())
            && fade.advance(now)
        {
            if level == fade.level
                && let Some(mesh) = self.stocking_mesh.as_mut()
            {
                fade.reverse(now, mesh, &mut self.draw_level);
            }
            return;
        }
        self.fade = None;
        if !force && level == self.draw_level {
            return;
        }
        if let Some(start) = clock
            && let Some(mesh) = self.stocking_mesh.take()
        {
            self.fade = Some(super::lod_fade::Fade {
                mesh,
                level: self.draw_level,
                start,
                old_weight: 1.,
            });
        }
        self.draw_level = level;
        let mesh = shell(assets, level);
        let stream = self.streams.as_ref().map(|s| &s[level as usize]);
        self.stocking_mesh = Some(Self::upload_shell(
            stream,
            device,
            &mesh.vertices,
            &mesh.indices,
            true,
            if dynamic {
                None
            } else {
                assets.contact.as_ref()
            },
        ));
    }

    pub(super) fn use_knit(&self, recipe: &Recipe) -> bool {
        self.knit_enabled
            && matches!(
                recipe.textile.weave_type,
                WeaveType::PlainSheerNylon | WeaveType::MicroRib
            )
    }
}

// Wider exit thresholds avoid repeated uploads on small orbit oscillations.
// Use the last actual draw so contact / dynamics cannot leave stale LOD history.
fn auto_level(last: Level, distance: f32) -> Level {
    let near = if last == Level::Base { 1.1 } else { 0.9 };
    let far = if last == Level::Coarse { 1.8 } else { 2.2 };
    if !distance.is_finite() || distance < near {
        Level::Base
    } else if distance >= far {
        Level::Coarse
    } else {
        Level::Medium
    }
}

pub(super) fn shell(assets: &StockingAssetSet, level: Level) -> &GeneratedMesh {
    match level {
        Level::Base => &assets.lod0,
        Level::Medium => &assets.lod1,
        Level::Coarse => &assets.lod2,
    }
}

fn cell(i: IndexFraction) -> f64 {
    f64::from(i.index) + i.fraction
}

// Recover the affine material turn and longitudinal parameter on the
// original face. The fragment evaluates the piecewise course function.
fn leg(g: &Garment, parts: &[Piece]) -> Option<[[f32; 4]; 3]> {
    let piece = parts.iter().max_by(|x, y| {
        let area = |p: &Piece| {
            DMat3::from_cols_array_2d(&p.barycentric.map(|v| v.to_array()))
                .determinant()
                .abs()
        };
        area(x).total_cmp(&area(y))
    })?;
    let [x, y, z] = piece.barycentric;
    let matrix = DMat3::from_cols(x, y, z).transpose();
    let inverse = matrix.inverse();
    let band = &g.charts()[piece.chart];
    let rest = band.chart.rest();
    let needle = inverse
        * DVec3::from_array(piece.reference.corners.each_ref().map(|v| {
            cell(v.address.needle) + f64::from(v.u_winding) * f64::from(rest.needles.get())
        }));
    // The foot solve changes the longitudinal coordinate as well as the
    // turn. Recover both from the largest virtual triangle, never s_param.
    let courses = f64::from(band.chart.rest().courses.get());
    let longitudinal = inverse
        * DVec3::from_array(
            piece
                .reference
                .corners
                .each_ref()
                .map(|v| band.low + cell(v.address.course) / courses * (band.high - band.low)),
        );
    // Center the parameter before f32 interpolation to preserve sub-course precision.
    let out = std::array::from_fn(|i| [needle[i] as f32, (longitudinal[i] - 0.5) as f32, 0., 1.]);
    out.iter().flatten().all(|x| x.is_finite()).then_some(out)
}

pub(super) struct KnitStream {
    corners: Vec<(u32, [f32; 4])>,
    pub(super) indices: Vec<u32>,
    coverage: KnitCoverage,
    pub(super) bands: [[f32; 4]; 6],
}

impl KnitStream {
    pub(super) fn new(g: &Garment, level: Level) -> Self {
        let mut coverage = KnitCoverage::default();
        let mesh = g.mesh(level);
        let mut corners = Vec::with_capacity(mesh.vertices.len());
        let mut indices = Vec::with_capacity(mesh.indices.len());
        let mut seen = HashMap::with_capacity(mesh.vertices.len());
        for (face, &ids) in g.faces(level).iter().zip(mesh.indices.as_chunks::<3>().0) {
            let attr = match &face.coverage {
                Coverage::Leg(parts) => leg(g, parts).inspect(|_| coverage.leg_faces += 1),
                Coverage::Panel(c) if !c[0].chart.identity().chart_id.starts_with("local-") => {
                    coverage.panel_faces += 1;
                    Some(c.each_ref().map(|v| {
                        [
                            cell(v.needle) as f32,
                            cell(v.course) as f32,
                            cell(v.course) as f32,
                            0.,
                        ]
                    }))
                }
                _ => None,
            }
            .unwrap_or_else(|| {
                coverage.fallback_faces += 1;
                [DISABLED; 3]
            });
            // No epsilon welding across winding changes, cuts or fallbacks.
            for (id, a) in ids.into_iter().zip(attr) {
                let index = seen.entry((id, a.map(f32::to_bits))).or_insert_with(|| {
                    corners.push((id, a));
                    (corners.len() - 1) as u32
                });
                indices.push(*index);
            }
        }
        // Both legs use the same industrial counts. Zero rows are inactive.
        let mut bands = [[0.; 4]; 6];
        let mut offset = 0.;
        let mut rows = g
            .charts()
            .iter()
            .take_while(|b| b.side == g.charts()[0].side);
        for (row, band) in bands.iter_mut().zip(&mut rows) {
            let count = band.chart.rest().courses.get() as f32;
            *row = [
                (band.low - 0.5) as f32,
                (band.high - 0.5) as f32,
                offset,
                count,
            ];
            offset += count;
        }
        assert!(rows.next().is_none(), "shader supports six nominal bands");
        coverage.draw_vertices = corners.len();
        Self {
            corners,
            bands,
            coverage,
            indices,
        }
    }

    pub(super) fn stabilized(mut self, enabled: bool) -> Self {
        for (_, a) in &mut self.corners {
            if *a != DISABLED {
                a[2] = if enabled { 1. } else { 0. };
            }
        }
        self
    }

    #[cfg(test)]
    fn course(&self, attr: glam::Vec4) -> f32 {
        if attr.w < 0.5 {
            return attr.y;
        }
        let mut result = 0.;
        for [low, high, start, count] in self.bands {
            if high > low && attr.y >= low {
                result = start + count * ((attr.y - low) / (high - low)).clamp(0., 1.);
            }
        }
        result
    }

    pub(super) fn expand(&self, vertices: &[GpuVertex]) -> Vec<GpuVertex> {
        self.corners
            .iter()
            .map(|&(id, knit)| GpuVertex {
                knit,
                ..vertices[id as usize]
            })
            .collect()
    }
}

pub(super) fn write_vertices(
    stream: Option<&KnitStream>,
    queue: &wgpu::Queue,
    buffer: &wgpu::Buffer,
    vertices: &[GpuVertex],
) {
    let expanded = stream.map(|s| s.expand(vertices));
    queue.write_buffer(
        buffer,
        0,
        bytemuck::cast_slice(expanded.as_deref().unwrap_or(vertices)),
    );
}

#[cfg(test)]
mod comparison;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        ViewportState,
        renderer::tests::{render_offscreen, request_test_device, save_rgba_png},
    };
    use reachin_body::BodySource;
    use reachin_geometry::{material_field::garment::generate, stitch_tracking::MaterialPoint};
    use std::sync::{Arc, Mutex};

    #[test]
    fn corner_phase_matches_chart_on_both_sides_of_cuts() {
        let recipe = Recipe::default();
        let body = BodySource::from_recipe(&recipe).unwrap().load().unwrap();
        let g = generate(
            &recipe,
            body.as_ref(),
            reachin_core::product::AssetRef {
                id: "probe".into(),
                revision: 3,
            },
        )
        .unwrap();
        let stream = KnitStream::new(&g, Level::Base);
        let mut cuts = 0;
        let mut worst = 0f64;
        for (i, ids) in stream.indices.as_chunks::<3>().0.iter().enumerate() {
            let tri = ids.map(|id| stream.corners[id as usize]);
            if tri[0].1 == DISABLED {
                continue;
            }
            let mut sample = |w: [f64; 3]| {
                let attr = (0..3).fold(glam::Vec4::ZERO, |sum, k| {
                    sum + glam::Vec4::from(tri[k].1) * w[k] as f32
                });
                let expected = match g.lookup(Level::Base, i, w).unwrap() {
                    MaterialPoint::Leg(m) => {
                        [m.reference.address.needle, m.reference.address.course]
                    }
                    MaterialPoint::Patch(m) => [m.needle, m.course],
                };
                for (value, e) in [attr.x, stream.course(attr)].into_iter().zip(expected) {
                    let diff = f64::from(value) - cell(e);
                    worst = worst.max((diff - diff.round()).abs());
                }
            };
            sample([0.25, 0.5, 0.25]);
            if let Coverage::Leg(parts) = &g.faces(Level::Base)[i].coverage
                && parts.len() > 1
            {
                cuts += 1;
                for part in parts {
                    let [a, b, c] = part.barycentric;
                    sample(((a + b + c) / 3.).to_array());
                }
            }
        }
        eprintln!("coverage {:?}, cuts {cuts}, worst {worst}", stream.coverage);
        assert!(cuts > 0 && stream.coverage.panel_faces > 0 && stream.coverage.leg_faces > 4500);
        assert!(worst < 0.0003);
    }

    #[test]
    fn macro_toggle_restores_original_frame() {
        let Some((device, queue)) = request_test_device() else {
            eprintln!("No GPU adapter, skipping knit preview");
            return;
        };
        let mut state = ViewportState::new(reachin_core::find_preset("sheer_20d_black").unwrap());
        state.camera.set_yarn_closeup(0., 0.78);
        state.camera.distance = 0.105;
        state.camera.target.x = 0.12;
        let shared = Arc::new(Mutex::new(state));
        let mut r = StockingRenderer::new(shared.clone());
        let size = 512;
        let draw = |r: &mut StockingRenderer| render_offscreen(&device, &queue, r, size);
        let before = draw(&mut r);
        assert!(r.knit_coverage().is_none());
        r.set_material_knit(true);
        let after = draw(&mut r);
        eprintln!("macro {:?}", r.knit_coverage());
        assert!(r.knit_coverage().unwrap().leg_faces > 0);
        let changed = before
            .as_chunks::<4>()
            .0
            .iter()
            .zip(after.as_chunks::<4>().0.iter())
            .filter(|(a, b)| a != b)
            .count();
        eprintln!("changed pixels {changed}");
        assert!(changed > 1000);
        assert!(after == draw(&mut r), "static knit frame changed");
        if let Some(dir) = std::env::var_os("REACHIN_KNIT_CAPTURE") {
            for (name, pixels) in [("legacy", &before), ("chart", &after)] {
                save_rgba_png(
                    &std::path::Path::new(&dir).join(format!("{name}.png")),
                    size,
                    size,
                    pixels,
                );
            }
        }
        let original = shared.lock().unwrap().recipe.clone();
        let mut seated = original.clone();
        seated.pose.preset = reachin_core::PosePreset::Seated;
        let pose = |recipe| {
            let mut state = shared.lock().unwrap();
            state.set_recipe(recipe);
            state.snap_pose();
        };
        let corners = r.streams.as_ref().unwrap()[0].corners.clone();
        pose(seated);
        assert!(draw(&mut r) != after);
        assert!(r.streams.as_ref().unwrap()[0].corners == corners);
        pose(original);
        assert!(draw(&mut r) == after, "pose round trip changed knit frame");
        r.set_material_knit(false);
        assert!(before == draw(&mut r), "toggle did not restore UV frame");
        assert!(r.knit_coverage().is_none());
    }

    #[test]
    fn discard_draw_meshes_clears_fade_composite_and_resets_level() {
        let Some((device, queue)) = request_test_device() else {
            eprintln!("No GPU adapter, skipping discard_draw_meshes fade test");
            return;
        };
        let state = Arc::new(Mutex::new(ViewportState::new(
            reachin_core::find_preset("sheer_20d_black").unwrap(),
        )));
        let mut r = StockingRenderer::new(state);
        r.set_material_knit(true);
        r.set_auto_shell_level();
        let _ = render_offscreen(&device, &queue, &mut r, 128);
        assert!(r.stocking_mesh.is_some());

        // Seed an in-flight fade + composite resource and simulate a non-Base draw_level.
        let dummy = r.stocking_mesh.take().unwrap();
        r.fade = Some(super::super::lod_fade::Fade {
            mesh: dummy,
            level: Level::Medium,
            start: 0.0,
            old_weight: 0.5,
        });
        super::super::lod_fade::Composite::ensure(&mut r.composite, &device, 64, 64);
        r.draw_level = Level::Coarse;
        assert!(r.shell_transition_active());
        assert!(r.composite.is_some());

        r.discard_draw_meshes();
        assert!(!r.shell_transition_active());
        assert!(r.fade.is_none());
        assert!(r.composite.is_none());
        assert_eq!(r.draw_level, Level::Base);
        assert!(r.stocking_mesh.is_none());
        assert!(r.body_mesh.is_none());

        // Toggle knit/stabilization also clears stale fade/composite state.
        let _ = render_offscreen(&device, &queue, &mut r, 64);
        let dummy2 = r.stocking_mesh.take().unwrap();
        r.fade = Some(super::super::lod_fade::Fade {
            mesh: dummy2,
            level: Level::Medium,
            start: 0.0,
            old_weight: 0.5,
        });
        super::super::lod_fade::Composite::ensure(&mut r.composite, &device, 64, 64);
        r.set_knit_stabilization(false);
        assert!(r.fade.is_none() && r.composite.is_none());

        r.set_material_knit(false);
        assert!(r.fade.is_none() && r.composite.is_none());
    }
}
