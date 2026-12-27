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
    let after = generate_static_assets(&recipe, StaticBody::Bundled).unwrap();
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
