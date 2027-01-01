use reachin_textile::optics::{
    Budget, Filament, Response,
    ordered_wear::{
        ENERGY_TOLERANCE, EnergyBudget, JointCoverage, MAX_ROUND_TRIPS,
        PACKED_ENERGY_TOLERANCE, LayerBudget, Piece, Provenance, Rgb, YarnFace, legacy_single_view,
        sample_single, sample_two,
    },
};

const WHITE: Rgb = [1.; 3];
const BLACK: Rgb = [0.; 3];

#[derive(Clone, Copy)]
struct Face {
    t: Rgb,
    r: Rgb,
    radiance: Option<Rgb>,
}

impl Face {
    fn build(self) -> YarnFace {
        YarnFace::new(self.t, self.r, self.radiance).unwrap()
    }

    fn clear() -> Self {
        face(WHITE, BLACK, BLACK)
    }
}

fn face(t: Rgb, r: Rgb, radiance: Rgb) -> Face {
    Face {
        t,
        r,
        radiance: Some(radiance),
    }
}

#[derive(Clone, Copy)]
struct Specimen {
    hole: f64,
    front: Face,
    back: Face,
}

impl Specimen {
    fn build(self) -> Piece {
        Piece::new(
            self.hole,
            self.front.build(),
            self.back.build(),
            Provenance::Synthetic,
        )
        .unwrap()
    }

    fn at(self, hole: bool) -> Self {
        Self {
            hole: if hole { 1. } else { 0. },
            ..self
        }
    }
}

fn outer() -> Specimen {
    Specimen {
        hole: 0.,
        front: face([0.4, 0.5, 0.6], [0.1, 0.2, 0.3], [0.2, 0.4, 0.8]),
        back: face([0.2, 0.3, 0.4], [0.6, 0.4, 0.25], [0.9, 0.8, 0.7]),
    }
}

fn inner() -> Specimen {
    Specimen {
        hole: 0.,
        front: face([0.1, 0.4, 0.3], [0.8, 0.5, 0.4], [2., 3., 4.]),
        back: face([0.5, 0.1, 0.6], [0.2, 0.7, 0.3], [0.3, 0.8, 0.5]),
    }
}

fn close<const N: usize>(actual: [f64; N], expected: [f64; N], tolerance: f64) -> f64 {
    let max_error = actual
        .into_iter()
        .zip(expected)
        .map(|(a, b)| (a - b).abs())
        .fold(0_f64, f64::max);
    assert!(
        actual.into_iter().all(f64::is_finite)
            && expected.into_iter().all(f64::is_finite)
            && max_error <= tolerance,
        "{actual:?} != {expected:?}; error {max_error}"
    );
    max_error
}

const TERMS: usize = 11;

fn terms<T: Copy + Into<f64>>(budget: &EnergyBudget<T>, k: usize) -> [f64; TERMS] {
    [
        budget.hole.into(),
        budget.yarn_direct[k].into(),
        budget.bounced_transmission[k].into(),
        budget.layers[0].first_reflection[k].into(),
        budget.layers[0].repeated_reflection[k].into(),
        budget.layers[0].loss[k].into(),
        budget.layers[1].first_reflection[k].into(),
        budget.layers[1].repeated_reflection[k].into(),
        budget.layers[1].loss[k].into(),
        budget.untracked[k].into(),
        budget.trapped[k].into(),
    ]
}

