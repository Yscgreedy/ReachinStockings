use reachin_core::{
    WeaveType,
    fabric::{Construction, Fabric, FabricUse, Fiber, Role, Source, Strand, Yarn},
    industrial::{Covering, IndustrialSpec},
    mass_ledger::{
        Area, AreaBasis, AreaUnit, CLOSURE_RELATIVE_TOLERANCE, CountBasis, FeedInput,
        LEDGER_VERSION, LedgerInput, Length, LengthBasis, LengthUnit, Losses,
        MassBoundary, Ratio, StrandInput, StrandKind, evaluate,
    },
    yarn_count::{Basis, PlyInput, PlySpec, System, YarnCount},
};

fn count(value: f64, system: System) -> YarnCount {
    YarnCount::new(value, system).unwrap()
}

fn strand(material: &str, count: YarnCount) -> Strand {
    Strand {
        source: Source::Nominal,
        count,
        construction: Construction::Spun { staple_length_mm: None },
        fibers: vec![Fiber { material: material.into(), mass_fraction: 1., density: None }],
    }
}

fn feed(role: Role, covering: Covering, strands: Vec<Strand>) -> FabricUse {
    FabricUse { role, yarn: Yarn { covering, strands } }
}

fn fabric(uses: Vec<FabricUse>) -> Fabric {
    Fabric::try_from(uses).unwrap()
}

fn length(value: f64, unit: LengthUnit) -> Length {
    Length { value, unit, source: Source::Nominal }
}

fn ratio(value: f64) -> Ratio {
    Ratio { value, source: Source::Nominal }
}

fn area(value: f64, unit: AreaUnit) -> Area {
    Area { value, unit, basis: AreaBasis::RelaxedMaterial, source: Source::Nominal }
}

fn supplied(length: LengthBasis, loss: Option<f64>) -> StrandInput {
    StrandInput::Active {
        boundary: MassBoundary::Supplied, count: CountBasis::AuthoredFinished, length,
        losses: Losses { plying: None, processing: loss.map(ratio) },
    }
}

fn plain(boundary: MassBoundary, count: CountBasis, m: Option<f64>, losses: Losses) -> StrandInput {
    StrandInput::Active {
        boundary, count, length: LengthBasis::Plain { effective: m.map(|v| length(v, LengthUnit::M)) },
        losses,
    }
}

fn feed_input(role: Role, covering: Covering, strands: Vec<StrandInput>) -> FeedInput {
    FeedInput { role, covering, strands }
}

fn input(area: Option<Area>, feeds: Vec<FeedInput>) -> LedgerInput {
    LedgerInput { version: LEDGER_VERSION, area, feeds }
}

fn one(count: YarnCount) -> Fabric {
    fabric(vec![feed(Role::Ground, Covering::Plain, vec![strand("unidentified", count)])])
}

fn one_input(area: Option<Area>, strand: StrandInput) -> LedgerInput {
    input(area, vec![feed_input(Role::Ground, Covering::Plain, vec![strand])])
}

fn close(actual: Option<f64>, expected: f64) {
    let actual = actual.unwrap();
    assert!(actual.is_finite());
    if expected == 0. {
        assert_eq!(actual, 0.);
    } else {
        assert!((actual / expected - 1.).abs() <= CLOSURE_RELATIVE_TOLERANCE, "{actual} vs {expected}");
    }
}

