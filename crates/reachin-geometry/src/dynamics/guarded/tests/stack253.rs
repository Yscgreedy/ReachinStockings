//! #253 same-design, distinct instances, fixed shared relaxed mannequin.
use super::*;
use crate::conformal_clearance::BodySurface;
use reachin_core::{
    product::ProductDocument,
    wardrobe::{Scope, Wardrobe},
};

const AIR: f64 = 0.00005;

fn audit(proxy: &[Face], skin: &BodySurface, pieces: &[(&Envelope, &Envelope)]) -> Report {
    let mut scene = proxy.to_vec();
    for (idx, &(a, b)) in pieces.iter().enumerate() {
        assert_eq!(a.faces(), b.faces());
        let shell = a.certify_linear_report(b).unwrap();
        let h = a.offsets();
        let radius = h.inner_m.max(h.outer_m) + AIR / 2.;
        eprintln!(
            "piece={} shell={} candidates={} certs={}",
            idx + 1,
            a.shell_faces().len(),
            shell.candidates.len(),
            shell.certificates
        );
        for (i, &ids) in a.faces().iter().enumerate() {
            let start = ids.map(|v| a.middle()[v as usize]);
            let end = ids.map(|v| b.middle()[v as usize]);
            assert!(!skin.blocks_triangle_motion(start, end, h.body_gap_m()));
            scene.push(Face {
                id: Id {
                    piece_id: idx as u32 + 1,
                    primitive_id: i as u32,
                },
                physical_vertex_id: ids,
                surface: Surface::Cloth,
                start,
                end,
                hard_m: radius,
                activation_m: 0.0003,
            });
        }
    }
    let report = contact::certify_scene(&scene, true);
    let pairs = report
        .candidates
        .iter()
        .filter(|c| c.class == contact::Class::InterPiece);
    eprintln!(
        "faces={} verdict={:?} candidates={} certs={} pairs={} min_mm={:?} blocker={:?}",
        scene.len(),
        report.verdict,
        report.candidates.len(),
        report.certificates,
        pairs.clone().count(),
        pairs.map(|c| 1000. * c.start.distance_m).reduce(f64::min),
        report
            .candidates
            .iter()
            .find(|c| c.verdict != Verdict::CertifiedClear)
    );
    report
}

#[test]
#[ignore = "full LOD0 scene and skin CCD"]
fn relaxed_left() {
    let r = recipe(BuiltinMannequin::Cc0FemaleGeneric);
    let mut w = Wardrobe::new(
        ProductDocument::from_recipe("stack", r.clone()).unwrap(),
        "inner",
        Scope::Left,
    )
    .unwrap();
    let before = w.to_json_pretty().unwrap();
    let r = w.context().clone().into_recipe().unwrap();
    let (reference, body) = Reference::source(&r, LegSide::Left, Some(&r.pose)).unwrap();
    let proxy = proxy::Proxy::build(&body, 0.003).unwrap();
    eprintln!(
        "body={} repair_mm={}",
        body.tri_count(),
        proxy.max_move_m * 1000.
    );
    let faces = proxy.static_faces(&body, AIR / 2.).unwrap();
    let skin = BodySurface::new(&body);
    let build = |d| {
        reference
            .build(
                &layer().session,
                Policy {
                    air_m: AIR,
                    ..POLICY
                },
                d,
                None,
            )
            .unwrap()
    };
    let inner = build(0.0002);
    let check = |pieces: &[(&Envelope, &Envelope)]| audit(&faces, &skin, pieces).verdict;
    assert_eq!(check(&[(&inner, &inner)]), Verdict::CertifiedClear);
    let original = inner.middle().to_vec();
    let vertices = reference.chart().0.vertices.clone();
    w.copy("inner", "outer").unwrap();
    let pieces = w.inner_to_outer().collect::<Vec<_>>();
    assert_eq!(
        pieces.iter().map(|p| p.id.as_str()).collect::<Vec<_>>(),
        ["inner", "outer"]
    );
    assert!(
        pieces
            .iter()
            .all(|p| p.visible && p.scope == Scope::Left && p.product == pieces[0].product)
    );
    let over = Reference::posed(&r, LegSide::Left, &r.pose).unwrap();
    let (a, _, sa, ia) = reference.chart();
    let (b, _, sb, ib) = over.chart();
    assert_eq!(ia, ib);
    assert_eq!(a.indices, b.indices);
    assert_eq!(
        bytemuck::cast_slice::<_, u8>(&a.vertices),
        bytemuck::cast_slice::<_, u8>(&b.vertices)
    );
    assert_eq!(sa.len(), sb.len());
    for (x, y) in sa.iter().zip(sb) {
        assert_eq!(x.source_triangle, y.source_triangle);
        assert_eq!(x.source_vertices, y.source_vertices);
        assert_eq!(x.barycentric, y.barycentric);
    }
    let trial = |d| {
        over.build(
            &layer().session,
            Policy {
                air_m: AIR,
                ..POLICY
            },
            d,
            None,
        )
        .unwrap()
    };
    // Fixed clearance control from layers_and_unsupported_inputs. Never grow
    // the standoff on failure. Only publish a reference after all checks.
    let mut accepted = trial(0.0005);
    assert!(ordered(&inner, &accepted));
    assert!(!ordered(&accepted, &inner));
    assert_eq!(
        check(&[(&inner, &inner), (&accepted, &accepted)]),
        Verdict::CertifiedClear
    );
    let advance = |current: &mut Envelope, next: Envelope| {
        assert!(ordered(&inner, &next));
        let v = check(&[(&inner, &inner), (current, &next)]);
        if v == Verdict::CertifiedClear {
            *current = next;
        }
        v
    };
    assert_eq!(
        advance(&mut accepted, trial(0.00048)),
        Verdict::CertifiedClear
    );
    let final_report = audit(&faces, &skin, &[(&inner, &inner), (&accepted, &accepted)]);
    assert_eq!(final_report.verdict, Verdict::CertifiedClear);
    ledger(&reference, &inner, &accepted, &final_report);
    let safe = accepted.middle().to_vec();
    assert!(matches!(
        advance(&mut accepted, trial(0.000401)),
        Verdict::PotentialContact { .. }
    ));
    assert_eq!(safe, accepted.middle());

    w.remove("outer").unwrap();
    assert_eq!(before, w.to_json_pretty().unwrap());
    assert_eq!(
        bytemuck::cast_slice::<_, u8>(&vertices),
        bytemuck::cast_slice::<_, u8>(&reference.chart().0.vertices)
    );
    assert_eq!(original, inner.middle());

    if let Some(path) = std::env::var_os("REACHIN_STACK253_LOOKDEV_OUTPUT") {
        lookdev_receipt::write(
            &path,
            &r,
            &body,
            &reference,
            &inner,
            &accepted,
            &final_report,
        )
        .expect("write certified fixture to a new path");
    }
}

