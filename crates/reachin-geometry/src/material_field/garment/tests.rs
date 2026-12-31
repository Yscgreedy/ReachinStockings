use super::*;
use reachin_body::BodySource;

fn key() -> AssetRef {
    AssetRef {
        id: "nominal-probe".into(),
        revision: 1,
    }
}

#[test]
fn whole_garment() {
    let recipe = Recipe::default();
    let body = BodySource::Bundled(recipe.pose.mannequin).load().unwrap();
    let g = generate(&recipe, body.as_ref(), key()).unwrap();
    assert_eq!(g.charts().len(), 12);
    for level in [Level::Base, Level::Medium, Level::Coarse] {
        let mut counts = [0; 8];
        let faces = g.faces(level);
        assert_eq!(faces.len(), g.mesh(level).tri_count());
        for (i, f) in faces.iter().enumerate() {
            if let Origin::Retained(id) = f.origin {
                assert_eq!(
                    g.fate(level, id as usize),
                    Some(FaceRetention::Retained {
                        output_triangle: i as u32
                    })
                );
                assert_eq!(f.coverage, g.faces(Level::Base)[id as usize].coverage);
                counts[6] += 1;
            }
            if matches!(f.origin, Origin::Rebuilt(_)) {
                counts[7] += 1;
            }
            match &f.coverage {
                Coverage::Panel(_) => counts[1] += 1,
                Coverage::Unmapped(e) => {
                    counts[2 + *e as usize] += 1;
                }
                Coverage::Leg(parts) => {
                    counts[0] += 1;
                    let area: f64 = parts
                        .iter()
                        .map(|p| {
                            let [a, b, c] = p.barycentric;
                            a.dot(b.cross(c))
                        })
                        .sum();
                    assert!((area - 1.).abs() < 1e-9);
                }
            }
        }
        println!(
            "{level:?} total {} [leg, panel, owner, singular, turn, chart, retained, rebuilt] {counts:?}",
            faces.len()
        );
        assert_eq!(counts[0] + counts[1], faces.len());
        if level != Level::Base {
            assert_eq!(counts[6] + counts[7], faces.len());
        }
        let mut hits = vec![0; g.charts().len()];
        for (i, face) in faces.iter().enumerate() {
            let mesh = g.mesh(level);
            let [p, q, r] = mesh.indices.as_chunks::<3>().0[i]
                .map(|id| DVec3::from(mesh.vertices[id as usize].position.map(f64::from)));
            if let Coverage::Leg(parts) = &face.coverage {
                for part in parts {
                    let [a, b, c] = part.barycentric;
                    let w = (a + b + c) / 3.;
                    let crate::stitch_tracking::MaterialPoint::Leg(address) =
                        g.lookup(level, i, w.to_array()).unwrap()
                    else {
                        panic!()
                    };
                    let field = g.field(level, part.chart, Some(i)).unwrap();
                    let point = field
                        .bind(&address.reference)
                        .unwrap()
                        .evaluate(&mesh.vertices)
                        .unwrap();
                    assert!(point.position_m.distance(p * w.x + q * w.y + r * w.z) < 1e-7);
                    hits[part.chart] += 1;
                }
            } else {
                assert!(matches!(
                    g.lookup(level, i, [0.25, 0.5, 0.25]),
                    Ok(crate::stitch_tracking::MaterialPoint::Patch(_))
                ));
            }
        }
        assert!(hits.iter().all(|&n| n > 0));
    }
}

#[test]
fn alternate_cuts() {
    use reachin_core::CutType;
    for (cut, open) in [
        (CutType::Ankle, false),
        (CutType::KneeHigh, true),
        (CutType::Pantyhose, false),
    ] {
        let mut recipe = Recipe::default();
        recipe.silhouette.cut_type = cut;
        recipe.silhouette.s_end = cut.default_s_end();
        recipe.silhouette.open_toe = open;
        let body = BodySource::Bundled(recipe.pose.mannequin).load().unwrap();
        let g = generate(&recipe, body.as_ref(), key()).unwrap();
        for level in [Level::Base, Level::Medium, Level::Coarse] {
            let faces = g.faces(level);
            let mut missing = [0; 4];
            let mut shared = 0;
            for f in faces {
                match &f.coverage {
                    Coverage::Panel(c) => match c[0].chart.identity().owner {
                        Owner::Toe(_) => assert!(!open),
                        Owner::SharedCrotch => shared += 1,
                    },
                    Coverage::Unmapped(e) => missing[*e as usize] += 1,
                    _ => {}
                }
            }
            println!(
                "{cut:?} {open} {level:?}: {} faces, shared {shared}, missing {missing:?}",
                faces.len()
            );
            assert!(!faces.is_empty());
            assert_eq!(missing, [0; 4]);
            assert_eq!(shared > 0, cut == CutType::Pantyhose);
        }
    }
}

