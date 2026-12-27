//! Test the production garment fragment, not only the flat compute coupon.
use super::*;
use crate::renderer::tests::render_offscreen_with_format;

fn coverage_probe() -> String {
    let mut source = include_str!("../../shaders/stocking.wgsl").to_owned();
    let mut insert = |marker: &str, code: &str| {
        assert_eq!(source.matches(marker).count(), 1, "{marker}");
        source = source.replace(marker, &format!("{code}\n{marker}"));
    };
    // Keep identical yarn mass, geometry and light, varying coverage on adjacent
    // fragments. Run after the chart derivatives so bins do not perturb LOD.
    insert(
        "let path = mix(strand_mass, 1.0, overlay);",
        r#"
        let bin = u32(in.clip_pos.x) % 4u;
        let duplicate = u32(in.clip_pos.y) % 2u == 1u && (bin == 1u || bin == 2u);
        weave_alpha = array<f32,4>(0.0,0.25,0.5,1.0)[bin];
        var reference_t = 0.0;
        var reference_k = 0.0;
    "#,
    );
    insert(
        "transmittance = mix(transmittance, budget.x + budget.y, filament_weight);",
        r#"
        let unit = filtered_budget(u.groups, fiber_b, n, v_dir, 1.0, tau_view, ndotv_geo, u.pbr_spec.w, filter_data);
        reference_t = 1.0 - weave_alpha + weave_alpha * unit.y;
    "#,
    );
    insert(
        "let f_bundle = filtered_lobe(",
        "reference_k = k_bundle * tension_luster * specular_weight;",
    );
    // Compare the final pre-tonemap composite with the independently weighted
    // per-covered-surface radiance. Ignore lace, cutouts and dense overlays.
    insert(
        "} else if (style == 1u) {",
        r#"
        if (use_bundle && filament_weight == 1.0 && !in_eyelet_lace && weave_type <= 1u) {
            let expected = transmitted_light + inter_refl + veil_scatter
                + direct_yarn * yarn_cover * fold_ao + light_glow
                + weave_alpha * (sss_bleed + spec_total * fold_ao);
            let good = abs(transmittance - reference_t) < 0.00001
                && abs(spec_k - reference_k) < 0.00001
                && abs(budget.x - (1.0-weave_alpha)) < 0.00001
                && abs(dot(budget, vec4<f32>(1.0)) - 1.0) < 0.00001
                && all(abs(expected - lit_composite) < 0.00005 * (1.0 + abs(expected)));
            return vec4<f32>(select(0.0,1.0,good), select(0.0,1.0,spec_k > 0.0001),
                             select(-1.0 - f32(bin), -5.0, duplicate), 1.0);
        }
    "#,
    );
    // Deliberate second multiplication on alternate partial-coverage rows.
    // The negative control must fail the same residual check as the real path.
    let term = "(sss_bleed + spec_total * fold_ao) * surface_cover;";
    assert_eq!(source.matches(term).count(), 1);
    source.replace(
        term,
        "(sss_bleed + spec_total * fold_ao) * surface_cover * select(1.0, weave_alpha, duplicate);",
    )
}

#[test]
fn bundle_fragment_coverage_once() {
    let Some((device, queue)) = request_test_device() else {
        assert!(std::env::var_os("REACHIN_REQUIRE_TEST_GPU").is_none());
        return;
    };
    let mut recipe = find_preset("sheer_20d_black").unwrap();
    recipe.industrial = spec();
    recipe.style.profile = reachin_core::StyleProfile::PhotorealPbr;
    let mut renderer = StockingRenderer::new(Arc::new(Mutex::new(ViewportState::new(recipe))));
    renderer.prepare(&device, &queue);
    renderer.set_bundle_scattering(true);
    renderer.shader = Some(device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("bundle_garment_coverage_probe"),
        source: wgpu::ShaderSource::Wgsl(coverage_probe().into()),
    }));
    for filter in [false, true] {
        renderer.set_bundle_filter(filter);
        let pixels = render_offscreen_with_format(
            &device,
            &queue,
            &mut renderer,
            256,
            wgpu::TextureFormat::Rgba16Float,
        );
        let mut rejected = 0;
        let mut counts = [0; 4];
        let mut lit = [0; 4];
        for pixel in pixels.chunks_exact(8) {
            // Exact binary16 tags -1, -2, -3, -4 distinguish probe fragments.
            let tag = u16::from_le_bytes([pixel[4], pixel[5]]);
            if tag == 0xc500 && pixel[0..2] == [0, 0] {
                rejected += 1;
            }
            if let Some(bin) = [0xbc00, 0xc000, 0xc200, 0xc400]
                .iter()
                .position(|&v| v == tag)
            {
                assert_eq!(
                    pixel[0..2],
                    [0, 0x3c],
                    "coverage bin {bin}, filter={filter}"
                );
                counts[bin] += 1;
                lit[bin] += usize::from(pixel[2..4] == [0, 0x3c]);
            }
        }
        eprintln!(
            "bundle coverage filter={filter} samples={counts:?} lit={lit:?} rejected={rejected}"
        );
        assert!(rejected > 500, "failed to detect duplicate coverage");
        assert!(counts.iter().all(|&n| n > 100));
        assert!(lit.iter().all(|&n| n > 10));
    }
}