/// Independent geometric-series oracle. It never calls the production
/// trace function, accumulates per-path iterates, or uses its joint routine.
fn closed_form(
    outer: Specimen,
    inner: Specimen,
    both_holes: f64,
    extra_trips: u16,
    inward: bool,
    k: usize,
) -> [f64; TERMS] {
    let mut result = [0.; TERMS];
    result[0] = both_holes;
    let cases = [
        (true, false, outer.hole - both_holes),
        (false, true, inner.hole - both_holes),
        (false, false, 1. - outer.hole - inner.hole + both_holes),
    ];
    let near = if inward { 0 } else { 1 };
    let far = 1 - near;
    let n_first = 3 + near * 3;
    let n_loss = n_first + 2;
    let f_first = 3 + far * 3;
    let f_again = f_first + 1;
    let f_loss = f_first + 2;
    let n = i32::from(extra_trips) + 1;
    for (oh, ih, mass) in cases {
        if mass == 0. {
            continue;
        }
        let vacuum = Face::clear();
        let (of, ob) = if oh {
            (vacuum, vacuum)
        } else {
            (outer.front, outer.back)
        };
        let (inf, inb) = if ih {
            (vacuum, vacuum)
        } else {
            (inner.front, inner.back)
        };
        let (a, back, b) = if inward {
            (of, ob, inf)
        } else {
            (inb, inf, ob)
        };
        let absorption = |f: Face| 1. - (f.t[k] + f.r[k]);
        result[n_first] += mass * a.r[k];
        result[n_loss] += mass * absorption(a);
        let ingress = mass * a.t[k];
        let rho = b.r[k] * back.r[k];
        if rho == 1. {
            result[10] += ingress;
            continue;
        }
        // expm1 avoids cancellation when the cavity has a long decay time;
        // ln( rho ) is accurate across the finite range, including near zero.
        let series = if rho == 0. {
            1.
        } else {
            -(f64::from(n) * rho.ln()).exp_m1() / (1. - rho)
        };
        let all = ingress * series;
        let after_first = all - ingress;
        result[1] += ingress * b.t[k];
        result[2] += after_first * b.t[k];
        result[f_first] += ingress * b.r[k] * back.t[k];
        result[f_again] += after_first * b.r[k] * back.t[k];
        result[f_loss] += all * absorption(b);
        result[n_loss] += all * b.r[k] * absorption(back);
        result[9] += ingress * rho.powi(n);
    }
    result
}

#[test]
fn single_piece_identity_and_transparent_opaque_limits() {
    for h in [0., 0.1, 0.2, 0.63, 0.999999, 1.] {
        let a = Specimen { hole: h, ..outer() };
        let skin = [0.8, 0.3, 0.1];
        let light = [1.5, 0.7, 0.2];
        let one = sample_single(a.build(), light, skin).unwrap();
        let expected = |f: Face| std::array::from_fn(|k| h + (1. - h) * f.t[k]);
        close(one.inward.direct_transmission(), expected(a.front), 1e-12);
        close(one.outward.direct_transmission(), expected(a.back), 1e-12);
        close(
            one.inward.total_reflection(),
            a.front.r.map(|r| (1. - h) * r),
            1e-12,
        );
        close(
            one.inward.total_loss(),
            std::array::from_fn(|k| (1. - h) * (1. - a.front.t[k] - a.front.r[k])),
            1e-12,
        );
        close(
            one.radiance.background_direct,
            std::array::from_fn(|k| expected(a.back)[k] * skin[k]),
            1e-12,
        );
        assert_eq!(one.sources, [Some(Provenance::Synthetic), None]);
        assert_eq!(one.inward.layers[1], LayerBudget::<f64>::default());
        assert_eq!(one.inward.untracked, BLACK);
        assert_eq!(one.outward.bounced_transmission, BLACK);
        close(one.inward.channel_sums(), WHITE, 1e-12);
        let absent = inner().at(true);
        for both in [
            sample_two(a.build(), absent.build(), h, 10, light, skin).unwrap(),
            sample_two(absent.build(), a.build(), h, 10, light, skin).unwrap(),
        ] {
            close(both.inward.channel_sums(), WHITE, 1e-12);
            close(both.outward.channel_sums(), WHITE, 1e-12);
            close(both.inward.total_transmission(), expected(a.front), 1e-12);
            close(both.outward.total_transmission(), expected(a.back), 1e-12);
            close(
                both.radiance.combined_first_order.unwrap(),
                one.radiance.combined_first_order.unwrap(),
                1e-12,
            );
        }
    }
    let clear = sample_two(outer().at(true).build(), inner().at(true).build(), 1., 2, WHITE, WHITE)
        .unwrap();
    assert_eq!(clear.inward.hole, 1.);
    assert_eq!(clear.inward.yarn_direct, BLACK);
    assert_eq!(clear.inward.total_reflection(), BLACK);
    assert_eq!(clear.radiance.combined_first_order, Some(WHITE));
    let absorb = Specimen {
        hole: 0.,
        front: face(BLACK, BLACK, BLACK),
        back: face(BLACK, BLACK, BLACK),
    };
    let opaque = sample_two(absorb.build(), inner().build(), 0., 30, WHITE, WHITE).unwrap();
    assert_eq!(opaque.inward.total_transmission(), BLACK);
    assert_eq!(opaque.inward.layers[0].loss, WHITE);
    assert_eq!(opaque.inward.layers[1].loss, BLACK);
    assert_eq!(opaque.radiance.combined_first_order, Some(BLACK));
}