#[test]
fn thick_sample_gsm_is_not_clamped_and_legacy_visual_estimate_is_unchanged() {
    let f = fabric(vec![
        feed(Role::Ground, Covering::Plain, vec![strand("cotton", count(40., System::Tex))]),
        feed(Role::Pile, Covering::Plain, vec![strand("wool", count(20., System::Tex))]),
    ]);
    let spec = input(Some(area(100., AreaUnit::Cm2)), vec![
        feed_input(Role::Ground, Covering::Plain, vec![supplied(
            LengthBasis::Plain { effective: Some(length(100., LengthUnit::M)) }, Some(0.),
        )]),
        feed_input(Role::Pile, Covering::Plain, vec![supplied(
            LengthBasis::Plain { effective: Some(length(80_000., LengthUnit::Mm)) }, Some(0.),
        )]),
    ]);
    let ledger = evaluate(&f, &spec).unwrap();
    close(ledger.area_m2, 0.01);
    close(ledger.feeds[0].mass.retained_g, 4.);
    close(ledger.feeds[1].mass.retained_g, 1.6);
    close(ledger.mass.supplied_g, 5.6);
    close(ledger.mass.retained_g, 5.6);
    close(ledger.mass.plying_loss_g, 0.);
    close(ledger.mass.processing_loss_g, 0.);
    close(ledger.retained_gsm, 560.);
    assert!(ledger.retained_gsm.unwrap() > 280.);
    assert!(ledger.missing_inputs.is_empty());
    assert!(ledger.max_closure_relative_error.unwrap() <= 1e-9);

    let mut old = IndustrialSpec::for_weave_default(WeaveType::MicroRib);
    old.loop_length_mm = 5.;
    old.wales_per_cm = 100.;
    old.courses_per_cm = 100.;
    assert!((old.areal_density_gsm() - 280.).abs() < 0.001);
    let restored: LedgerInput = serde_json::from_str(&serde_json::to_string(&spec).unwrap()).unwrap();
    assert_eq!(restored, spec);
    assert_eq!(evaluate(&f, &restored).unwrap(), ledger);
}

#[test]
fn core_draft_cover_feed_and_separate_plating_are_not_one_yarn_length() {
    let f = fabric(vec![
        feed(Role::Ground, Covering::SCY, vec![
            strand("PU", count(18., System::D)), strand("PA", count(15., System::D)),
        ]),
        feed(Role::Plating, Covering::Plain, vec![strand("PU", count(22., System::Dtex))]),
    ]);
    let spec = input(Some(area(10_000., AreaUnit::Mm2)), vec![
        feed_input(Role::Ground, Covering::SCY, vec![
            supplied(LengthBasis::CoreDrafted {
                drafted_length: Some(length(300., LengthUnit::M)), draft: Some(ratio(3.)),
            }, Some(0.1)),
            supplied(LengthBasis::CoverFeed { feed: Some(length(240., LengthUnit::M)) }, Some(0.05)),
        ]),
        feed_input(Role::Plating, Covering::Plain, vec![supplied(
            LengthBasis::Plain { effective: Some(length(100., LengthUnit::M)) }, Some(0.),
        )]),
    ]);
    let ledger = evaluate(&f, &spec).unwrap();
    let rows = &ledger.feeds[0].strands;
    assert_eq!(rows[0].kind, StrandKind::Core);
    assert_eq!(rows[1].kind, StrandKind::ScyCover);
    close(rows[0].effective_length_m, 100.);
    close(rows[1].effective_length_m, 240.);
    close(rows[0].effective_tex, 2.);
    close(rows[0].mass.supplied_g, 0.2);
    close(rows[1].mass.supplied_g, 0.4);
    close(rows[0].mass.processing_loss_g, 0.02);
    close(rows[1].mass.processing_loss_g, 0.02);
    close(ledger.feeds[1].mass.supplied_g, 0.22);
    assert_eq!(ledger.feeds[1].role, Role::Plating);
    close(ledger.mass.supplied_g, 0.82);
    close(ledger.mass.retained_g, 0.78);
    close(ledger.mass.processing_loss_g, 0.04);
    close(ledger.retained_gsm, 78.);
    assert!(ledger.missing_inputs.is_empty());
}

#[test]
fn dcy_and_acy_cover_receipts_keep_inner_outer_and_air_feed_roles() {
    for covering in [Covering::DCY, Covering::ACY] {
        let mut strands = vec![
            strand("PU", count(20., System::D)),
            strand("PA", count(10., System::Dtex)),
        ];
        let mut lengths = vec![
            supplied(LengthBasis::CoreEffective { effective: Some(length(100., LengthUnit::Cm)) }, Some(0.)),
            supplied(LengthBasis::CoverFeed { feed: Some(length(200., LengthUnit::Cm)) }, Some(0.)),
        ];
        if covering == Covering::DCY {
            strands.push(strand("PET", count(5., System::Tex)));
            lengths.push(supplied(LengthBasis::CoverFeed { feed: Some(length(3000., LengthUnit::Mm)) }, Some(0.)));
        }
        let f = fabric(vec![feed(Role::Ground, covering, strands)]);
        let receipt = evaluate(&f, &input(Some(area(1., AreaUnit::M2)),
            vec![feed_input(Role::Ground, covering, lengths)])).unwrap();
        let kinds: Vec<_> = receipt.feeds[0].strands.iter().map(|row| row.kind).collect();
        let core_and_first = (20. / 9.) / 1000. + 2. / 1000.;
        if covering == Covering::DCY {
            assert_eq!(kinds, [StrandKind::Core, StrandKind::DcyInnerCover, StrandKind::DcyOuterCover]);
            close(receipt.mass.retained_g, core_and_first + 5. * 3. / 1000.);
        } else {
            assert_eq!(kinds, [StrandKind::Core, StrandKind::AcyCover]);
            close(receipt.mass.retained_g, core_and_first);
        }
        assert!(receipt.missing_inputs.is_empty());
    }
}

