use std::collections::HashMap;

use bevy_mikktspace::{Geometry, TangentSpace};
use glam::Vec3;
use reachin_geometry::{GarmentVertex, GeneratedMesh};

/// The GLB's vertex domain follows corner tangents, not the preview mesh's
/// vertex indices. Both shape-key endpoints must use the same resulting domain.
struct CornerGeometry<'a> {
    mesh: &'a GeneratedMesh,
    corners: Vec<Option<[f32; 4]>>,
}

impl CornerGeometry<'_> {
    fn vertex(&self, face: usize, vert: usize) -> &GarmentVertex {
        &self.mesh.vertices[self.mesh.indices[face * 3 + vert] as usize]
    }
}

impl Geometry for CornerGeometry<'_> {
    fn num_faces(&self) -> usize {
        self.mesh.indices.len() / 3
    }

    fn num_vertices_of_face(&self, _: usize) -> usize {
        3
    }

    fn position(&self, face: usize, vert: usize) -> [f32; 3] {
        self.vertex(face, vert).position
    }

    fn normal(&self, face: usize, vert: usize) -> [f32; 3] {
        Vec3::from_array(self.vertex(face, vert).normal)
            .normalize()
            .to_array()
    }

    fn tex_coord(&self, face: usize, vert: usize) -> [f32; 2] {
        mikk_uv(self.vertex(face, vert).uv)
    }

    fn set_tangent(&mut self, space: Option<TangentSpace>, face: usize, vert: usize) {
        self.corners[face * 3 + vert] = space.map(|s| s.tangent_encoded());
    }
}

fn mikk_uv([u, v]: [f32; 2]) -> [f32; 2] {
    // Use the same round-trip V as the exported glTF texture coordinates.
    // The +Y basis is derived in bottom-left UV space, as Blender does.
    [u, 1.0 - (1.0 - v)]
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct DegenerateUvBasis {
    pub(crate) degenerate_triangles: usize,
    pub(crate) missing_triangles: usize,
    pub(crate) missing_corners: usize,
}

impl DegenerateUvBasis {
    pub(crate) fn error(self, mesh_name: &str) -> String {
        format!(
            "{mesh_name}: cannot build GLB tangent domains: MikkTSpace has no basis for {} corners on {} UV-degenerate triangles",
            self.missing_corners, self.missing_triangles
        )
    }
}

enum CornerTangents {
    Complete(Vec<[f32; 4]>),
    IncompleteDegenerateUv(DegenerateUvBasis),
}

fn validate_triangle(
    mesh: &GeneratedMesh,
    face: usize,
    tangents: [[f32; 4]; 3],
) -> Result<(), &'static str> {
    for (corner, t) in tangents.iter().enumerate() {
        let n = Vec3::from_array(mesh.vertices[mesh.indices[face * 3 + corner] as usize].normal);
        let dir = Vec3::new(t[0], t[1], t[2]);
        if !dir.is_normalized() || n.dot(dir).abs() > 1e-3 || !matches!(t[3], -1.0 | 1.0) {
            return Err("invalid tangent frame");
        }
    }
    if tangents[0][3] != tangents[1][3] || tangents[0][3] != tangents[2][3] {
        return Err("triangle has inconsistent tangent handedness");
    }
    Ok(())
}

fn incomplete_uv_basis(
    mesh: &GeneratedMesh,
    corners: &[Option<[f32; 4]>],
) -> Result<DegenerateUvBasis, &'static str> {
    if corners.len() != mesh.indices.len() {
        return Err("MikkTSpace corner count mismatch");
    }
    let mut report = DegenerateUvBasis {
        degenerate_triangles: 0,
        missing_triangles: 0,
        missing_corners: 0,
    };
    for (face, (indices, tangent)) in mesh
        .indices
        .as_chunks::<3>()
        .0
        .iter()
        .zip(corners.as_chunks::<3>().0)
        .enumerate()
    {
        let [a, b, c] = indices.map(|i| &mesh.vertices[i as usize]);
        let [p, q, r] = [a, b, c].map(|v| Vec3::from_array(v.position));
        let area = (q - p).cross(r - p);
        if !area.is_finite() || area == Vec3::ZERO {
            return Err("cannot omit tangents for geometrically degenerate triangles");
        }
        // Classify the actual exported f32 UV values in f64, not the
        // rounded f32 product: near-collinear UVs need not be collapsed.
        let [u, v, w] = [a, b, c].map(|v| mikk_uv(v.uv).map(f64::from));
        let det = (v[0] - u[0]) * (w[1] - u[1]) - (w[0] - u[0]) * (v[1] - u[1]);
        if !det.is_finite() {
            return Err("non-finite UV determinant");
        }
        if det == 0.0 {
            // Exact-zero UV determinant means this face has no unique UV basis.
            // No tangent from such a chart will be serialized in the fallback.
            report.degenerate_triangles += 1;
            let missing = tangent.iter().filter(|t| t.is_none()).count();
            report.missing_corners += missing;
            report.missing_triangles += usize::from(missing > 0);
        } else {
            let [Some(a), Some(b), Some(c)] = *tangent else {
                return Err("MikkTSpace has no basis for a nondegenerate UV corner");
            };
            validate_triangle(mesh, face, [a, b, c])?;
        }
    }
    if report.missing_corners == 0 {
        return Err("MikkTSpace has no basis for a mesh corner");
    }
    if report.degenerate_triangles == mesh.indices.len() / 3 {
        return Err("cannot omit tangents when the entire UV primitive is degenerate");
    }
    Ok(report)
}

