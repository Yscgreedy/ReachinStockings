#[path = "../../examples/damage/sample.rs"]
mod sample;
use reachin_core::{
    damage::{DamageLayer, Kind, MAX_MARKS, Sample},
    knit_structure::{Boundary, Chart, Operation, Pattern},
    leg_override::LegSide,
    sizing::Region,
    stitch_chart::{CourseEnd, IndexFraction, StitchChart},
};
use reachin_textile::baker::{
    BakedOpticsV1, BakedTextureSet, bake_damage_swatch, bake_textile_maps_with_optics_v1,
};
use sample::*;

fn same((a, oa): &(BakedTextureSet, BakedOpticsV1), (b, ob): &(BakedTextureSet, BakedOpticsV1)) {
    assert_eq!(a.base_color.pixels, b.base_color.pixels);
    assert_eq!(a.normal.pixels, b.normal.pixels);
    assert_eq!(a.orm.pixels, b.orm.pixels);
    assert_eq!(a.denier_stretch_alpha.pixels, b.denier_stretch_alpha.pixels);
    assert_eq!(a.body_occlusion_mask.pixels, b.body_occlusion_mask.pixels);
    assert_eq!(a.displacement_u16, b.displacement_u16);
    assert_eq!(a.micro_detail_normal.pixels, b.micro_detail_normal.pixels);
    assert_eq!(
        a.micro_knit_axis.as_ref().map(|i| &i.pixels),
        b.micro_knit_axis.as_ref().map(|i| &i.pixels)
    );
    assert_eq!(oa.pixels_rgb, ob.pixels_rgb);
}

#[test]
fn legacy_and_json_replay() {
    for region in [Region::Calf, Region::Knee, Region::Foot] {
        let c = chart(region);
        let mut r = recipe(region);
        r.textile.damage_runs = 0.42;
        r.textile.damage_seed = 17;
        let bake = |layer: &DamageLayer| {
            bake_damage_swatch(&r, |_| 1.2, &layer.compile(&c).unwrap()).unwrap()
        };
        let baseline = bake_textile_maps_with_optics_v1(&r, |_| 1.2).unwrap();
        same(&baseline, &bake(&DamageLayer::new(&c)));
        let layer = demo(region);
        let replay: DamageLayer =
            serde_json::from_slice(&serde_json::to_vec(&layer).unwrap()).unwrap();
        let damaged = bake(&layer);
        same(&damaged, &bake(&replay));
        let mut changed = 0;
        for (i, (a, b)) in baseline
            .0
            .base_color
            .pixels
            .as_chunks::<4>().0.iter()
            .zip(damaged.0.base_color.pixels.as_chunks::<4>().0)
            .enumerate()
        {
            if b[3] < a[3] {
                changed += 1;
                assert_eq!(damaged.0.denier_stretch_alpha.pixels[4 * i + 3], b[3]);
                assert_eq!(&damaged.1.pixels_rgb[3 * i..3 * i + 3], &[0, 0, b[3]]);
                if region == Region::Knee && b[3] == 0 {
                    assert_eq!(damaged.0.body_occlusion_mask.pixels[4 * i], 0);
                }
            }
        }
        println!("{region:?}: {changed} reduced alpha pixels");
        assert!(changed > 100);
        assert_ne!(baseline.0.normal.pixels, damaged.0.normal.pixels);
        assert_ne!(baseline.0.displacement_u16, damaged.0.displacement_u16);
    }
}

#[test]
fn seam_address_direction_seed_and_binding() {
    let c = chart(Region::Calf);
    let mut l = DamageLayer::new(&c);
    let mut m = mark(Kind::Run);
    m.center[0] = 0.;
    l.marks.push(m);
    let f = l.compile(&c).unwrap();
    let p = c
        .from_indices(
            24,
            0.,
            IndexFraction {
                index: 12,
                fraction: 0.25,
            },
        )
        .unwrap();
    assert_eq!(f.at(&p).unwrap(), f.swatch(0., 12.25 / 24.));
    assert!(f.at(&p).unwrap().opening > 0.99);
    assert_eq!(f.swatch(0., 0.5).rung, 1.);
    assert_eq!(f.swatch(1., 0.5), f.swatch(0., 0.5));
    let mut wrong = p.clone();
    wrong.address.chart.side = LegSide::Right;
    assert!(f.at(&wrong).is_err());
    let mut missing = l.clone();
    missing.rest_pattern.revision += 1;
    assert!(missing.compile(&c).is_err());
    for i in 0..100 {
        let v = i as f64 / 100.;
        assert!((f.swatch(1. - 1e-10, v).opening - f.swatch(1e-10, v).opening).abs() < 1e-6);
    }
    l.marks[0].angle_deg = 90.;
    let rotated = l.compile(&c).unwrap();
    assert_eq!(rotated.swatch(0., 0.7), Sample::default());
    assert!(f.swatch(0., 0.7).opening > 0.);
    l.marks[0].angle_deg = 0.;
    l.marks[0].seed += 1;
    let other = l.compile(&c).unwrap();
    assert!(
        (0..100).any(|i| f.swatch(0.05, i as f64 / 100.) != other.swatch(0.05, i as f64 / 100.))
    );
    for invalid in [f64::NAN, -0.1, 1.01, f64::INFINITY] {
        l.marks[0].severity = invalid;
        assert!(l.compile(&c).is_err());
    }
}

