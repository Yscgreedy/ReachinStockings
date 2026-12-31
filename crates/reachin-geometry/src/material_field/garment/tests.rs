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
        println!("{level:?} [exact, approximate, outside, ambiguous] {counts:?}");
        assert!(counts[0] > 0 && counts[1] > 0 && counts[2] > 0);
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
