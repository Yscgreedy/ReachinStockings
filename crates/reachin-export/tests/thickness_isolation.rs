//! Optional physical diagnostics must leave the legacy material and meshes alone.
use reachin_core::{
    CutType, ExportFitBasis, Recipe,
    leg_override::LegSide,
    thickness::{Control, Session, ThicknessProfile},
};
use reachin_export::{StaticBody, generate_static_assets};
use reachin_geometry::envelope::{Policy, Reference};

#[test]
fn diagnostic_does_not_change_legacy_asset_bytes() {
    let mut recipe = Recipe::default();
    recipe.silhouette.cut_type = CutType::KneeHigh;
    recipe.silhouette.open_toe = true;
    recipe.silhouette.s_start = 0.065;
    recipe.silhouette.s_end = 0.48;
    recipe.silhouette.thigh_squish = 0.;
    recipe.export.fit_basis = ExportFitBasis::TargetNeutral;
    recipe.export.optics_v1 = true;
    recipe.export.macro_resolution = 256;
    recipe.export.micro_resolution = 64;
    let before = generate_static_assets(&recipe, StaticBody::Bundled).unwrap();
    let restored = check_static_layers(&recipe);
    let reference = Reference::posed(&recipe, LegSide::Right, &recipe.pose).unwrap();
    let mut session = Session::new(ThicknessProfile::coupons(true)[0].clone(), [1.; 2]).unwrap();
    reference
        .compress(
            &mut session,
            Control::PressurePa(1000.),
            Policy {
                inner_fraction: 0.5,
                air_m: 1e-5,
                buffer_m: 1e-4,
            },
            0.0002,
            None,
        )
        .unwrap();
    let after = generate_static_assets(&restored, StaticBody::Bundled).unwrap();
    assert_eq!(before.pbr, after.pbr);
    assert_eq!(before.lods.len(), after.lods.len());
    for (a, b) in before.lods.iter().zip(&after.lods) {
        assert_eq!(a.mesh().indices, b.mesh().indices);
        assert!(
            bytemuck::cast_slice::<_, u8>(&a.mesh().vertices)
                == bytemuck::cast_slice::<_, u8>(&b.mesh().vertices)
        );
    }
    let (a, b) = (&before.textures, &after.textures);
    for (x, y) in [
        (&a.base_color, &b.base_color),
        (&a.orm, &b.orm),
        (&a.normal, &b.normal),
        (&a.micro_detail_normal, &b.micro_detail_normal),
        (&a.denier_stretch_alpha, &b.denier_stretch_alpha),
        (&a.body_occlusion_mask, &b.body_occlusion_mask),
    ] {
        assert!(x.pixels == y.pixels);
    }
    assert!(a.displacement_u16 == b.displacement_u16);
    assert!(
        before.optical_footprint.unwrap().pixels_rgb == after.optical_footprint.unwrap().pixels_rgb
    );
}

fn check_static_layers(recipe: &Recipe) -> Recipe {
    use reachin_core::{
        product::ProductDocument,
        wardrobe::{Scope, Wardrobe},
    };
    use reachin_geometry::static_layers::{Chart, Domain, Support, solve};
    let product = ProductDocument::from_recipe("coupon", recipe.clone()).unwrap();
    let mut w = Wardrobe::new(product, "base", Scope::Right).unwrap();
    let domains = ["base", "copy"].map(|id| Domain {
        piece_id: id.into(),
        side: LegSide::Right,
        order: usize::from(id == "copy"),
        rows: 0..10,
        support: Support::Solid,
        uv_scale: [1.; 2],
        session: Session::new(ThicknessProfile::coupons(false)[0].clone(), [1.; 2]).unwrap(),
        compression: None,
        inner_fraction: 0.5,
        prior_body_offset_m: 0.,
    });
    let run =
        |w: &Wardrobe, n| solve(w, &[], Chart::Plate, &domains[..n], 0.00005, 0.00005).unwrap();
    let original = run(&w, 1);
    w.copy("base", "copy").unwrap();
    let pair = run(&w, 2);
    assert_eq!(pair.pairs.len(), 1);
    w.set_visible("copy", false).unwrap();
    let hidden = run(&w, 1);
    w.remove("copy").unwrap();
    let restored = run(&w, 1);
    for stack in [pair, hidden, restored] {
        let a = &original.layers[0];
        let b = &stack.layers[0];
        assert_eq!(a.faces, b.faces);
        assert_eq!(a.uv, b.uv);
        assert!(
            a.middle
                .iter()
                .flat_map(|p| p.to_array().map(f64::to_bits))
                .eq(b.middle.iter().flat_map(|p| p.to_array().map(f64::to_bits)))
        );
    }
    let restored = w.context().clone().into_recipe().unwrap();
    assert_eq!(restored, *recipe);
    restored
}