#[test]
fn two_sided_finite_paths_match_closed_form_and_attribute_layers() {
    let a = outer();
    let b = inner();
    for trips in [0, 1, 2, 16, MAX_ROUND_TRIPS] {
        let reference = sample_two(a.build(), b.build(), 0., trips, WHITE, WHITE).unwrap();
        assert_eq!(reference.round_trips, trips);
        for k in 0..3 {
            close(
                terms(&reference.inward, k),
                closed_form(a, b, 0., trips, true, k),
                1e-12,
            );
            close(
                terms(&reference.outward, k),
                closed_form(a, b, 0., trips, false, k),
                1e-12,
            );
        }
    }
    let first = sample_two(a.build(), b.build(), 0., 0, WHITE, WHITE).unwrap();
    let longer = sample_two(a.build(), b.build(), 0., 3, WHITE, WHITE).unwrap();
    // Independent manually evaluated channel 0: entering .4, far r=.8,
    // returning outer t=.2/r=.6, so first return .064 and residual .192.
    close(
        terms(&first.inward, 0),
        [0., 0.04, 0., 0.1, 0., 0.564, 0.064, 0., 0.04, 0.192, 0.],
        1e-12,
    );
    assert!(longer.inward.layers[1].repeated_reflection[0] > 0.);
    assert!(longer.inward.untracked[0] < first.inward.untracked[0]);
    assert_eq!(longer.radiance, first.radiance);
}

#[test]
fn ordering_changes_reflection_not_pure_absorption_direct_product() {
    let a = Specimen {
        hole: 0.25,
        front: face([0.3, 0.8, 0.1], BLACK, BLACK),
        back: face([0.4, 0.7, 0.2], BLACK, BLACK),
    };
    let b = Specimen {
        hole: 0.45,
        front: face([0.9, 0.1, 0.6], BLACK, BLACK),
        back: face([0.6, 0.2, 0.5], BLACK, BLACK),
    };
    let ab = sample_two(a.build(), b.build(), 0.1, 16, WHITE, WHITE).unwrap();
    let ba = sample_two(b.build(), a.build(), 0.1, 16, WHITE, WHITE).unwrap();
    close(ab.inward.direct_transmission(), ba.inward.direct_transmission(), 1e-12);
    close(ab.outward.direct_transmission(), ba.outward.direct_transmission(), 1e-12);
    assert_eq!(ab.inward.total_reflection(), BLACK);
    assert_eq!(ba.inward.total_reflection(), BLACK);
    assert_eq!(ab.inward.untracked, BLACK);

    let ab = sample_two(outer().build(), inner().build(), 0., 8, WHITE, WHITE).unwrap();
    let ba = sample_two(inner().build(), outer().build(), 0., 8, WHITE, WHITE).unwrap();
    close(ab.inward.direct_transmission(), ba.inward.direct_transmission(), 1e-12);
    assert!((ab.inward.total_reflection()[0] - ba.inward.total_reflection()[0]).abs() > 0.1);
    assert!((ab.radiance.combined_first_order.unwrap()[0]
        - ba.radiance.combined_first_order.unwrap()[0])
        .abs()
        > 0.1);
}

