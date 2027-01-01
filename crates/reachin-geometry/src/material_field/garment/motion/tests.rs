use super::*;
use crate::skin_palette::{palette_mat4s, skin_point};
use glam::Vec3;
use reachin_body::{BodySource, pose::evaluate_pose_blended};
use reachin_core::{CutType, PosePreset, stitch_chart::surface_barycentric};

fn percentile(data: &mut [f64]) -> f64 {
    data.sort_by(f64::total_cmp);
    data[data.len() * 95 / 100]
}

#[test]
fn posed_material_replay() {
    for pantyhose in [false, true] {
        let mut r = Recipe::default();
        r.pose.preset = PosePreset::APose;
        if pantyhose {
            r.silhouette.cut_type = CutType::Pantyhose;
            r.silhouette.s_end = 1.;
        }
        let body = BodySource::Bundled(r.pose.mannequin).load().unwrap();
        let mut to = r.pose.clone();
        to.preset = PosePreset::Seated;
        let g = generate(
            &r,
            body.as_ref(),
            AssetRef {
                id: "motion".into(),
                revision: 1,
            },
        )
        .unwrap();
        let w = [0.25, 0.5, 0.25];
        let base = g.mesh(Level::Base);
        for level in [Level::Medium, Level::Coarse] {
            let target = g.mesh(level);
            let transfer = g.transfer(level).unwrap();
            let mut bindings = Vec::new();
            for (i, f) in g.faces(Level::Base).iter().enumerate() {
                if pantyhose
                    && !matches!(&f.coverage,Coverage::Panel(c) if c[0].chart.identity().owner==Owner::SharedCrotch)
                {
                    continue;
                }
                match transfer.bind_motion(i, w, true) {
                    Ok(binding) => {
                        bindings.push((i, binding, g.lookup(Level::Base, i, w).unwrap()))
                    }
                    Err(FieldError::Outside | FieldError::Ambiguous) => {}
                    Err(e) => panic!("{i}: {e:?}"),
                }
            }
            let mut raw = Vec::new();
            let mut detail = Vec::new();
            let mut angles = Vec::new();
            let mut steps = Vec::new();
            let mut last: Vec<Option<TrackedPoint>> = vec![None; bindings.len()];
            let mut worst_phase = 0f64;
            for frame in 0..=32 {
                let palette =
                    evaluate_pose_blended(body.skeleton(), &r.pose, &to, frame as f32 / 32., 0.);
                let mats = palette_mat4s(&palette);
                let pose = |mesh: &GeneratedMesh| {
                    mesh.vertices
                        .iter()
                        .copied()
                        .map(|mut v| {
                            v.position = skin_point(
                                Vec3::from_array(v.position),
                                &v.joints,
                                &v.weights,
                                &mats,
                            )
                            .to_array();
                            v.uv = [f32::NAN; 2];
                            v
                        })
                        .collect::<Vec<_>>()
                };
                let src = pose(base);
                let dst = pose(target);
                for ((face, binding, material), prev) in bindings.iter().zip(&mut last) {
                    let source = corners(base.indices.as_chunks::<3>().0[*face], &src);
                    let expected = position(source, w);
                    let actual = binding.evaluate(&dst).unwrap();
                    if !binding.target.exact {
                        raw.push(1000. * actual.surface_m.distance(expected));
                        detail.push(1000. * actual.detail_m.distance(expected));
                    }
                    let [u, v] = axes(&g, *face, source, material).unwrap();
                    angles.push(
                        actual
                            .hoop
                            .angle_between(u)
                            .max(actual.axial.angle_between(v))
                            .to_degrees(),
                    );
                    if let Some(prior) = prev {
                        steps.push(
                            actual
                                .hoop
                                .angle_between(prior.hoop)
                                .max(actual.axial.angle_between(prior.axial))
                                .to_degrees(),
                        );
                    }
                    *prev = Some(actual);
                    // Independently invert the posed triangle, then evaluate its
                    // needle/course address. Periodic phase is measured in cycles.
                    let tri = corners(binding.ids, &dst);
                    let bary =
                        surface_barycentric(tri.map(|p| p.to_array()), actual.surface_m.to_array())
                            .unwrap();
                    let sample = g.lookup(level, binding.target.face, bary).unwrap();
                    let d = phase(&sample) - actual.phase;
                    worst_phase = worst_phase.max((d - d.round()).abs().max_element());
                }
            }
            let a = percentile(&mut raw);
            let b = percentile(&mut detail);
            let angle = percentile(&mut angles);
            let step = percentile(&mut steps);
            let flips = steps.iter().filter(|&&x| x >= 90.).count();
            println!(
                "pants {pantyhose} {level:?} mapped {} approx p95 mm {a} -> {b}, direction error p95 {angle}, step p95 {step} max {} flips {flips}, phase {worst_phase:e}",
                bindings.len(),
                steps.last().unwrap()
            );
            assert_eq!(flips, 0);
            assert!(step < 5. && angle < if pantyhose { 15. } else { 5. });
            assert!(b < if pantyhose { 2. } else { 0.25 });
            assert!(worst_phase < 1e-6 && b < a);
        }
    }
}