fn inspect_corner_tangents(mesh: &GeneratedMesh) -> Result<CornerTangents, String> {
    let fail = |reason| format!("{}: cannot build GLB tangent domains: {reason}", mesh.name);
    if mesh.indices.is_empty()
        || !mesh.indices.len().is_multiple_of(3)
        || mesh
            .indices
            .iter()
            .any(|&i| i as usize >= mesh.vertices.len())
    {
        return Err(fail("invalid triangle indices"));
    }
    if mesh.vertices.iter().any(|v| {
        !v.position.iter().all(|x| x.is_finite())
            || !v.uv.iter().all(|x| x.is_finite())
            || !Vec3::from_array(v.normal).is_normalized()
    }) {
        return Err(fail("non-finite position/UV or non-unit normal"));
    }
    let mut geometry = CornerGeometry {
        mesh,
        corners: vec![None; mesh.indices.len()],
    };
    bevy_mikktspace::generate_tangents(&mut geometry)
        .map_err(|_| fail("MikkTSpace generation failed"))?;

    if geometry.corners.iter().any(Option::is_none) {
        return incomplete_uv_basis(mesh, &geometry.corners)
            .map(CornerTangents::IncompleteDegenerateUv)
            .map_err(fail);
    }

    let corners: Vec<_> = geometry.corners.into_iter().flatten().collect();
    for (face, tangents) in corners.as_chunks::<3>().0.iter().enumerate() {
        validate_triangle(mesh, face, *tangents).map_err(fail)?;
    }
    Ok(CornerTangents::Complete(corners))
}

pub(crate) fn corner_tangents(mesh: &GeneratedMesh) -> Result<Vec<[f32; 4]>, String> {
    match inspect_corner_tangents(mesh)? {
        CornerTangents::Complete(corners) => Ok(corners),
        CornerTangents::IncompleteDegenerateUv(report) => Err(report.error(&mesh.name)),
    }
}

#[derive(Hash, PartialEq, Eq)]
struct TangentDomain {
    source: u32,
    basis: [u32; 4],
    released: Option<[u32; 4]>,
}

fn tangent_key(tangent: [f32; 4]) -> [u32; 4] {
    tangent.map(|v| if v == 0.0 { 0 } else { v.to_bits() })
}

fn duplicate_vertex(mesh: &mut GeneratedMesh, source: usize) -> Result<u32, String> {
    let next = u32::try_from(mesh.vertices.len())
        .map_err(|_| format!("{}: GLB vertex index overflow", mesh.name))?;
    let has_deltas = mesh.squish_morph_deltas.len() == mesh.vertices.len();
    mesh.vertices.push(mesh.vertices[source]);
    if has_deltas {
        mesh.squish_morph_deltas
            .push(mesh.squish_morph_deltas[source]);
    }
    Ok(next)
}

pub(crate) enum SplitError {
    Invalid(String),
    IncompleteDegenerateUv(DegenerateUvBasis),
}

impl From<String> for SplitError {
    fn from(reason: String) -> Self {
        Self::Invalid(reason)
    }
}

pub(crate) fn split(
    basis: &GeneratedMesh,
    released: Option<&GeneratedMesh>,
) -> Result<(GeneratedMesh, Option<GeneratedMesh>), String> {
    split_with_report(basis, released).map_err(|err| match err {
        SplitError::Invalid(reason) => reason,
        SplitError::IncompleteDegenerateUv(report) => report.error(&basis.name),
    })
}