mod lookdev_receipt;

// With fixed inner faces the signed support test is affine in barycentric
// coordinates and time. Check all three corners at both endpoints.
fn ordered(inner: &Envelope, over: &Envelope) -> bool {
    inner.faces() == over.faces()
        && inner.faces().iter().all(|&ids| {
            let [a, b, c] = ids.map(|v| inner.middle()[v as usize]);
            let n = (b - a).cross(c - a).normalize();
            ids.iter().all(|&v| {
                let j = v as usize;
                (over.inner()[j] - inner.outer()[j]).dot(n) > 0.
            })
        })
}

// Single-point quadrature per face, binned by source chart centroid.
// Distances are between facing skins, independent of hard CCD radii.
fn ledger(reference: &Reference, inner: &Envelope, outer: &Envelope, report: &Report) {
    let (chart, side, ancestors, ids) = reference.chart();
    assert_eq!(side, LegSide::Left);
    assert_eq!(ancestors.len(), inner.faces().len());
    for (direction, source, target, sign) in [
        (0, inner.outer(), outer.inner(), -1.),
        (1, outer.inner(), inner.outer(), 1.),
    ] {
        let tree = BodySurface::from_indexed(target, inner.faces());
        let mut bins: [Vec<(f64, f64)>; 4] = Default::default();
        let mut regions = Vec::new();
        for (i, &tri) in chart.indices.as_chunks::<3>().0.iter().enumerate() {
            let face = tri.map(|v| ids[v as usize]);
            assert_eq!(face, inner.faces()[i]);
            let s = tri
                .map(|v| chart.vertices[v as usize].s_param)
                .iter()
                .sum::<f32>()
                / 3.;
            assert!(s.is_finite());
            let k = [0.15, 0.25, 0.44].partition_point(|&cut| s >= cut);
            regions.push(k);
            let [a, b, c] = face.map(|v| source[v as usize]);
            let p = (a + b + c) / 3.;
            let (q, n) = tree.closest(p);
            let area = (b - a).cross(c - a).length() * 0.5;
            assert!(
                area > 0. && sign * (p - q).dot(n) > 0.,
                "unknown/reversed sample {direction} {i}"
            );
            bins[k].push((p.distance(q) * 1000., area));
        }
        for (k, mut samples) in bins.into_iter().enumerate() {
            samples.sort_by(|a, b| a.0.total_cmp(&b.0));
            let total = samples.iter().map(|x| x.1).sum::<f64>();
            assert!(total > 0.);
            let gaps = [0.05, 0.5, 0.95, 1.].map(|p| {
                let mut cumulative = 0.;
                samples
                    .iter()
                    .find(|x| {
                        cumulative += x.1;
                        cumulative >= total * p
                    })
                    .unwrap()
                    .0
            });
            let minimum = report
                .candidates
                .iter()
                .filter(|c| {
                    c.class == contact::Class::InterPiece
                        && regions[c.ids[direction].primitive_id as usize] == k
                })
                .map(|c| c.start.distance_m)
                .reduce(f64::min)
                .unwrap();
            assert!((0.0002..0.0006).contains(&minimum));
            eprintln!(
                "Left dir={direction} band={k} faces={} area_cm2={:.4} skin_mm={gaps:.6?} min_middle_mm={:.6}",
                samples.len(),
                total * 1e4,
                minimum * 1000.
            );
        }
    }
}