#[test]
fn lod_point_transfer() {
    let recipe = Recipe::default();
    let body = BodySource::Bundled(recipe.pose.mannequin).load().unwrap();
    let g = generate(&recipe, body.as_ref(), key()).unwrap();
    for level in [Level::Medium, Level::Coarse] {
        let transfer = g.transfer(level).unwrap();
        let w = [0.25, 0.5, 0.25];
        assert!(transfer.map(0, [0.; 3], true).is_err());
        let mut counts = [0; 4];
        let mut distances = Vec::new();
        let position = |l, face: usize, weights: [f64; 3]| {
            let mesh = g.mesh(l);
            let [a, b, c] = mesh.indices.as_chunks::<3>().0[face]
                .map(|i| DVec3::from(mesh.vertices[i as usize].position.map(f64::from)));
            a * weights[0] + b * weights[1] + c * weights[2]
        };
        for source in 0..g.faces(Level::Base).len() {
            let strict = transfer.map(source, w, false);
            if let Some(FaceRetention::Retained { output_triangle }) = g.fate(level, source) {
                assert_eq!(
                    strict.unwrap(),
                    Destination {
                        face: output_triangle as usize,
                        weights: w,
                        exact: true
                    }
                );
                counts[0] += 1;
                continue;
            }
            assert_eq!(strict, Err(FieldError::Outside));
            match transfer.map(source, w, true) {
                Ok(dst) => {
                    assert!(!dst.exact);
                    distances.push(
                        1000.
                            * position(Level::Base, source, w).distance(position(
                                level,
                                dst.face,
                                dst.weights,
                            )),
                    );
                    if let crate::stitch_tracking::MaterialPoint::Patch(src) =
                        g.lookup(Level::Base, source, w).unwrap()
                    {
                        let crate::stitch_tracking::MaterialPoint::Patch(out) =
                            g.lookup(level, dst.face, dst.weights).unwrap()
                        else {
                            panic!()
                        };
                        assert_eq!(src.chart, out.chart);
                        assert!(
                            DVec2::from_array(src.declared_rest_mm)
                                .distance(DVec2::from_array(out.declared_rest_mm))
                                < 1e-6
                        );
                        counts[1] += 1;
                        continue;
                    }
                    let leg = |l, f, b| match g.lookup(l, f, b).unwrap() {
                        crate::stitch_tracking::MaterialPoint::Leg(m) => m,
                        _ => panic!(),
                    };
                    let src = leg(Level::Base, source, w);
                    let out = leg(level, dst.face, dst.weights);
                    assert_eq!(src.reference.address.chart, out.reference.address.chart);
                    assert!(
                        DVec2::from_array(src.declared_rest_mm)
                            .distance(DVec2::from_array(out.declared_rest_mm))
                            < 1e-6
                    );
                    counts[1] += 1;
                }
                Err(FieldError::Outside) => counts[2] += 1,
                Err(FieldError::Ambiguous) => counts[3] += 1,
                Err(e) => panic!("{source}: {e:?}"),
            }
        }
        distances.sort_by(f64::total_cmp);
        // Same unfiltered sample set as C3. Guard displacement as well as coverage.
        let (p95, max) = if level == Level::Medium {
            (4.0, 9.0)
        } else {
            (6.0, 15.0)
        };
        assert!(distances[distances.len() * 95 / 100] < p95 && *distances.last().unwrap() < max);
        println!(
            "approximate displacement in mm p95 {} max {}",
            distances[distances.len() * 95 / 100],
            distances.last().unwrap()
        );
        println!("{level:?} [exact, approximate, outside, ambiguous] {counts:?}");
        assert!(counts[0] > 0 && counts[1] > 0);
        assert!(counts[3] <= 5 && counts[2] + counts[3] <= g.faces(Level::Base).len() / 100);
    }
}

#[test]
fn seam_and_region_cut_preserve_phase() {
    let recipe = Recipe::default();
    let bands = bands(&recipe, &key()).unwrap();
    let side = LegSide::Left;
    let vertex = |s, turn| Seed {
        side: Some(side),
        s,
        turn,
        p: DVec3::ZERO,
        cap: false,
        hub: false,
        tip: None,
        saddle: None,
        toe: false,
        shared: false,
    };
    let src = [vertex(0.2, 0.99), vertex(0.2, 0.01), vertex(0.3, 0.01)];
    let parts = split(src, side, &bands).unwrap();
    assert_eq!(parts.len(), 3);
    let mut cut = Vec::new();
    for part in &parts {
        let chart = &bands[part.chart].chart;
        for (c, w) in part.reference.corners.iter().zip(part.barycentric) {
            let sample = chart.project(c).unwrap();
            let u = sample.canonical_uv[0] + f64::from(c.u_winding);
            assert!((u - (0.99 * w.x + 1.01 * (w.y + w.z))).abs() < 1e-12);
            if (w.z - 0.5).abs() < 1e-12 {
                cut.push(sample.declared_rest_mm[1]);
            }
        }
    }
    assert!(cut.len() >= 4 && cut.iter().all(|s| (s - cut[0]).abs() < 1e-9));
    assert_eq!(
        split(
            [vertex(0.2, 0.), vertex(0.2, 0.4), vertex(0.3, 0.7)],
            side,
            &bands
        ),
        Err(Missing::UnstableTurn)
    );
}