#[test]
fn equal_ply_count_once_and_sequential_loss_stages_in_both_directions() {
    let c = count(30., System::NeCotton);
    let f = one(c);
    let ply = PlySpec::try_from(PlyInput { count: c, basis: Basis::Single, plies: 2, contraction: Some(0.05) }).unwrap();
    let source = CountBasis::EqualPly { specification: ply, source: Source::Nominal };
    let losses = Losses { plying: Some(ratio(0.1)), processing: Some(ratio(0.2)) };
    let seq = evaluate(&f, &one_input(Some(area(100., AreaUnit::Cm2)),
        plain(MassBoundary::Supplied, source, Some(100.), losses))).unwrap();
    let finished_tex = 2. * 19.68470824827452 / 0.95;
    let gross = finished_tex / 10.;
    let row = &seq.feeds[0].strands[0];
    assert!(row.modeled_plying);
    close(row.effective_tex, finished_tex);
    close(seq.mass.supplied_g, gross);
    close(seq.mass.plying_loss_g, gross * 0.1);
    close(seq.mass.after_plying_g, gross * 0.9);
    close(seq.mass.processing_loss_g, gross * 0.9 * 0.2);
    close(seq.mass.retained_g, gross * 0.9 * 0.8);
    close(seq.retained_gsm, gross * 72.);
    assert!(seq.missing_inputs.is_empty());

    // A separately authored finished count is valid on a retained boundary.
    // Missing contraction is not needed to resolve that count.
    let finished = count(40., System::Tex);
    let f = one(finished);
    let ply = PlySpec::try_from(PlyInput { count: finished, basis: Basis::Finished, plies: 2, contraction: None }).unwrap();
    let source = CountBasis::EqualPly { specification: ply, source: Source::Unknown };
    let mut measured_area = area(0.01, AreaUnit::M2);
    measured_area.basis = AreaBasis::WornMaterialSurface;
    measured_area.source = Source::Measured;
    let spec = one_input(Some(measured_area), plain(MassBoundary::Retained, source, Some(100.), losses));
    let back = evaluate(&f, &spec).unwrap();
    close(back.mass.retained_g, 4.);
    close(back.mass.after_plying_g, 5.);
    close(back.mass.supplied_g, 5. / 0.9);
    close(back.mass.processing_loss_g, 1.);
    close(back.mass.plying_loss_g, 5. / 0.9 * 0.1);
    close(back.retained_gsm, 400.);
    assert_eq!(back.feeds[0].strands[0].input, spec.feeds[0].strands[0]);
    assert_eq!(back.area_input, Some(measured_area));
    assert!(back.missing_inputs.is_empty());
    let restored: LedgerInput = serde_json::from_str(&serde_json::to_string(&spec).unwrap()).unwrap();
    assert_eq!(restored, spec);
    assert_eq!(evaluate(&f, &restored).unwrap(), back);

    // Unknown upstream plying loss cannot erase a known retained/downstream
    // mass when the finished count is explicitly authored.
    let partial = evaluate(&f, &one_input(Some(measured_area),
        plain(MassBoundary::Retained, source, Some(100.), Losses {
            plying: None, processing: Some(ratio(0.2)),
        }))).unwrap();
    close(partial.mass.retained_g, 4.);
    close(partial.mass.after_plying_g, 5.);
    close(partial.mass.processing_loss_g, 1.);
    close(partial.retained_gsm, 400.);
    assert_eq!(partial.mass.supplied_g, None);
    assert_eq!(partial.mass.plying_loss_g, None);
    let partial = evaluate(&f, &one_input(Some(measured_area),
        plain(MassBoundary::Supplied, source, Some(100.), Losses {
            plying: None, processing: Some(ratio(0.)),
        }))).unwrap();
    close(partial.mass.supplied_g, 4.);
    close(partial.mass.processing_loss_g, 0.);
    assert_eq!(partial.mass.after_plying_g, None);
    assert_eq!(partial.mass.retained_g, None);
    assert_eq!(partial.retained_gsm, None);
}