fn terminal_charts() -> [StitchChart; 2] {
    let half_open = chart(Region::Knee);
    let origin = half_open
        .from_indices(
            0,
            0.,
            IndexFraction {
                index: 0,
                fraction: 0.,
            },
        )
        .unwrap();
    let closed = StitchChart::try_new(
        half_open.identity().clone(),
        origin.address.rest_pattern,
        half_open.rest(),
        CourseEnd::Closed,
    )
    .unwrap();
    [half_open, closed]
}

fn terminal_hole(chart: &StitchChart) -> DamageLayer {
    let mut layer = DamageLayer::new(chart);
    layer.marks.push(reachin_core::damage::Mark {
        center: [12., 23.75],
        length: 4.,
        ..mark(Kind::Hole)
    });
    layer
}

#[test]
fn terminal_samples_and_serialized_chart_identity() {
    let [half_open, closed] = terminal_charts();
    let [half_layer, closed_layer] = [terminal_hole(&half_open), terminal_hole(&closed)];
    let h = half_layer.compile(&half_open).unwrap();
    let c = closed_layer.compile(&closed).unwrap();
    let terminal = IndexFraction {
        index: 24,
        fraction: 0.,
    };
    let p = closed.from_indices(12, 0.046875, terminal).unwrap();
    assert!(half_open.from_indices(12, 0.046875, terminal).is_err());
    assert!(h.at(&p).is_err());
    assert!(half_layer.compile(&closed).is_err());
    assert!(closed_layer.compile(&half_open).is_err());

    let u = 128.5 / 256.;
    assert_eq!(c.at(&p).unwrap().opening, 1.);
    assert_eq!(c.swatch(u, 1.), c.at(&p).unwrap());
    assert_eq!(h.swatch(u, 1.), Sample::default());
    assert_eq!(h.swatch(u, 1.0_f64.next_down()).opening, 1.);
    for outside in [1.0_f64.next_up(), -0.25, f64::NAN] {
        assert_eq!(c.swatch(u, outside), Sample::default());
        assert_eq!(h.swatch(u, outside), Sample::default());
    }

    for (layer, chart, other, mode) in [
        (half_layer, &half_open, &closed, "half_open"),
        (closed_layer, &closed, &half_open, "closed"),
    ] {
        let mut json = serde_json::to_value(&layer).unwrap();
        assert_eq!(json["course_end"], mode);
        let replay: DamageLayer = serde_json::from_value(json.clone()).unwrap();
        assert_eq!(replay, layer);
        assert!(replay.compile(chart).is_ok());
        assert!(replay.compile(other).is_err());
        json.as_object_mut().unwrap().remove("course_end");
        assert!(serde_json::from_value::<DamageLayer>(json).is_err());
    }
}

#[test]
fn aligned_upper_cut_row_keeps_damage_for_both_chart_policies() {
    let mut r = recipe(Region::Knee);
    r.textile.weave_type = reachin_core::WeaveType::OpaqueVelvet;
    let dimension = 256;
    let x = dimension / 2;
    let row_y = 1;
    r.silhouette.s_end = 1. - (row_y as f32 + 0.5) / dimension as f32;
    assert_eq!(r.silhouette.coverage_bounds(), [0., r.silhouette.s_end]);
    let base = bake_textile_maps_with_optics_v1(&r, |_| 1.2).unwrap();
    for chart in terminal_charts() {
        same(
            &base,
            &bake_damage_swatch(
                &r,
                |_| 1.2,
                &DamageLayer::new(&chart).compile(&chart).unwrap(),
            )
            .unwrap(),
        );
        let layer = terminal_hole(&chart);
        let (damaged, optics) =
            bake_damage_swatch(&r, |_| 1.2, &layer.compile(&chart).unwrap()).unwrap();
        for y in [row_y, row_y + 1] {
            let i = y * dimension + x;
            assert!(base.0.base_color.pixels[4 * i + 3] > 0);
            assert!(base.0.body_occlusion_mask.pixels[4 * i] > 0);
            assert_eq!(damaged.base_color.pixels[4 * i + 3], 0);
            assert_eq!(damaged.denier_stretch_alpha.pixels[4 * i + 3], 0);
            assert_eq!(damaged.body_occlusion_mask.pixels[4 * i], 0);
            assert_eq!(&optics.pixels_rgb[3 * i..3 * i + 3], &[0; 3]);
        }
        let outside = (row_y - 1) * dimension + x;
        assert_eq!(
            &damaged.base_color.pixels[4 * outside..4 * outside + 4],
            &base.0.base_color.pixels[4 * outside..4 * outside + 4],
        );
        assert_eq!(
            damaged.displacement_u16[outside],
            base.0.displacement_u16[outside]
        );
        assert_eq!(
            &optics.pixels_rgb[3 * outside..3 * outside + 3],
            &base.1.pixels_rgb[3 * outside..3 * outside + 3],
        );
    }
}