#[test]
fn joint_holes_are_not_independent_filtered_products() {
    let a = Specimen { hole: 0.5, ..outer() };
    let b = Specimen { hole: 0.5, ..inner() };
    // Flat checkerboard or a cylindrical ring lattice with equal arc
    // samples. The latter wraps periodic U at the seam. No ray-tracing
    // or real cylindrical BSDF is implied by these common masks.
    for cylinder in [false, true] {
        for (phase, j) in [(0, 0.5), (1, 0.0), (2, 0.25)] {
            let mixed = sample_two(a.build(), b.build(), j, 3, WHITE, WHITE).unwrap();
            let mut summed = [[0.; TERMS]; 3];
            let mut counted = 0.;
            for v in 0..8 {
                for u in 0..16 {
                    let h0 = if cylinder { u % 4 < 2 } else { u % 2 == 0 };
                    let h1 = match (cylinder, phase) {
                        (_, 2) => v % 2 == 0,
                        (true, _) => (u + 2 * phase) % 16 % 4 < 2,
                        (false, _) => (u + phase) % 2 == 0,
                    };
                    let h = if h0 && h1 { 1. } else { 0. };
                    counted += h / 128.;
                    let ray = sample_two(a.at(h0).build(), b.at(h1).build(), h, 3, WHITE, WHITE)
                        .unwrap();
                    for (k, row) in summed.iter_mut().enumerate() {
                        let v = terms(&ray.inward, k);
                        for c in 0..TERMS {
                            row[c] += v[c] / 128.;
                        }
                    }
                }
            }
            assert_eq!(counted, j);
            assert_eq!(mixed.inward.hole, j);
            for (k, row) in summed.into_iter().enumerate() {
                close(terms(&mixed.inward, k), row, 1e-12);
            }
        }
    }
    let aligned = sample_two(a.build(), b.build(), 0.5, 0, WHITE, WHITE).unwrap();
    let shifted = sample_two(a.build(), b.build(), 0., 0, WHITE, WHITE).unwrap();
    let independent = sample_two(a.build(), b.build(), 0.25, 0, WHITE, WHITE).unwrap();
    assert_eq!(aligned.joint.both_yarn, 0.5);
    assert_eq!(shifted.joint.both_yarn, 0.);
    assert_eq!(independent.joint.both_yarn, 0.25);
    assert!(aligned.inward.direct_transmission()[0] > independent.inward.direct_transmission()[0]);
    assert!(independent.inward.direct_transmission()[0] > shifted.inward.direct_transmission()[0]);
}

#[test]
fn singular_closed_cavities_and_finite_untracked_paths_are_distinct() {
    let a = Specimen {
        hole: 0.,
        front: face([0.5; 3], [0.2; 3], [0.2; 3]),
        back: face(BLACK, WHITE, BLACK),
    };
    let b = Specimen {
        hole: 0.,
        front: face(BLACK, WHITE, BLACK),
        back: face([0.3; 3], [0.4; 3], [0.4; 3]),
    };
    let trap = sample_two(a.build(), b.build(), 0., 20, WHITE, WHITE).unwrap();
    assert_eq!(trap.inward.singular, [true; 3]);
    assert_eq!(trap.outward.singular, [true; 3]);
    assert_eq!(trap.inward.trapped, [0.5; 3]);
    assert_eq!(trap.outward.trapped, [0.3; 3]);
    assert_eq!(trap.inward.untracked, BLACK);
    assert_eq!(trap.inward.total_transmission(), BLACK);
    let near_a = Specimen {
        back: face([2e-10; 3], [1. - 3e-10; 3], BLACK),
        ..a
    };
    let near_b = Specimen {
        front: face([1e-10; 3], [1. - 2e-10; 3], BLACK),
        ..b
    };
    let almost = sample_two(near_a.build(), near_b.build(), 0., 64, WHITE, WHITE).unwrap();
    assert_eq!(almost.inward.singular, [false; 3]);
    assert_eq!(almost.inward.trapped, BLACK);
    assert!(almost.inward.untracked[0] > 0.49);
    for k in 0..3 {
        close(
            terms(&almost.inward, k),
            closed_form(near_a, near_b, 0., 64, true, k),
            1e-12,
        );
    }
}

