//! Experimental LOD0 stitch stream. Expand only at the draw boundary so that
//! skinning, solver indices and area smoothing keep their original ownership.
use super::{GpuVertex, StockingRenderer};
use glam::{DMat3, DVec3};
use reachin_core::{Recipe, WeaveType, stitch_chart::IndexFraction};
use reachin_geometry::material_field::garment::{Coverage, Garment, Level, Piece};

pub(super) const DISABLED: [f32; 4] = [0., 0., 0., -4.];

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct KnitCoverage {
    pub leg_faces: usize,
    pub panel_faces: usize,
    pub fallback_faces: usize,
}

impl StockingRenderer {
    /// Opt into chart-driven plain and micro-rib detail on the next draw.
    pub fn set_material_knit(&mut self, enabled: bool) {
        self.knit_enabled = enabled;
    }

    /// Last built shell. Rejected faces retain the original UV shading.
    pub fn knit_coverage(&self) -> Option<KnitCoverage> {
        self.knit.as_ref().map(|s| s.coverage)
    }

    pub(super) fn use_knit(&self, recipe: &Recipe) -> bool {
        self.knit_enabled
            && matches!(
                recipe.textile.weave_type,
                WeaveType::PlainSheerNylon | WeaveType::MicroRib
            )
    }
}

fn cell(i: IndexFraction) -> f64 {
    f64::from(i.index) + i.fraction
}

// A virtual cut changes the course scale, but not the needle count.
// Carry both affine extensions to the fragment. Their boundary is at
// an integral course, so interpolation never crosses a fractional reset.
fn leg(g: &Garment, parts: &[Piece]) -> Option<[[f32; 4]; 3]> {
    let lo = parts.first()?.chart;
    let hi = parts.last()?.chart;
    if hi > lo + 1 {
        return None;
    }
    let a = &g.charts()[lo];
    let b = &g.charts()[hi];
    let rest = a.chart.rest();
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
    let needle = inverse
        * DVec3::from_array(piece.reference.corners.each_ref().map(|v| {
            cell(v.address.needle) + f64::from(v.u_winding) * f64::from(rest.needles.get())
        }));
    // The foot solve changes the longitudinal coordinate as well as the
    // turn. Recover both from the largest virtual triangle, never s_param.
    let band = &g.charts()[piece.chart];
    let courses = f64::from(band.chart.rest().courses.get());
    let longitudinal = inverse
        * DVec3::from_array(
            piece
                .reference
                .corners
                .each_ref()
                .map(|v| band.low + cell(v.address.course) / courses * (band.high - band.low)),
        );
    // Keep low-frequency variation continuous over integral band resets.
    let offset: f64 = g.charts()[..lo]
        .iter()
        .filter(|band| band.side == a.side)
        .map(|band| f64::from(band.chart.rest().courses.get()))
        .sum();
    let count = f64::from(rest.courses.get());
    let out = std::array::from_fn(|i| {
        let s = longitudinal[i];
        let lower = (s - a.low) / (a.high - a.low) * count;
        let upper = if lo == hi {
            lower
        } else {
            count + (s - b.low) / (b.high - b.low) * f64::from(b.chart.rest().courses.get())
        };
        [
            needle[i] as f32,
            (lower + offset) as f32,
            (upper + offset) as f32,
            (s - a.high) as f32,
        ]
    });
    out.iter().flatten().all(|x| x.is_finite()).then_some(out)
}

pub(super) struct KnitStream {
    corners: Vec<(u32, [f32; 4])>,
    coverage: KnitCoverage,
}

impl KnitStream {
    pub(super) fn new(g: &Garment) -> Self {
        let mut coverage = KnitCoverage::default();
        let mesh = g.mesh(Level::Base);
        let mut corners = Vec::with_capacity(mesh.indices.len());
        for (face, &ids) in g
            .faces(Level::Base)
            .iter()
            .zip(mesh.indices.as_chunks::<3>().0)
        {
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
            corners.extend(ids.into_iter().zip(attr));
        }
        Self { corners, coverage }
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
        let stream = KnitStream::new(&g);
        let mut cuts = 0;
        let mut worst = 0f64;
        for (i, tri) in stream.corners.as_chunks::<3>().0.iter().enumerate() {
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
                for (value, e) in [attr.x, if attr.w >= 0. { attr.z } else { attr.y }]
                    .into_iter()
                    .zip(expected)
                {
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
            .chunks_exact(4)
            .zip(after.chunks_exact(4))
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
        let corners = r.knit.as_ref().unwrap().corners.clone();
        pose(seated);
        assert!(draw(&mut r) != after);
        assert!(r.knit.as_ref().unwrap().corners == corners);
        pose(original);
        assert!(draw(&mut r) == after, "pose round trip changed knit frame");
        r.set_material_knit(false);
        assert!(before == draw(&mut r), "toggle did not restore UV frame");
        assert!(r.knit_coverage().is_none());
    }
}
