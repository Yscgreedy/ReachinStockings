//! #422 C1: discrete constructor addresses within ONE conformal build.
//! No continuity across independent builds, face interiors or pose is implied.
use super::*;
use crate::toe_closure::{CapMap, ClipOrigin};

#[derive(Debug, PartialEq, Eq)]
enum Rejection {
    CutIntersection,
    Missing,
    Approximate,
}

// Source-identical U copies share a material point but retain distinct indices.
// A cut intersection has no recorded edge parameter in BuildTrace. Even an
// exact decimation root cannot turn it into a known constructor address.
fn address(origin: ClipOrigin, dest: Option<LodVertexDestination>) -> Result<u32, Rejection> {
    let ClipOrigin::Original { source_vertex, .. } = origin else {
        return Err(Rejection::CutIntersection);
    };
    match dest {
        None => Err(Rejection::Missing),
        Some(d) if !d.exact => Err(Rejection::Approximate),
        Some(_) => Ok(source_vertex),
    }
}

#[test]
fn seam_copies_share_only_their_source_and_collapses_never_claim_it() {
    let original = |source_vertex, wraps_u| ClipOrigin::Original {
        source_vertex,
        wraps_u,
    };
    let dest = |exact| Some(LodVertexDestination { vertex: 0, exact });
    assert_eq!(address(original(7, false), dest(true)), Ok(7));
    assert_eq!(address(original(7, true), dest(true)), Ok(7));
    assert_eq!(address(original(8, false), dest(true)), Ok(8));
    assert_eq!(
        address(original(8, false), dest(false)),
        Err(Rejection::Approximate)
    );
    assert_eq!(address(original(7, true), None), Err(Rejection::Missing));
    assert_eq!(
        address(ClipOrigin::BoundaryIntersection, dest(true)),
        Err(Rejection::CutIntersection)
    );
}

#[test]
fn coincident_collapse_cannot_overwrite_exact_owner() {
    use bytemuck::Zeroable;

    // Two distinct constructor points with identical position and UV. The
    // second triangle becomes a duplicate after collapsing 3 onto 0.
    let vertices = [[0., 0., 0.], [1., 0., 0.], [0., 1., 0.], [0., 0., 0.]]
        .map(|position| GarmentVertex {
            position,
            ..GarmentVertex::zeroed()
        })
        .to_vec();
    let mesh = GeneratedMesh {
        name: "coincident".into(),
        vertices,
        indices: vec![0, 1, 2, 3, 1, 2],
        quads: Vec::new(),
        squish_morph_deltas: vec![[0.; 3]; 4],
    };
    let mut destinations = Vec::new();
    let out = apply_conformal_decimation(&mesh, "lod", &[(3, 0)], Some(&mut destinations));
    assert_eq!(out.indices, [0, 1, 2, 0, 1, 2]);
    let resolve = |i: usize| {
        let d = destinations[i].unwrap();
        let origin = ClipOrigin::Original {
            source_vertex: i as u32,
            wraps_u: false,
        };
        let dest = LodVertexDestination {
            vertex: d.vertex,
            exact: d.exact,
        };
        (d.vertex, address(origin, Some(dest)))
    };
    assert_eq!(resolve(0), (0, Ok(0)));
    assert_eq!(resolve(3), (0, Err(Rejection::Approximate)));
}