#[test]
fn missing_lengths_losses_area_and_ply_contraction_remain_unknown() {
    let f = fabric(vec![
        feed(Role::Ground, Covering::Plain, vec![strand("unidentified", count(20., System::Tex))]),
        feed(Role::Plating, Covering::Plain, vec![strand("PU", count(10., System::Tex))]),
    ]);
    let spec = input(Some(area(1., AreaUnit::M2)), vec![
        feed_input(Role::Ground, Covering::Plain, vec![supplied(LengthBasis::Plain { effective: Some(length(100., LengthUnit::M)) }, Some(0.))]),
        feed_input(Role::Plating, Covering::Plain, vec![supplied(LengthBasis::Plain { effective: None }, Some(0.))]),
    ]);
    let r = evaluate(&f, &spec).unwrap();
    close(r.feeds[0].mass.retained_g, 2.);
    assert_eq!(r.feeds[1].mass.retained_g, None);
    close(r.feeds[1].mass.processing_loss_g, 0.);
    close(r.feeds[1].mass.plying_loss_g, 0.);
    assert_eq!(r.mass.supplied_g, None);
    assert_eq!(r.mass.retained_g, None);
    assert_eq!(r.retained_gsm, None);
    assert_eq!(r.missing_inputs, ["feeds[1].strands[0].length.effective"]);

    let c = count(20., System::Tex);
    let f = one(c);
    let unknown_loss = evaluate(&f, &one_input(Some(area(1., AreaUnit::M2)),
        plain(MassBoundary::Supplied, CountBasis::AuthoredFinished, Some(100.), Losses::default()))).unwrap();
    close(unknown_loss.mass.supplied_g, 2.);
    close(unknown_loss.mass.after_plying_g, 2.);
    assert_eq!(unknown_loss.mass.processing_loss_g, None);
    assert_eq!(unknown_loss.mass.retained_g, None);
    assert_eq!(unknown_loss.retained_gsm, None);

    // Retained count and length already establish retained mass. An unknown
    // upstream loss cannot be invented, nor applied again to retained length.
    let retained = evaluate(&f, &one_input(None,
        plain(MassBoundary::Retained, CountBasis::AuthoredFinished, Some(100.), Losses::default()))).unwrap();
    close(retained.mass.retained_g, 2.);
    assert_eq!(retained.mass.supplied_g, None);
    close(retained.mass.plying_loss_g, 0.);
    assert_eq!(retained.mass.processing_loss_g, None);
    assert_eq!(retained.retained_gsm, None);
    assert!(retained.missing_inputs.contains(&"area".into()));

    let ply = PlySpec::try_from(PlyInput { count: c, basis: Basis::Single, plies: 2, contraction: None }).unwrap();
    let source = CountBasis::EqualPly { specification: ply, source: Source::Nominal };
    let r = evaluate(&f, &one_input(Some(area(1., AreaUnit::M2)),
        plain(MassBoundary::Supplied, source, Some(100.), Losses {
            plying: Some(ratio(0.)), processing: Some(ratio(0.)),
        }))).unwrap();
    assert_eq!(r.feeds[0].strands[0].effective_tex, None);
    assert_eq!(r.mass.retained_g, None);
    assert_eq!(r.retained_gsm, None);
    assert!(r.missing_inputs.iter().any(|p| p.contains("finished_tex")));

    // Drafted length alone cannot establish source length; explicit core
    // effective length would use a different input variant.
    let covered = fabric(vec![feed(Role::Ground, Covering::SCY,
        vec![strand("PU", c), strand("PA", c)])]);
    let missing_draft = evaluate(&covered, &input(Some(area(1., AreaUnit::M2)),
        vec![feed_input(Role::Ground, Covering::SCY, vec![
            supplied(LengthBasis::CoreDrafted { drafted_length: Some(length(300., LengthUnit::M)), draft: None }, Some(0.)),
            supplied(LengthBasis::CoverFeed { feed: Some(length(200., LengthUnit::M)) }, Some(0.)),
        ])])).unwrap();
    assert_eq!(missing_draft.feeds[0].strands[0].effective_length_m, None);
    close(missing_draft.feeds[0].strands[1].mass.retained_g, 4.);
    assert_eq!(missing_draft.mass.retained_g, None);
    assert!(missing_draft.missing_inputs.iter().any(|p| p.ends_with(".draft")));
}