pub(crate) fn split_with_report(
    basis: &GeneratedMesh,
    released: Option<&GeneratedMesh>,
) -> Result<(GeneratedMesh, Option<GeneratedMesh>), SplitError> {
    if let Some(released) = released
        && (basis.vertices.len() != released.vertices.len()
            || basis.indices != released.indices
            || basis
                .vertices
                .iter()
                .zip(&released.vertices)
                .any(|(a, b)| a.uv != b.uv || a.joints != b.joints || a.weights != b.weights))
    {
        return Err(format!(
            "{}: thigh release requires matching topology, UVs and skin",
            basis.name
        )
        .into());
    }
    let base_tangents = match inspect_corner_tangents(basis)? {
        CornerTangents::Complete(tangents) => tangents,
        CornerTangents::IncompleteDegenerateUv(report) => {
            return Err(SplitError::IncompleteDegenerateUv(report));
        }
    };
    let release_tangents = released.map(corner_tangents).transpose()?;
    if let Some(tangents) = &release_tangents
        && base_tangents
            .iter()
            .zip(tangents)
            .any(|(a, b)| a[3] != b[3])
    {
        return Err(format!(
            "{}: thigh release changes corner tangent handedness",
            basis.name
        )
        .into());
    }

    let mut base_mesh = basis.clone();
    let mut release_mesh = released.cloned();
    base_mesh.quads.clear();
    if let Some(mesh) = &mut release_mesh {
        mesh.quads.clear();
    }
    let mut first_domain = vec![false; basis.vertices.len()];
    let mut domains: HashMap<TangentDomain, u32> = HashMap::new();
    for (corner, &source) in basis.indices.iter().enumerate() {
        let base_tangent = base_tangents[corner];
        let release_tangent = release_tangents.as_ref().map(|ts| ts[corner]);
        let domain = TangentDomain {
            source,
            basis: tangent_key(base_tangent),
            released: release_tangent.map(tangent_key),
        };
        let destination = if let Some(&destination) = domains.get(&domain) {
            destination
        } else {
            let source_index = source as usize;
            let destination = if first_domain[source_index] {
                let destination = duplicate_vertex(&mut base_mesh, source_index)?;
                if let Some(mesh) = &mut release_mesh {
                    let paired = duplicate_vertex(mesh, source_index)?;
                    debug_assert_eq!(destination, paired);
                }
                destination
            } else {
                first_domain[source_index] = true;
                source
            };
            base_mesh.vertices[destination as usize].tangent = base_tangent;
            if let (Some(mesh), Some(tangent)) = (&mut release_mesh, release_tangent) {
                mesh.vertices[destination as usize].tangent = tangent;
            }
            domains.insert(domain, destination);
            destination
        };
        base_mesh.indices[corner] = destination;
        if let Some(mesh) = &mut release_mesh {
            mesh.indices[corner] = destination;
        }
    }

    // Unreferenced vertices have no corner domain; keep their other attributes
    // and give them a finite orthogonal frame rather than retaining stale tangents.
    for (i, &used) in first_domain.iter().enumerate() {
        if !used {
            let set_unused = |mesh: &mut GeneratedMesh| {
                let v = &mut mesh.vertices[i];
                let t = Vec3::from_array(v.normal).any_orthonormal_vector();
                v.tangent = [t.x, t.y, t.z, 1.0];
            };
            set_unused(&mut base_mesh);
            if let Some(mesh) = &mut release_mesh {
                set_unused(mesh);
            }
        }
    }
    Ok((base_mesh, release_mesh))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mirrored() -> GeneratedMesh {
        let positions = [
            [0., 0., 0.],
            [1., 0., 0.],
            [0.2, 1., 0.15],
            [0.1, -0.8, 0.43],
        ];
        let uvs = [[0., 0.], [1., 0.], [0.2, 0.9], [0.15, 0.8]];
        GeneratedMesh {
            name: "mirrored".to_owned(),
            vertices: positions
                .into_iter()
                .zip(uvs)
                .enumerate()
                .map(|(i, (position, uv))| GarmentVertex {
                    position,
                    normal: [0., 0., 1.],
                    tangent: [1., 0., 0., 1.],
                    uv,
                    stretch: 1.2 + i as f32 * 0.1,
                    s_param: 0.1 * i as f32,
                    joints: [i as u16, 1, 2, 3],
                    weights: [0.4, 0.3, 0.2, 0.1],
                })
                .collect(),
            indices: vec![0, 1, 2, 0, 3, 1],
            quads: Vec::new(),
            squish_morph_deltas: vec![[0.1, -0.2, 0.3]; 4],
        }
    }

    #[test]
    fn mirrored_corners_split_in_one_paired_domain_without_changing_source_data() {
        let basis = mirrored();
        let mut released = basis.clone();
        released.vertices[3].position[0] += 0.27;
        let raw_base = corner_tangents(&basis).unwrap();
        let raw_end = corner_tangents(&released).unwrap();
        assert_eq!(
            raw_base.iter().map(|t| t[3]).collect::<Vec<_>>(),
            [1., 1., 1., -1., -1., -1.]
        );
        let (split_base, split_end) = split(&basis, Some(&released)).unwrap();
        let split_end = split_end.unwrap();
        assert_eq!(split_base.vertices.len(), 6);
        assert_eq!(split_base.indices, split_end.indices);
        assert_eq!(split_end.vertices.len(), 6);
        assert_eq!(split_base.squish_morph_deltas.len(), 6);
        for (corner, (&src, &dst)) in basis.indices.iter().zip(&split_base.indices).enumerate() {
            for (original, output, tangent) in [
                (&basis, &split_base, raw_base[corner]),
                (&released, &split_end, raw_end[corner]),
            ] {
                let mut expected = original.vertices[src as usize];
                expected.tangent = tangent;
                assert_eq!(
                    bytemuck::bytes_of(&output.vertices[dst as usize]),
                    bytemuck::bytes_of(&expected)
                );
                assert_eq!(
                    output.squish_morph_deltas[dst as usize],
                    original.squish_morph_deltas[src as usize]
                );
            }
        }
        assert_eq!(basis.indices, [0, 1, 2, 0, 3, 1]);
        assert_eq!(basis.vertices.len(), 4);
    }

    #[test]
    fn partial_uv_omission_never_hides_valid_chart_or_geometric_errors() {
        let mut mesh = mirrored();
        let v = mesh.vertices[0];
        for position in [[2., 0., 0.], [3., 0., 0.], [2., 1., 0.]] {
            mesh.vertices.push(GarmentVertex {
                position,
                uv: [0., 0.],
                ..v
            });
        }
        mesh.indices.extend([4, 5, 6]);
        let positive = Some([1., 0., 0., 1.]);
        let negative = Some([1., 0., 0., -1.]);
        let corners = [
            positive, positive, positive, negative, negative, negative, None, None, None,
        ];
        assert_eq!(
            incomplete_uv_basis(&mesh, &corners).unwrap(),
            DegenerateUvBasis {
                degenerate_triangles: 1,
                missing_triangles: 1,
                missing_corners: 3,
            }
        );
        for (replacement, error) in [
            (None, "nondegenerate UV corner"),
            (negative, "inconsistent tangent handedness"),
            (Some([0., 0., 1., 1.]), "invalid tangent frame"),
        ] {
            let mut bad = corners;
            bad[0] = replacement;
            assert!(
                incomplete_uv_basis(&mesh, &bad)
                    .unwrap_err()
                    .contains(error)
            );
        }
        // The third UV is one f32 ULP above twice b.v. The rounded f32
        // determinant cancels to zero, but the actual UV chart is nonzero.
        let mut near_uv = mesh.clone();
        near_uv.vertices[4].uv = [0., 0.];
        near_uv.vertices[5].uv = [f32::from_bits(0x3eca7f03), f32::from_bits(0x3ec74b4c)];
        near_uv.vertices[6].uv = [f32::from_bits(0x3f4a7f03), f32::from_bits(0x3f474b4d)];
        let b = mikk_uv(near_uv.vertices[5].uv);
        let c = mikk_uv(near_uv.vertices[6].uv);
        let left_f32 = b[0] * c[1];
        let right_f32 = c[0] * b[1];
        assert_eq!(left_f32, right_f32);
        assert_ne!(
            f64::from(b[0]) * f64::from(c[1]),
            f64::from(c[0]) * f64::from(b[1])
        );
        assert!(
            incomplete_uv_basis(&near_uv, &corners)
                .unwrap_err()
                .contains("nondegenerate UV corner")
        );
        let mut collapsed_geometry = mesh.clone();
        collapsed_geometry.vertices[6].position = collapsed_geometry.vertices[5].position;
        assert!(
            incomplete_uv_basis(&collapsed_geometry, &corners)
                .unwrap_err()
                .contains("geometrically degenerate")
        );
        let mut collapsed_uv = mesh;
        for v in &mut collapsed_uv.vertices {
            v.uv = [0., 0.];
        }
        assert!(
            incomplete_uv_basis(&collapsed_uv, &corners)
                .unwrap_err()
                .contains("entire UV primitive")
        );
    }

    #[test]
    fn rejects_mismatched_endpoint_and_invalid_triangle_indices() {
        let base = mirrored();
        let mut released = base.clone();
        released.vertices[3].uv[0] += 0.1;
        assert!(
            split(&base, Some(&released))
                .unwrap_err()
                .contains("matching topology")
        );
        let mut invalid = base;
        invalid.indices[0] = 100;
        assert!(
            split(&invalid, None)
                .unwrap_err()
                .contains("invalid triangle indices")
        );
    }
}