#[test]
fn radiance_is_not_energy_and_unknown_is_not_zero() {
    let a = outer();
    let b = inner();
    let light = [2., 3., 4.];
    let skin = [0.7, 0.8, 0.9];
    let out = sample_two(a.build(), b.build(), 0., 8, light, skin).unwrap();
    close(
        out.radiance.outer_reflection.unwrap(),
        std::array::from_fn(|k| a.front.radiance.unwrap()[k] * light[k]),
        1e-12,
    );
    close(
        out.radiance.inner_reflection.unwrap(),
        std::array::from_fn(|k| a.front.t[k] * b.front.radiance.unwrap()[k] * a.back.t[k] * light[k]),
        1e-12,
    );
    close(
        out.radiance.background_direct,
        std::array::from_fn(|k| b.back.t[k] * a.back.t[k] * skin[k]),
        1e-12,
    );
    assert!(out.radiance.inner_reflection.unwrap()[2] > 1.);
    let missing = Specimen {
        front: Face { radiance: None, ..b.front },
        ..b
    };
    let unknown = sample_two(a.build(), missing.build(), 0., 8, light, skin).unwrap();
    assert_eq!(unknown.radiance.inner_reflection, None);
    assert_eq!(unknown.radiance.combined_first_order, None);
    assert_eq!(unknown.inward, out.inward);
    assert_eq!(unknown.outward, out.outward);
    let opaque = Specimen {
        front: face(BLACK, BLACK, BLACK),
        back: face(BLACK, BLACK, BLACK),
        ..a
    };
    let hidden = sample_two(opaque.build(), missing.build(), 0., 9, light, skin).unwrap();
    assert_eq!(hidden.radiance.inner_reflection, Some(BLACK));
    assert_eq!(hidden.radiance.combined_first_order, Some(BLACK));
}

#[test]
fn positive_attenuation_cannot_underflow_missing_or_large_radiance_to_black() {
    let tiny = [1e-200; 3];
    let outer = Specimen {
        hole: 0.,
        front: face(tiny, BLACK, BLACK),
        back: face(tiny, BLACK, BLACK),
    };
    let inner = Specimen {
        hole: 0.,
        front: face([0.5; 3], [0.2; 3], [1e300; 3]),
        back: face(tiny, BLACK, BLACK),
    };
    let light = [1e300; 3];
    let skin = [1e300; 3];
    // The energy-only outward transmission is too tiny to represent,
    // but the complete products with the large radiance sources are not.
    let known = sample_two(outer.build(), inner.build(), 0., 0, light, skin).unwrap();
    assert_eq!(known.outward.direct_transmission(), BLACK);
    for k in 0..3 {
        assert!((known.radiance.inner_reflection.unwrap()[k] / 1e200 - 1.).abs() < 1e-14);
        assert!((known.radiance.background_direct[k] / 1e-100 - 1.).abs() < 1e-14);
    }
    close(known.inward.channel_sums(), WHITE, ENERGY_TOLERANCE);
    close(known.outward.channel_sums(), WHITE, ENERGY_TOLERANCE);
    let missing = Specimen {
        front: Face { radiance: None, ..inner.front },
        ..inner
    };
    let unknown = sample_two(outer.build(), missing.build(), 0., 0, light, skin).unwrap();
    assert_eq!(unknown.radiance.inner_reflection, None);
    assert_eq!(unknown.radiance.combined_first_order, None);
    assert_eq!(unknown.radiance.background_direct, known.radiance.background_direct);
    // An actual zero factor blocks it, unlike a rounded tiny product.
    let blocked = Specimen {
        front: face(BLACK, BLACK, BLACK),
        ..outer
    };
    let blocked = sample_two(blocked.build(), missing.build(), 0., 0, light, BLACK).unwrap();
    assert_eq!(blocked.radiance.inner_reflection, Some(BLACK));
    assert_eq!(blocked.radiance.combined_first_order, Some(BLACK));

    let unit_radiance = Specimen {
        front: face([0.5; 3], [0.2; 3], WHITE),
        ..inner
    };
    // A mathematically positive final result too small to represent is
    // reported, not substituted by black (both reflection and background).
    assert!(sample_two(outer.build(), unit_radiance.build(), 0., 0, WHITE, BLACK).is_err());
    assert!(sample_two(outer.build(), unit_radiance.build(), 0., 0, BLACK, WHITE).is_err());

    let subnormal = f64::from_bits(1);
    let fine = Specimen {
        front: face([subnormal; 3], BLACK, BLACK),
        back: Face::clear(),
        ..outer
    };
    let unit = sample_two(fine.build(), unit_radiance.build(), 0., 0, WHITE, BLACK).unwrap();
    assert_eq!(unit.radiance.inner_reflection, Some([subnormal; 3]));
    let bright = sample_two(fine.build(), unit_radiance.build(), 0., 0, light, BLACK).unwrap();
    for value in bright.radiance.inner_reflection.unwrap() {
        assert!((value / (subnormal * 1e300) - 1.).abs() < 1e-14);
    }
}

