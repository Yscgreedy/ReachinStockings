use glam::{Mat4, Vec4};
use reachin_body::pose::{MAX_JOINTS, SkinPalette};
use reachin_geometry::{GarmentVertex, GeneratedMesh, strain::vertex_metrics};

use super::GpuVertex;

type Matrices = [[[f32; 4]; 4]; MAX_JOINTS];

pub(super) struct KinematicArea {
    vertices: Vec<GpuVertex>,
    palette: Option<Matrices>,
}

impl KinematicArea {
    pub(super) fn new(vertices: Vec<GpuVertex>) -> Self {
        Self {
            vertices,
            palette: None,
        }
    }

    pub(super) fn vertices(&self) -> &[GpuVertex] {
        &self.vertices
    }

    #[cfg(test)]
    pub(super) fn cached_palette(&self) -> Option<Matrices> {
        self.palette
    }

    pub(super) fn update(&mut self, mesh: &GeneratedMesh, palette: &SkinPalette) -> bool {
        if self.palette.as_ref() == Some(&palette.matrices) {
            return false;
        }

        // Keep all render positions in bind space. Only measure a temporary
        // copy with the same weighted palette transform as eval_vertex.
        debug_assert_eq!(self.vertices.len(), mesh.vertices.len());
        for (vertex, metric) in self.vertices.iter_mut().zip(posed_metrics(mesh, &palette.matrices)) {
            vertex.posed_area = metric[3];
        }
        self.palette = Some(palette.matrices);
        true
    }
}

fn skin_point(vertex: &GarmentVertex, mats: &[Mat4; MAX_JOINTS]) -> [f32; 3] {
    let [a, b, c, d] = vertex.weights;
    let sum = a + b + c + d;
    let w = if sum > 0.0001 {
        vertex.weights.map(|w| w / sum)
    } else {
        [1.0, 0.0, 0.0, 0.0]
    };
    let [j0, j1, j2, j3] = vertex.joints.map(|j| (j as usize).min(MAX_JOINTS - 1));
    let skin = mats[j0] * w[0] + mats[j1] * w[1] + mats[j2] * w[2] + mats[j3] * w[3];
    let [x, y, z] = vertex.position;
    (skin * Vec4::new(x, y, z, 1.0)).truncate().to_array()
}

fn posed_metrics(mesh: &GeneratedMesh, matrices: &Matrices) -> Vec<[f32; 4]> {
    let mats = matrices.map(|m| Mat4::from_cols_array_2d(&m));
    let mut vertices = mesh.vertices.clone();
    for (v, source) in vertices.iter_mut().zip(&mesh.vertices) {
        v.position = skin_point(source, &mats);
    }
    // Reuse the existing chart grouping, including its periodic-U rounding
    // limits; this optical cache does not change seam topology.
    vertex_metrics(&vertices, &mesh.indices)
}

#[cfg(test)]
mod tests {
    use super::*;
    use bytemuck::Zeroable;
    use glam::Vec3;

    fn fixture_vertex(p: [f32; 3], uv: [f32; 2], joint: u16) -> GarmentVertex {
        GarmentVertex {
            position: p,
            uv,
            joints: [joint; 4],
            weights: [1.0, 0.0, 0.0, 0.0],
            ..GarmentVertex::zeroed()
        }
    }

