use reachin_core::{
    Recipe, WeaveType,
    damage::{DamageLayer, Kind, Mark},
    knit_structure::{Boundary, Chart, Pattern},
    leg_override::LegSide,
    product::AssetRef,
    sizing::{Dimensions, Region, RestRegion},
    stitch_chart::{ChartIdentity, CourseEnd, StitchChart},
};

pub fn chart(region: Region) -> StitchChart {
    StitchChart::try_new(
        ChartIdentity {
            piece_id: "stocking".into(),
            side: LegSide::Left,
            chart_id: format!("patch-{region:?}"),
            region,
            mapping_version: 1,
        },
        AssetRef {
            id: "coupon".into(),
            revision: 1,
        },
        RestRegion {
            dimensions: Dimensions {
                region,
                start_mm: 0.,
                length_mm: 24.,
                circumference_mm: 24.,
            },
            needles: 24.try_into().unwrap(),
            courses: 24.try_into().unwrap(),
        },
        CourseEnd::HalfOpen,
    )
    .unwrap()
}

pub fn recipe(region: Region) -> Recipe {
    let mut recipe = reachin_core::presets::find_preset("sheer_20d_black").unwrap();
    recipe.export.macro_resolution = 256;
    recipe.export.micro_resolution = 64;
    recipe.silhouette.s_start = 0.;
    recipe.silhouette.s_end = 1.;
    recipe.silhouette.open_toe = false;
    recipe.textile.reinforced_heel = false;
    recipe.textile.reinforced_toe = false;
    if region == Region::Foot {
        recipe.textile.weave_type = WeaveType::MicroRib;
        recipe.textile.base_color = [0.9; 3];
        recipe.textile.denier = 100.;
    }
    recipe
}

pub fn mark(kind: Kind) -> Mark {
    Mark {
        kind,
        center: [12., 12.],
        angle_deg: 0.,
        length: 16.,
        width: 3.,
        severity: 1.,
        seed: 17,
    }
}

pub fn demo(region: Region) -> DamageLayer {
    let c = chart(region);
    let mut layer = DamageLayer::new(&c);
    match region {
        Region::Calf => {
            layer.marks.push(Mark {
                center: [7., 12.],
                ..mark(Kind::Run)
            });
            layer.marks.push(Mark {
                center: [16., 6.],
                angle_deg: 65.,
                length: 7.,
                width: 1.5,
                ..mark(Kind::Snag)
            });
            let knit = Chart::repeat(Pattern::Jersey, 24, 24, Boundary::Finite).unwrap();
            layer.release(&c, &knit, 20 * 24 + 17, 10, 1., 17).unwrap();
        }
        Region::Knee => layer.marks.push(Mark {
            angle_deg: 55.,
            width: 7.,
            length: 12.,
            ..mark(Kind::Hole)
        }),
        Region::Foot => layer.marks.push(Mark {
            width: 12.,
            severity: 0.9,
            ..mark(Kind::Thinning)
        }),
        _ => unreachable!(),
    }
    layer
}