#[test]
fn rejects_invalid_budgets_joint_coverage_illumination_and_limits() {
    for (t, r) in [
        ([0.8; 3], [0.3; 3]),
        ([1e-30; 3], WHITE),
        (WHITE, [1e-30; 3]),
        ([f64::NAN; 3], BLACK),
        (BLACK, [-0.1; 3]),
        ([f64::INFINITY; 3], BLACK),
    ] {
        assert!(YarnFace::new(t, r, None).is_err());
    }
    assert!(YarnFace::new(WHITE, BLACK, Some([f64::INFINITY; 3])).is_err());
    assert!(Piece::new(-0.1, outer().front.build(), outer().back.build(), Provenance::Synthetic).is_err());
    for (a, b, both) in [(0.5, 0.5, -0.1), (0.5, 0.5, 0.51), (0.8, 0.8, 0.2), (1., 0.1, 0.)] {
        assert!(JointCoverage::new(a, b, both).is_err());
    }
    assert!(JointCoverage::new(f64::NAN, 0., 0.).is_err());
    assert!(sample_two(outer().build(), inner().build(), 0., MAX_ROUND_TRIPS + 1, WHITE, WHITE).is_err());
    assert!(sample_two(outer().build(), inner().build(), 0., 0, [f64::NAN; 3], WHITE).is_err());
    assert!(sample_two(outer().build(), inner().build(), 0., 0, WHITE, [-1.; 3]).is_err());
    let huge = Specimen {
        front: face(BLACK, BLACK, [f64::MAX; 3]),
        ..outer()
    };
    assert!(sample_single(huge.build(), [2.; 3], WHITE).is_err());
    let mut bad_receipt = sample_single(outer().build(), WHITE, WHITE).unwrap().inward;
    bad_receipt.hole = 2.;
    assert!(bad_receipt.packed().is_err());
}