#[test]
fn lossless_derived_single_ply_cannot_claim_lossy_retained_count() {
    let c = count(20., System::Tex);
    let f = one(c);
    let ply = PlySpec::try_from(PlyInput { count: c, basis: Basis::Single, plies: 2, contraction: Some(0.) }).unwrap();
    let source = CountBasis::EqualPly { specification: ply, source: Source::Nominal };
    let fixture = |loss: Option<f64>| one_input(None, plain(MassBoundary::Retained, source, Some(100.),
        Losses { plying: loss.map(ratio), processing: Some(ratio(0.)) }));
    assert!(evaluate(&f, &fixture(Some(0.1))).is_err());
    let unresolved = evaluate(&f, &fixture(None)).unwrap();
    assert_eq!(unresolved.mass.retained_g, None);
    assert_eq!(unresolved.feeds[0].strands[0].effective_tex, None);
    assert!(unresolved.missing_inputs.iter().any(|p| p.contains("retained_finished_tex")));
    let lossless = evaluate(&f, &fixture(Some(0.))).unwrap();
    close(lossless.mass.retained_g, 4.);
}

#[test]
fn explicit_unused_feed_is_zero_not_an_unknown_or_inferred_length() {
    let f = fabric(vec![
        feed(Role::Ground, Covering::Plain, vec![strand("cotton", count(20., System::Tex))]),
        feed(Role::Reinforcement, Covering::Plain, vec![strand("PA", count(10., System::Tex))]),
    ]);
    let mut spec = input(Some(area(1., AreaUnit::M2)), vec![
        feed_input(Role::Ground, Covering::Plain, vec![supplied(LengthBasis::Plain { effective: Some(length(100., LengthUnit::M)) }, Some(0.))]),
        feed_input(Role::Reinforcement, Covering::Plain, vec![StrandInput::Unused { source: Source::Measured }]),
    ]);
    let r = evaluate(&f, &spec).unwrap();
    close(r.feeds[1].mass.retained_g, 0.);
    close(r.mass.retained_g, 2.);
    assert!(r.missing_inputs.is_empty());
    assert_eq!(r.feeds[1].strands[0].effective_length_m, None);
    spec.feeds[0].strands[0] = StrandInput::Unused { source: Source::Nominal };
    assert!(evaluate(&f, &spec).is_err());
}