#[test]
fn seam_cut_removes_occlusion_and_gathers_both_edges() {
    let c = chart(Region::Knee);
    let mut r = recipe(Region::Knee);
    r.textile.weave_type = reachin_core::WeaveType::OpaqueVelvet;
    let mut l = DamageLayer::new(&c);
    let base = bake_textile_maps_with_optics_v1(&r, |_| 1.2).unwrap().0;
    l.marks.push(reachin_core::damage::Mark {
        center: [0., 12.],
        width: 6.,
        ..mark(Kind::Hole)
    });
    let (cut, _) = bake_damage_swatch(&r, |_| 1.2, &l.compile(&c).unwrap()).unwrap();
    for x in [0, 255] {
        let i = 128 * 256 + x;
        assert!(base.body_occlusion_mask.pixels[4 * i] > 0);
        assert_eq!(cut.body_occlusion_mask.pixels[4 * i], 0);
        assert_eq!(cut.base_color.pixels[4 * i + 3], 0);
        assert!(cut.displacement_u16[i] < base.displacement_u16[i]);
    }
    for x in [32, 223] {
        let i = 128 * 256 + x;
        assert!(cut.displacement_u16[i] > base.displacement_u16[i]);
    }
}

#[test]
fn distinct_channels_and_gather() {
    let c = chart(Region::Knee);
    let sample = |kind, x| {
        let mut l = DamageLayer::new(&c);
        l.marks.push(mark(kind));
        l.compile(&c).unwrap().swatch(x, 0.5)
    };
    assert_eq!(
        sample(Kind::Hole, 0.5),
        Sample {
            opening: 1.,
            material_loss: 1.,
            ..Sample::default()
        }
    );
    assert!(sample(Kind::Hole, 13.5 / 24.).gather > 0.7);
    assert_eq!(
        sample(Kind::Snag, 0.5),
        Sample {
            raised: 1.,
            ..Sample::default()
        }
    );
    assert_eq!(
        sample(Kind::Thinning, 0.5),
        Sample {
            material_loss: 0.8,
            ..Sample::default()
        }
    );
    assert_eq!(sample(Kind::DroppedLoop, 0.5).opening, 1.);
    assert_eq!(sample(Kind::Run, 0.5).rung, 1.);
}

#[test]
fn release_skips_floats_branches_on_tucks_and_stops() {
    let c = chart(Region::Calf);
    let mut k = Chart::repeat(Pattern::Jersey, 24, 24, Boundary::Finite).unwrap();
    k.needles[24].op = Operation::Tuck;
    k.needles[48].op = Operation::Miss;
    let mut l = DamageLayer::new(&c);
    assert!(l.release(&c, &k, 48, 1, 1., 0).is_err());
    assert_eq!(
        l.release(&c, &k, 96, 3, 1., 0).unwrap(),
        vec![(72, 96), (0, 72), (24, 72)]
    );
    assert_eq!(l.marks.len(), 4);
    let f = l.compile(&c).unwrap();
    assert_eq!(f.swatch(0.5 / 24., 2.5 / 24.), Sample::default());
    assert!(f.swatch(0.5 / 24., 3.5 / 24.).opening > 0.9);
    let periodic = Chart::repeat(Pattern::Jersey, 24, 24, Boundary::Periodic).unwrap();
    let mut l = DamageLayer::new(&c);
    assert_eq!(
        l.release(&c, &periodic, 0, MAX_MARKS, 1., 1).unwrap().len(),
        24
    );
    assert_eq!(l.marks.len(), 24);
    l.marks.resize(MAX_MARKS - 1, mark(Kind::Run));
    let before = l.clone();
    assert!(l.release(&c, &periodic, 0, 2, 1., 1).is_err());
    assert_eq!(l, before);
}