#[test]
fn legacy_single_receipt_preserves_residual_and_direction_without_inverting_opacity() {
    let m = Filament::from_v1([121, 66, 0], 1.54, 0.35, 0.048, Some(0.)).unwrap();
    let sample = m.sample([0.6, 0., 0.8], [0., 0., 1.]).unwrap();
    let view = legacy_single_view(sample).unwrap();
    assert_eq!(view.hole, f64::from(sample.view.hole));
    assert_eq!(view.yarn, f64::from(sample.view.yarn));
    assert_eq!(view.reflected, f64::from(sample.view.reflected));
    assert_eq!(view.residual, f64::from(sample.view.residual));
    assert_eq!(view.directional, sample.directional.map(f64::from));
    // A test-only front numerical replay: the independently authored back
    // is arbitrary. This is not an adapter claiming physical two-sided
    // coefficients. The legacy residual is only a numerical sink here.
    let covered = 1. - view.hole;
    let front = YarnFace::new(
        [view.yarn / covered; 3],
        [view.reflected / covered; 3],
        view.directional.map(|directional| [directional / covered; 3]),
    )
    .unwrap();
    let fixture = Piece::new(view.hole, front, outer().back.build(), Provenance::Synthetic).unwrap();
    let replay = sample_single(fixture, WHITE, BLACK).unwrap();
    close(replay.inward.yarn_direct, [view.yarn; 3], PACKED_ENERGY_TOLERANCE);
    close(replay.inward.total_reflection(), [view.reflected; 3], PACKED_ENERGY_TOLERANCE);
    close(replay.inward.total_loss(), [view.residual; 3], PACKED_ENERGY_TOLERANCE);
    close(
        replay.radiance.outer_reflection.unwrap(),
        [view.directional.unwrap(); 3],
        PACKED_ENERGY_TOLERANCE,
    );
    assert!(Filament::from_v1([0, 0, 255], 1.54, 0.35, 0.048, None).is_none());
    let absent_direction = legacy_single_view(Response { directional: None, ..sample }).unwrap();
    assert_eq!(absent_direction.directional, None);
    assert!(legacy_single_view(Response { directional: Some(f32::NAN), ..sample }).is_err());
    assert!(legacy_single_view(Response {
        view: Budget { hole: 0.5, yarn: 0.5, reflected: 0.5, residual: 0. },
        directional: None,
    }).is_err());
}

struct Rng(u64);

impl Rng {
    fn unit(&mut self) -> f64 {
        self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        (self.0 >> 11) as f64 / 9007199254740992.
    }

    fn face(&mut self) -> Face {
        let t: Rgb = std::array::from_fn(|_| self.unit());
        let r = std::array::from_fn(|k| (1. - t[k]) * self.unit());
        let radiance = std::array::from_fn(|_| 4. * self.unit());
        face(t, r, radiance)
    }

    fn specimen(&mut self) -> Specimen {
        Specimen {
            hole: self.unit(),
            front: self.face(),
            back: self.face(),
        }
    }
}

#[test]
fn ten_thousand_legal_joint_rgb_partitions_match_closed_form_and_pack() {
    let mut rng = Rng(0x0020_4163_0062);
    let (mut closure_error, mut packed_error, mut oracle_error) = (0_f64, 0_f64, 0_f64);
    for i in 0..10_000 {
        let a = rng.specimen();
        let b = rng.specimen();
        let smaller = a.hole.min(b.hole);
        let lower = (smaller - (1. - a.hole.max(b.hole))).max(0.);
        let joint = lower + (smaller - lower) * rng.unit();
        let trips = [0, 1, 2, 3, 8, 16, 64][i % 7];
        let sample = sample_two(a.build(), b.build(), joint, trips, WHITE, WHITE).unwrap();
        for (inward, budget) in [(true, sample.inward), (false, sample.outward)] {
            closure_error = closure_error.max(close(budget.channel_sums(), WHITE, ENERGY_TOLERANCE));
            let packed = budget.packed().unwrap();
            packed_error = packed_error.max(close(packed.channel_sums(), WHITE, PACKED_ENERGY_TOLERANCE));
            for k in 0..3 {
                let actual = terms(&budget, k);
                assert!(actual.iter().all(|v| v.is_finite() && *v >= 0. && *v <= 1. + ENERGY_TOLERANCE));
                oracle_error = oracle_error.max(close(actual, closed_form(a, b, joint, trips, inward, k), ENERGY_TOLERANCE));
                let actual_f32: f32 = terms(&packed, k).into_iter().map(|v| v as f32).sum();
                packed_error = packed_error.max((f64::from(actual_f32) - 1.).abs());
                assert!(packed_error <= PACKED_ENERGY_TOLERANCE);
            }
        }
    }
    println!("ORDERED_WEAR_204 10000 budgets: closure {closure_error:e}, f32 {packed_error:e}, closed form {oracle_error:e}");
}