#[test]
fn rejects_invalid_roles_units_inputs_and_ambiguous_plying() {
    let c = count(20., System::Tex);
    let f = one(c);
    let valid = || one_input(Some(area(1., AreaUnit::M2)),
        plain(MassBoundary::Supplied, CountBasis::AuthoredFinished, Some(100.), Losses {
            plying: None, processing: Some(ratio(0.)),
        }));
    let mut bad = valid();
    bad.version = 2;
    assert!(evaluate(&f, &bad).is_err());
    let mut bad = valid();
    bad.feeds[0].role = Role::Plating;
    assert!(evaluate(&f, &bad).is_err());
    let mut bad = valid();
    bad.feeds[0].strands.clear();
    assert!(evaluate(&f, &bad).is_err());
    for v in [0., -1., f64::NAN, f64::INFINITY, f64::from_bits(1)] {
        let mut bad = valid();
        bad.area = Some(area(v, AreaUnit::M2));
        assert!(evaluate(&f, &bad).is_err());
        bad = valid();
        bad.feeds[0].strands[0] = supplied(LengthBasis::Plain { effective: Some(length(v, LengthUnit::M)) }, Some(0.));
        assert!(evaluate(&f, &bad).is_err());
    }
    for loss in [-0.1, 1., f64::NAN, f64::INFINITY, f64::from_bits(1)] {
        let mut bad = valid();
        // An invalid supplied loss is refused even when the length is missing.
        bad.feeds[0].strands[0] = supplied(LengthBasis::Plain { effective: None }, Some(loss));
        assert!(evaluate(&f, &bad).is_err());
    }
    let mut bad = valid();
    bad.feeds[0].strands[0] = supplied(LengthBasis::CoverFeed { feed: Some(length(100., LengthUnit::M)) }, Some(0.));
    assert!(evaluate(&f, &bad).is_err());
    let ply = PlySpec::try_from(PlyInput { count: count(30., System::Tex), basis: Basis::Single, plies: 2, contraction: Some(0.) }).unwrap();
    bad.feeds[0].strands[0] = plain(MassBoundary::Supplied, CountBasis::EqualPly { specification: ply, source: Source::Nominal },
        None, Losses { plying: Some(ratio(0.)), processing: Some(ratio(0.)) });
    assert!(evaluate(&f, &bad).is_err());
    bad.feeds[0].strands[0] = plain(MassBoundary::Supplied, CountBasis::AuthoredFinished, Some(100.),
        Losses { plying: Some(ratio(0.)), processing: Some(ratio(0.)) });
    assert!(evaluate(&f, &bad).is_err());

    let mut json = serde_json::to_value(valid()).unwrap();
    json["area"]["unit"] = serde_json::json!("m3");
    assert!(serde_json::from_value::<LedgerInput>(json).is_err());
    let mut json = serde_json::to_value(valid()).unwrap();
    json["feeds"][0]["strands"][0]["active"]["length"]["plain"]["effective"]["unit"] = serde_json::json!("inches");
    assert!(serde_json::from_value::<LedgerInput>(json).is_err());
    let mut json = serde_json::to_value(valid()).unwrap();
    json["feeds"][0]["strands"][0]["active"].as_object_mut().unwrap().remove("losses");
    let omitted: LedgerInput = serde_json::from_value(json).unwrap();
    let unknown = evaluate(&f, &omitted).unwrap();
    close(unknown.mass.supplied_g, 2.);
    assert_eq!(unknown.mass.retained_g, None);
    assert!(unknown.missing_inputs.iter().any(|p| p.ends_with(".processing")));
    let mut json = serde_json::to_value(valid()).unwrap();
    json["feeds"][0]["strands"][0]["active"]["losses"]["processing"]
        .as_object_mut().unwrap().remove("source");
    assert!(serde_json::from_value::<LedgerInput>(json).is_err());

    let covered = fabric(vec![feed(Role::Ground, Covering::SCY, vec![strand("PU", c), strand("PA", c)])]);
    let invalid_draft = input(None, vec![feed_input(Role::Ground, Covering::SCY, vec![
        supplied(LengthBasis::CoreDrafted { drafted_length: None, draft: Some(ratio(0.5)) }, Some(0.)),
        supplied(LengthBasis::CoverFeed { feed: Some(length(200., LengthUnit::M)) }, Some(0.)),
    ])]);
    assert!(evaluate(&covered, &invalid_draft).is_err());
}

