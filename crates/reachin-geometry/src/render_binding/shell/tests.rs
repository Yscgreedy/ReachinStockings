use super::*;
mod interior;
use reachin_body::BodySource;
use reachin_core::{
    dynamics::{DynamicConfig, DynamicRegion},
    industrial::IndustrialSpec,
};

fn session(region: DynamicRegion, contact: bool) -> (ShellDynamics, Recipe) {
    let mut recipe = reachin_core::find_preset("sheer_20d_black").unwrap();
    recipe.industrial =
        IndustrialSpec::parse(include_str!("../../../../../docs/tension-v1.json")).unwrap();
    recipe.industrial.tension.as_mut().unwrap().contact = contact;
    recipe.industrial.dynamics = Some(DynamicConfig {
        enabled: true,
        region,
        ..Default::default()
    });
    let body = BodySource::from_recipe(&recipe).unwrap().load().unwrap();
    let sim = ShellDynamics::new(
        &recipe,
        body.as_ref(),
        AssetRef {
            id: "physical-shell".into(),
            revision: 1,
        },
    )
    .unwrap();
    (sim, recipe)
}

#[test]
fn changing_render_budget_cannot_drive_the_solver() {
    for (region, contact) in [(DynamicRegion::Knee, false), (DynamicRegion::Ankle, true)] {
        let (mut sim, recipe) = session(region, contact);
        let body = BodySource::from_recipe(&recipe).unwrap().load().unwrap();
        let baseline = crate::generate_stocking_assets_for_body(&recipe, body.as_ref());
        let mut control = LocalDynamicSolver::new(
            &baseline,
            body.skeleton(),
            &recipe,
            recipe.industrial.dynamics.unwrap(),
        );
        assert_eq!(
            baseline.lod0.indices,
            sim.garment().mesh(Level::Base).indices
        );
        let initial = sim.capture().unwrap().physical().positions.clone();
        assert!(sim.step(f32::NAN).is_err());
        let mut max_motion = 0f32;
        for tick in 0..120 {
            control.step(1. / 60.);
            sim.step(1. / 60.).unwrap();
            let frame = sim.capture().unwrap();
            let state = frame.physical();
            let expected = control.capture_physical_frame(&baseline.lod0).unwrap();
            assert_eq!(state.state_digest_sha256, expected.state_digest_sha256);
            assert_eq!(state.total_substeps, expected.total_substeps);
            assert_eq!(state.free_mask, expected.free_mask);
            assert_eq!(state.slips_m, expected.slips_m);
            assert_eq!(state.strain_metrics, expected.strain_metrics);
            // Start both normal projections from rest. A recycled output
            // would feed prior normals into the zero-area fallback.
            let mut reference = baseline.lod0.clone();
            let gaps = control.write_posed_mesh(&mut reference);
            let order = if tick % 2 == 0 {
                [Level::Coarse, Level::Base, Level::Medium]
            } else {
                [Level::Medium, Level::Coarse, Level::Base]
            };
            for level in order {
                let mut output = frame.render(level);
                assert_eq!(output.level, level);
                assert_eq!(output.fallback, None);
                let rest = sim.garment().mesh(level);
                assert_eq!(output.mesh.indices, rest.indices);
                assert_eq!(output.mesh.vertices.len(), rest.vertices.len());
                if level != Level::Base {
                    assert!(rest.tri_count() < reference.tri_count());
                    assert!(
                        sim.garment()
                            .faces(level)
                            .iter()
                            .any(|f| matches!(f.origin, Origin::Rebuilt(_)))
                    );
                }
                let roots = frame.roots(level).unwrap();
                for (i, v) in output.mesh.vertices.iter().enumerate() {
                    let j = roots.map_or(i, |r| r[i] as usize);
                    let source = reference.vertices[j];
                    assert_eq!(v.position, source.position);
                    assert_eq!(v.normal, source.normal);
                    assert_eq!(v.tangent, source.tangent);
                    assert_eq!(v.uv, rest.vertices[i].uv);
                    assert_eq!(output.gaps_m[i], gaps[j]);
                    assert_eq!(output.strain_metrics[i], expected.strain_metrics[j]);
                    max_motion =
                        max_motion.max(glam::Vec3::from(v.position).distance(initial[j].into()));
                }
                // A consumer may freely mutate its own mesh and channels.
                output.mesh.vertices[0].position = [f32::NAN; 3];
                output.gaps_m.clear();
                output.mesh.indices.clear();
            }
            assert_eq!(
                frame.render(Level::Base).mesh.vertices[0].position,
                state.positions[0]
            );
        }
        eprintln!(
            "{region:?} contact={contact} triangles={:?} max movement={max_motion} m",
            [Level::Base, Level::Medium, Level::Coarse].map(|l| sim.garment.mesh(l).tri_count())
        );
        assert!(max_motion > 0.001);
    }
}

#[test]
fn invalid_roots_reject_the_whole_budget_and_keep_identity_available() {
    let (mut sim, _) = session(DynamicRegion::Knee, false);
    let g = sim.garment();
    let base = g.mesh(Level::Base);
    let mesh = g.mesh(Level::Medium);
    let mut faces = g.faces(Level::Medium).to_vec();
    faces[0].origin = Origin::Retained(u32::MAX);
    assert_eq!(
        bind_roots(base, mesh, &faces),
        Err(Unbound::InvalidTopology)
    );
    faces[0].origin = Origin::Independent;
    assert_eq!(
        bind_roots(base, mesh, &faces),
        Err(Unbound::IndependentGrid)
    );
    let roots = sim.lower.0[0].as_ref().unwrap();
    let tri = mesh.indices.as_chunks::<3>().0[0].map(|i| roots[i as usize]);
    faces[0].origin = Origin::Rebuilt([tri[1], tri[0], tri[2]]);
    assert_eq!(
        bind_roots(base, mesh, &faces),
        Err(Unbound::ConflictingRoot)
    );
    let mut extra = mesh.clone();
    extra.vertices.push(mesh.vertices[0]);
    assert_eq!(
        bind_roots(base, &extra, g.faces(Level::Medium)),
        Err(Unbound::MissingRoot)
    );
    sim.lower.0[0] = Err(Unbound::IndependentGrid);
    let frame = sim.capture().unwrap();
    let output = frame.render(Level::Medium);
    assert_eq!(output.fallback, Some(Unbound::IndependentGrid));
    assert_eq!(output.level, Level::Base);
    assert_eq!(output.mesh.indices, frame.physical().indices);
    assert_eq!(output.gaps_m, frame.physical().gaps_m);
    assert_eq!(frame.render(Level::Coarse).fallback, None);
}