#[test]
fn no_render_uv_dependency() {
    let recipe = Recipe::default();
    let mut mesh = crate::generate_stocking_assets(&recipe).lod0;
    let seeds = seed_mesh(&mesh);
    for v in &mut mesh.vertices {
        v.uv = [f32::NAN; 2];
    }
    for (a, b) in seeds.into_iter().zip(seed_mesh(&mesh)) {
        assert_eq!(a.side, b.side);
        assert_eq!(a.turn.to_bits(), b.turn.to_bits());
        assert_eq!(a.s, b.s);
    }
}

#[test]
fn shared_panel_edges() {
    use std::collections::HashMap;
    for mannequin in reachin_core::BuiltinMannequin::ALL {
        let mut r = Recipe::default();
        r.pose.mannequin = mannequin;
        r.silhouette.cut_type = reachin_core::CutType::Pantyhose;
        r.silhouette.s_end = 1.;
        let body = BodySource::Bundled(mannequin).load().unwrap();
        let g = generate(&r, body.as_ref(), key()).unwrap();
        for level in [Level::Base, Level::Medium, Level::Coarse] {
            let mut vertices = HashMap::new();
            let mut shared = [0; 2];
            let mut signs = [0; 2];
            let mut saddle = Vec::new();
            let mut local = 0;
            for (f, ids) in g
                .faces(level)
                .iter()
                .zip(g.mesh(level).indices.as_chunks::<3>().0)
            {
                let Coverage::Panel(c) = &f.coverage else {
                    continue;
                };
                if c[0].chart.identity().chart_id.starts_with("local-") {
                    local += 1;
                    continue;
                }
                let idx = usize::from(c[0].chart.identity().owner == Owner::SharedCrotch);
                if c[0].chart.identity().chart_id == "saddle" {
                    let [a, b, d] = c.each_ref().map(|a| DVec2::from_array(a.canonical_uv));
                    signs[usize::from((b - a).perp_dot(d - a) > 0.)] += 1;
                    saddle.push([a, b, d]);
                }
                for (&id, addr) in ids.iter().zip(c.iter()) {
                    if let Some(other) =
                        vertices.insert((id, idx, addr.chart.identity().chart_id.clone()), addr)
                    {
                        assert_eq!(other, addr);
                        shared[idx] += 1;
                    }
                }
            }
            let pairs = overlaps(&saddle);
            println!(
                "overlaps {pairs} {mannequin:?} {level:?} shared {shared:?} local {local} signs {signs:?}"
            );
            assert_eq!(pairs, 0);
            assert_eq!(signs[0], 0);
            assert!(signs[1] > 0);
            assert_eq!(local, 0);
            assert!(shared.into_iter().all(|n| n > 0));
            if level == Level::Base {
                continue;
            }
            let transfer = g.transfer(level).unwrap();
            let mut results = [[0; 4]; 2];

            for (i, f) in g.faces(Level::Base).iter().enumerate() {
                let Coverage::Panel(c) = &f.coverage else {
                    continue;
                };
                let idx = usize::from(c[0].chart.identity().owner == Owner::SharedCrotch);
                match transfer.map(i, [0.25, 0.5, 0.25], true) {
                    Ok(d) => results[idx][usize::from(!d.exact)] += 1,
                    Err(FieldError::Outside) => results[idx][2] += 1,
                    Err(FieldError::Ambiguous) => results[idx][3] += 1,
                    Err(e) => panic!("{e:?}"),
                }
            }
            println!("toe/saddle {results:?}");
            assert_eq!(&results[0][2..], &[0, 0]);
            for [exact, approximate, outside, ambiguous] in results {
                assert_eq!(ambiguous, 0);
                assert!(outside <= 5);
                assert!(approximate > 0 && exact > 0);
                assert!(exact + approximate > 6 * (outside + ambiguous));
            }
        }
    }
}

// Positive-area intersections only. Shared vertices and edges may touch.
fn overlaps(tris: &[[DVec2; 3]]) -> usize {
    let separated = |p: [DVec2; 3], q: [DVec2; 3]| {
        (0..3).any(|i| {
            let axis = (p[(i + 1) % 3] - p[i]).perp().normalize();
            let a = p.map(|v| v.dot(axis));
            let b = q.map(|v| v.dot(axis));
            let max = |x: [f64; 3]| x.into_iter().fold(f64::NEG_INFINITY, f64::max);
            let min = |x: [f64; 3]| x.into_iter().fold(f64::INFINITY, f64::min);
            max(a) <= min(b) + 1e-12 || max(b) <= min(a) + 1e-12
        })
    };
    let mut n = 0;
    for (i, &p) in tris.iter().enumerate() {
        for &q in &tris[..i] {
            if !separated(p, q) && !separated(q, p) {
                n += 1;
            }
        }
    }
    n
}