#[test]
fn representable_extreme_products_are_checked_and_unrepresentable_ones_refused() {
    for (tex, m, expected) in [
        (f64::MAX, 1e-305, f64::MAX / 1e305 / 1000.),
        (f64::MIN_POSITIVE, 1e308, f64::MIN_POSITIVE * 1e305),
    ] {
        let f = one(count(tex, System::Tex));
        let r = evaluate(&f, &one_input(Some(area(1., AreaUnit::M2)),
            plain(MassBoundary::Supplied, CountBasis::AuthoredFinished, Some(m),
                Losses { plying: None, processing: Some(ratio(0.)) }))).unwrap();
        close(r.mass.retained_g, expected);
    }
    let f = one(count(f64::MAX, System::Tex));
    assert!(evaluate(&f, &one_input(None, plain(MassBoundary::Supplied, CountBasis::AuthoredFinished,
        Some(1e308), Losses { plying: None, processing: Some(ratio(0.)) }))).is_err());
    let f = one(count(f64::MIN_POSITIVE, System::Tex));
    assert!(evaluate(&f, &one_input(None, plain(MassBoundary::Supplied, CountBasis::AuthoredFinished,
        Some(1.), Losses { plying: None, processing: Some(ratio(0.)) }))).is_err());
    let f = one(count(20., System::Tex));
    assert!(evaluate(&f, &one_input(Some(area(f64::MIN_POSITIVE, AreaUnit::Mm2)),
        supplied(LengthBasis::Plain { effective: Some(length(100., LengthUnit::M)) }, Some(0.)))).is_err());
    assert!(evaluate(&f, &one_input(None, supplied(LengthBasis::Plain {
        effective: Some(length(f64::MIN_POSITIVE, LengthUnit::Mm)),
    }, Some(0.)))).is_err());

    let c = count(1e308, System::Tex);
    let f = fabric(vec![
        feed(Role::Ground, Covering::Plain, vec![strand("PA", c)]),
        feed(Role::Pile, Covering::Plain, vec![strand("PA", c)]),
    ]);
    let used = supplied(LengthBasis::Plain { effective: Some(length(1000., LengthUnit::M)) }, Some(0.));
    assert!(evaluate(&f, &input(None, vec![
        feed_input(Role::Ground, Covering::Plain, vec![used]),
        feed_input(Role::Pile, Covering::Plain, vec![used]),
    ])).is_err());
}

#[test]
fn missing_mass_never_hides_a_known_subtotal_overflow() {
    let c = count(1e308, System::Tex);
    let roles = [Role::Ground, Role::Pile, Role::Plating];
    let fixture = fabric(roles.iter().map(|&role| {
        feed(role, Covering::Plain, vec![strand("PA", c)])
    }).collect());
    let plain_use = |m: Option<f64>| supplied(LengthBasis::Plain {
        effective: m.map(|v| length(v, LengthUnit::M)),
    }, Some(0.));
    // An unknown may occur before, between or after two individually valid
    // positive masses; no permutation can hide the overflowing lower bound.
    for unknown_at in 0..3 {
        let spec = |known_m| input(Some(area(1., AreaUnit::M2)),
            roles.iter().enumerate().map(|(i, &role)| {
                feed_input(role, Covering::Plain, vec![plain_use((i != unknown_at).then_some(known_m))])
            }).collect());
        let err = evaluate(&fixture, &spec(1000.)).unwrap_err();
        assert!(err.contains("material: mass total overflow"), "{err}");
        let valid = evaluate(&fixture, &spec(1.)).unwrap();
        assert_eq!(valid.mass.supplied_g, None);
        assert_eq!(valid.mass.retained_g, None);
        assert_eq!(valid.retained_gsm, None);
        close(valid.mass.processing_loss_g, 0.);
        assert_eq!(valid.missing_inputs.len(), 1);
    }

    // Repeat within one feed (DCY always orders core/inner/outer).
    let covered = fabric(vec![feed(Role::Ground, Covering::DCY,
        vec![strand("PU", c), strand("PA", c), strand("PA", c)])]);
    for unknown_at in 0..3 {
        let make = |known_m| input(None, vec![feed_input(Role::Ground, Covering::DCY,
            (0..3).map(|i| {
                let effective = (i != unknown_at).then(|| length(known_m, LengthUnit::M));
                supplied(if i == 0 { LengthBasis::CoreEffective { effective } }
                    else { LengthBasis::CoverFeed { feed: effective } }, Some(0.))
            }).collect())]);
        let err = evaluate(&covered, &make(1000.)).unwrap_err();
        assert!(err.contains("feeds[0]: mass total overflow"), "{err}");
        let valid = evaluate(&covered, &make(1.)).unwrap();
        assert_eq!(valid.feeds[0].mass.supplied_g, None);
        assert_eq!(valid.mass.retained_g, None);
        close(valid.mass.processing_loss_g, 0.);
    }

    // Hierarchical aggregation must not discard known leaves of a partial
    // covered feed before checking the overall material lower bound.
    let mixed = fabric(vec![
        feed(Role::Ground, Covering::SCY, vec![strand("PU", c), strand("PA", c)]),
        feed(Role::Plating, Covering::Plain, vec![strand("PA", c)]),
    ]);
    let make = |m| input(None, vec![
        feed_input(Role::Ground, Covering::SCY, vec![
            supplied(LengthBasis::CoreEffective { effective: Some(length(m, LengthUnit::M)) }, Some(0.)),
            supplied(LengthBasis::CoverFeed { feed: None }, Some(0.)),
        ]),
        feed_input(Role::Plating, Covering::Plain, vec![plain_use(Some(m))]),
    ]);
    let err = evaluate(&mixed, &make(1000.)).unwrap_err();
    assert!(err.contains("material: mass total overflow"), "{err}");
    let valid = evaluate(&mixed, &make(1.)).unwrap();
    close(valid.feeds[0].strands[0].mass.supplied_g, 1e305);
    assert_eq!(valid.feeds[0].mass.supplied_g, None);
    assert_eq!(valid.mass.supplied_g, None);
    assert_eq!(valid.mass.retained_g, None);
    close(valid.mass.processing_loss_g, 0.);
}