#[test]
fn bundled_pantyhose_audit_every_vertex_before_contact() {
    let mut recipe = Recipe::default();
    recipe.silhouette.cut_type = CutType::Pantyhose;
    recipe.silhouette.s_end = 0.90;
    recipe.silhouette.thigh_squish = 0.0;
    let body = BodySource::Bundled(recipe.pose.mannequin).load().unwrap();
    let mut diagnostic = ToeClosureDiagnostic::default();
    let mut capture = CapMap::default();
    let mut provenance = None;
    let assets = build_unsolved_with_provenance(
        &recipe,
        body.as_ref(),
        Some(&mut diagnostic),
        Some(&mut capture),
        Some(&mut provenance),
        None,
        false,
    );
    let ordinary = build_unsolved(&recipe, body.as_ref());
    assert_same_generated_mesh(&ordinary.lod0, &assets.lod0);
    assert_same_generated_mesh(&ordinary.lod1, &assets.lod1);
    assert_same_generated_mesh(&ordinary.lod2, &assets.lod2);

    let origins = &capture.clip_origins;
    let base = &assets.lod0.vertices;
    assert_eq!(origins.len(), base.len());
    assert_eq!(diagnostic.ridges.len(), 2);
    let mut copies = std::collections::BTreeMap::new();
    let mut cuts = 0;
    let mut seams = 0;
    for (i, &origin) in origins.iter().enumerate() {
        let ClipOrigin::Original { source_vertex, wraps_u } = origin else {
            cuts += 1;
            assert_eq!(base[i].s_param, recipe.silhouette.coverage_bounds()[1]);
            continue;
        };
        if let Some((other, j)) = copies.insert(source_vertex, (wraps_u, i)) {
            assert_ne!(other, wraps_u);
            assert_eq!(base[j].position, base[i].position);
            let (plain, wrapped) = if wraps_u { (j, i) } else { (i, j) };
            assert_eq!(base[plain].uv[0] + 1.0, base[wrapped].uv[0]);
            seams += 1;
        }
    }
    assert!(cuts > 0 && seams > 0);
    for ridge in &diagnostic.ridges {
        for point in &ridge.lods[0].points {
            assert!(!point.exact_vertices.is_empty());
            for &i in &point.exact_vertices {
                assert!(matches!(origins[i as usize], ClipOrigin::Original { source_vertex, .. }
                    if source_vertex == point.source_vertex));
            }
        }
    }

    let provenance = provenance.unwrap();
    for (mesh, map, cap) in [
        (&assets.lod1, provenance.lod1.unwrap(), &capture.levels[1]),
        (&assets.lod2, provenance.lod2.unwrap(), &capture.levels[2]),
    ] {
        assert_eq!(map.vertex_destinations.len(), origins.len());
        let mut roots = vec![None; mesh.vertices.len()];
        let mut accepted = 0;
        let mut approximate = 0;
        let mut missing = 0;
        let mut boundary = 0;
        for (i, &dest) in map.vertex_destinations.iter().enumerate() {
            let result = address(origins[i], dest);
            if let Some(d) = dest {
                let j = d.vertex as usize;
                assert!(j < roots.len());
                if d.exact {
                    assert!(roots[j].replace(i).is_none(), "duplicate exact root");
                    let out = &mesh.vertices[j];
                    assert_eq!(out.position, base[i].position);
                    assert_eq!(out.uv, base[i].uv);
                    assert_eq!(out.joints, base[i].joints);
                    assert_eq!(out.weights, base[i].weights);
                    assert_eq!(cap.get(&d.vertex), capture.levels[0].get(&(i as u32)));
                }
            }
            match result {
                Ok(id) => {
                    let d = dest.unwrap();
                    assert!(d.exact);
                    assert_eq!(roots[d.vertex as usize], Some(i));
                    if let Some(&(owner, _)) = cap.get(&d.vertex) {
                        assert_eq!(id, owner);
                    }
                    accepted += 1;
                }
                Err(Rejection::Approximate) => approximate += 1,
                Err(Rejection::Missing) => missing += 1,
                Err(Rejection::CutIntersection) => boundary += 1,
            }
        }
        assert!(roots.iter().all(Option::is_some));
        assert_eq!(boundary, cuts);
        assert_eq!(accepted + approximate + missing + boundary, origins.len());
        assert!(accepted > 0 && approximate > 0);
        eprintln!(
            "{}: exact={accepted} approximate={approximate} missing={missing} cut={boundary} seam_pairs={seams}",
            mesh.name
        );
    }
}