#[test]
fn rigid_motion_and_invalid_pose() {
    let r = Recipe::default();
    let body = BodySource::Bundled(r.pose.mannequin).load().unwrap();
    let g = generate(
        &r,
        body.as_ref(),
        AssetRef {
            id: "rigid".into(),
            revision: 1,
        },
    )
    .unwrap();
    let transfer = g.transfer(Level::Coarse).unwrap();
    let w = [0.25, 0.5, 0.25];
    let (face, binding) = (0..g.faces(Level::Base).len())
        .find_map(|i| {
            let b = transfer.bind_motion(i, w, true).ok()?;
            (b.local_offset.length() > 0.003).then_some((i, b))
        })
        .unwrap();
    let src = g.mesh(Level::Base);
    let rest = position(
        corners(src.indices.as_chunks::<3>().0[face], &src.vertices),
        w,
    );
    let mesh = g.mesh(Level::Coarse);
    let mut v = mesh.vertices.clone();
    let start = binding.evaluate(&v).unwrap();
    assert!(start.detail_m.distance(rest) < 1e-10);
    let rotate = |p: DVec3| DVec3::new(-p.z, p.x, -p.y);
    for vertex in &mut v {
        let p = DVec3::from(vertex.position.map(f64::from));
        vertex.position = rotate(p).as_vec3().to_array();
    }
    let end = binding.evaluate(&v).unwrap();
    assert!(end.detail_m.distance(rotate(rest)) < 1e-10);
    assert!(end.hoop.distance(rotate(start.hoop)) < 1e-10);
    assert!(end.axial.distance(rotate(start.axial)) < 1e-10);
    assert_eq!(start.phase, end.phase);
    assert_eq!(
        binding.evaluate(&v[..v.len() - 1]).unwrap_err(),
        FieldError::InvalidSource
    );
    for id in binding.ids {
        v[id as usize].position = [0.; 3];
    }
    assert_eq!(
        binding.evaluate(&v).unwrap_err(),
        FieldError::DegenerateSurface
    );
}

#[test]
fn preview_toe_replay() {
    for mannequin in reachin_core::BuiltinMannequin::ALL {
        let mut r = Recipe::default();
        r.pose.mannequin = mannequin;
        if let Some(t) = &mut r.industrial.tension {
            t.contact = false;
        }
        r.pose.preset = PosePreset::APose;
        let body = BodySource::Bundled(mannequin).load().unwrap();
        let mut to = r.pose.clone();
        to.preset = PosePreset::Seated;
        to.heel_arch = 0.6;
        let key = AssetRef {
            id: "toe-replay".into(),
            revision: 1,
        };
        let baseline = generate(&r, body.as_ref(), key.clone()).unwrap();
        let stable = generate_preview(&r, body.as_ref(), key).unwrap();
        for (protected, g) in [(false, &baseline), (true, &stable)] {
            let base = g.mesh(Level::Base);
            for level in [Level::Medium, Level::Coarse] {
                let target = g.mesh(level);
                let transfer = g.transfer(level).unwrap();
                let mut samples = Vec::new();
                let mut total = 0;
                let w = [0.25, 0.5, 0.25];
                for (i, face) in g.faces(Level::Base).iter().enumerate() {
                    if !matches!(&face.coverage,Coverage::Panel(c) if matches!(c[0].chart.identity().owner,Owner::Toe(_)))
                    {
                        continue;
                    }
                    total += 1;
                    if let Ok(hit) = transfer.map(i, w, true) {
                        samples.push((i, hit));
                    }
                }
                let mut distances = Vec::new();
                for frame in 0..=16 {
                    let palette = evaluate_pose_blended(
                        body.skeleton(),
                        &r.pose,
                        &to,
                        frame as f32 / 16.,
                        0.,
                    );
                    let mats = palette_mat4s(&palette);
                    let posed = |mesh: &GeneratedMesh, face: usize, w: [f64; 3]| {
                        let corners = mesh.indices.as_chunks::<3>().0[face].map(|i| {
                            let v = &mesh.vertices[i as usize];
                            skin_point(Vec3::from_array(v.position), &v.joints, &v.weights, &mats)
                                .as_dvec3()
                        });
                        position(corners, w)
                    };
                    for (face, hit) in &samples {
                        distances.push(
                            1000.
                                * posed(base, *face, w).distance(posed(
                                    target,
                                    hit.face,
                                    hit.weights,
                                )),
                        );
                    }
                }
                let p95 = percentile(&mut distances);
                let max = *distances.last().unwrap();
                eprintln!(
                    "{mannequin:?} stable={protected} {level:?} tris={} toe={}/{total} p95={p95:.5} max={max:.5} mm",
                    target.tri_count(),
                    samples.len()
                );
                if protected {
                    assert_eq!(total, samples.len());
                    assert!(samples.iter().all(|(_, h)| h.exact));
                    assert!(max < 1e-6);
                    assert!(target.tri_count() < base.tri_count());
                }
            }
        }
    }
}