#[test]
fn ten_thousand_dimensionally_closed_ledgers_across_loss_boundaries() {
    let mut seed = 0x202_197_201_u64;
    let mut unit = || {
        seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        (seed >> 11) as f64 / 9007199254740992.
    };
    let mut maximum = 0_f64;
    for i in 0..10_000 {
        let tex = 1. + 200. * unit();
        let m = 0.01 + 1000. * unit();
        let p = 0.4 * unit();
        let q = 0.4 * unit();
        let a = 0.001 + 2. * unit();
        let c = count(tex, System::Tex);
        let f = one(c);
        let ply = PlySpec::try_from(PlyInput { count: c, basis: Basis::Finished, plies: 2, contraction: None }).unwrap();
        let count_plan = CountBasis::EqualPly { specification: ply, source: Source::Nominal };
        let boundary = if i % 2 == 0 { MassBoundary::Supplied } else { MassBoundary::Retained };
        let r = evaluate(&f, &one_input(Some(area(a, AreaUnit::M2)), plain(
            boundary, count_plan, Some(m), Losses { plying: Some(ratio(p)), processing: Some(ratio(q)) },
        ))).unwrap();
        let mass = tex * m / 1000.;
        let (gross, net) = if boundary == MassBoundary::Supplied {
            (mass, mass * (1. - p) * (1. - q))
        } else {
            (mass / ((1. - p) * (1. - q)), mass)
        };
        close(r.mass.supplied_g, gross);
        close(r.mass.after_plying_g, gross * (1. - p));
        close(r.mass.plying_loss_g, gross * p);
        close(r.mass.processing_loss_g, gross * (1. - p) * q);
        close(r.mass.retained_g, net);
        close(r.retained_gsm, net / a);
        maximum = maximum.max(r.max_closure_relative_error.unwrap());
    }
    assert!(maximum <= CLOSURE_RELATIVE_TOLERANCE);
    println!("MASS_LEDGER_202 10000 checked ledgers: max relative closure {maximum:e}");
}

#[test]
fn thickness_requires_known_retained_mass_and_density_on_relaxed_area() {
    use reachin_core::{fabric::Density, thickness::{Session, ThicknessProfile}};
    let profile = ThicknessProfile::coupons(false)[1].clone();
    let mut yarn = strand("cotton", count(20., System::Tex));
    let material = |s| fabric(vec![feed(Role::Ground, Covering::Plain, vec![s])]);
    let mut spec = one_input(Some(area(100., AreaUnit::Cm2)), supplied(
        LengthBasis::Plain { effective: Some(length(100., LengthUnit::M)) }, Some(0.1),
    ));
    assert!(profile.clone().with_ledger(&material(yarn.clone()), &spec).is_err());
    yarn.fibers[0].density = Some(Density { kg_m3: 1500., source: Source::Nominal });
    let f = material(yarn);
    let bound = profile.clone().with_ledger(&f, &spec).unwrap();
    let r = Session::new(bound, [1.; 2]).unwrap().accepted();
    close(Some(r.mass_kg), 0.0018);
    close(Some(r.solid_volume_m3), 1.2e-6);
    spec.area.as_mut().unwrap().basis = AreaBasis::WornMaterialSurface;
    assert!(profile.with_ledger(&f, &spec).is_err());
}