    #[test]
    fn chart_area_smoothing_respects_rigid_motion_and_periodic_seam() {
        // Equal chart-area triangles on either side of the period boundary.
        let mesh = GeneratedMesh {
            name: "periodic graded chart".into(),
            vertices: vec![
                fixture_vertex([0., 0., 0.], [0., 0.], 0),
                fixture_vertex([0., 1., 0.], [0., 1.], 0),
                fixture_vertex([1., 0., 0.], [0.5, 0.], 1),
                fixture_vertex([0., 0., 0.], [1., 0.], 0),
                fixture_vertex([0., 1., 0.], [1., 1.], 0),
                fixture_vertex([-1., 0., 0.], [0.5, 0.], 2),
            ],
            indices: vec![0, 2, 1, 3, 4, 5],
            quads: Vec::new(),
            squish_morph_deltas: Vec::new(),
        };
        let mut cache = KinematicArea::new(mesh.vertices.iter().map(GpuVertex::from).collect());
        let mut palette = SkinPalette::default();
        assert!(cache.update(&mesh, &palette));
        assert!(!cache.update(&mesh, &palette));
        let areas = |c: &KinematicArea| c.vertices().iter().map(|v| v.posed_area).collect::<Vec<_>>();
        assert_eq!(areas(&cache), vec![2.0; 6]);

        let rigid = Mat4::from_rotation_z(0.6) * Mat4::from_translation(Vec3::new(0.2, -0.3, 0.7));
        palette.matrices = [rigid.to_cols_array_2d(); MAX_JOINTS];
        assert!(cache.update(&mesh, &palette));
        assert!(areas(&cache).iter().all(|a| (a - 2.).abs() < 1e-5));

        palette = SkinPalette::default();
        palette.matrices[1] = Mat4::from_translation(Vec3::X).to_cols_array_2d();
        palette.matrices[2] = Mat4::from_translation(0.5 * Vec3::X).to_cols_array_2d();
        assert!(cache.update(&mesh, &palette));
        assert_eq!(areas(&cache), vec![2.5, 2.5, 4.0, 2.5, 2.5, 1.0]);
        assert!(cache.vertices().iter().zip(&mesh.vertices).all(|(a, b)| a.position == b.position));
        assert!(!cache.update(&mesh, &palette));
    }

    #[test]
    fn skin_point_matches_normalized_vertex_palette() {
        let mut mats = [Mat4::IDENTITY; MAX_JOINTS];
        mats[1] = Mat4::from_translation(Vec3::X);
        let mut vertex = fixture_vertex([1., 0., 0.], [0., 0.], 0);
        vertex.joints = [0, 1, 2, 3];
        vertex.weights = [2., 6., 0., 0.];
        assert_eq!(skin_point(&vertex, &mats), [1.75, 0., 0.]);
        vertex.joints[0] = 1;
        vertex.weights = [0.; 4];
        assert_eq!(skin_point(&vertex, &mats), [2., 0., 0.]);
    }

    #[test]
    fn selected_mannequin_cache_reuses_fixed_palette() {
        use reachin_body::{BodySource, pose::{sample_local_pose, solve_local_pose}};
        use reachin_core::{PosePreset, find_preset};
        use reachin_geometry::generate_stocking_assets_for_body;
        use std::{collections::HashMap, time::Instant};

        let mut recipe = find_preset("sheer_20d_black").unwrap();
        let body = BodySource::from_recipe(&recipe).unwrap().load().unwrap();
        let mesh = generate_stocking_assets_for_body(&recipe, body.as_ref()).lod0;
        let mut cache = KinematicArea::new(mesh.vertices.iter().map(GpuVertex::from).collect());
        recipe.pose.preset = PosePreset::HighHeel;
        let palette = solve_local_pose(
            body.skeleton(),
            &sample_local_pose(body.skeleton(), &recipe.pose, 0.0),
        );
        let start = Instant::now();
        assert!(cache.update(&mesh, &palette));
        let update_time = start.elapsed();
        let mut shared = HashMap::new();
        let mut joined_seams = 0usize;
        for (v, gpu) in mesh.vertices.iter().zip(cache.vertices()) {
            let key = (
                v.position.map(f32::to_bits),
                (v.uv[0].rem_euclid(1.) * 1e6).round() as u32,
                v.uv[1].to_bits(),
            );
            let (other, area): (&GarmentVertex, f32) =
                *shared.entry(key).or_insert((v, gpu.posed_area));
            if (v.uv[0] - other.uv[0]).abs() > 0.5
                && v.joints == other.joints && v.weights == other.weights
            {
                assert_eq!(gpu.posed_area, area);
                joined_seams += 1;
            }
        }
        let start = Instant::now();
        for _ in 0..20 {
            assert!(!cache.update(&mesh, &palette));
        }
        let cached_time = start.elapsed() / 20;
        recipe.pose.preset = PosePreset::Seated;
        let next = solve_local_pose(
            body.skeleton(),
            &sample_local_pose(body.skeleton(), &recipe.pose, 0.0),
        );
        assert!(cache.update(&mesh, &next));
        assert!(!cache.update(&mesh, &next));
        eprintln!(
            "{} vertices/{} triangles; posed area update {:?}, cached palette check {:?}, joined periodic copies {}",
            mesh.vertex_count(), mesh.tri_count(), update_time, cached_time, joined_seams
        );
    }
}
