use reachin_core::{
    CutType, PatternType, Recipe, WeaveType,
    industrial::IndustrialSpec,
    leg_override::{
        Donor, EditCommand, Field, FieldEdit, FieldName, InactiveReason, LegOutcome,
        LegOverrides, LegSide, LengthSpec, MirrorConvention, PatternSpec, PatternU,
        ResolvedLeg, SideState, ToeSpec, UnsupportedReason,
    },
    product::{AssetRef, Material, ProductDocument},
    wardrobe::{Scope, Wardrobe},
};
use serde_json::{Value, json};

const BLACK: &str = include_str!("../../../../validation/asset-v1/black.rsk.json");

fn setup() -> (Wardrobe, AssetRef, AssetRef) {
    let black = ProductDocument::migrate_json("black", BLACK).unwrap();
    let old = black.clone().into_recipe().unwrap();
    let mut pale = old.clone();
    pale.textile.base_color = [0.75, 0.8, 0.85];
    pale.textile.top_color = Some([0.85, 0.85, 0.85]);
    let pale = ProductDocument::from_recipe("pale", pale).unwrap();
    let pale_key = pale.product.key.clone();

    let mut net = old;
    net.textile.weave_type = WeaveType::Fishnet;
    net.textile.denier = 75.0;
    net.industrial = IndustrialSpec::for_weave_default(WeaveType::Fishnet);
    net.layer_optics.clear();
    let net = ProductDocument::from_recipe("fishnet", net).unwrap();
    let net_key = net.product.key.clone();

    let mut wardrobe = Wardrobe::new(black, "main-piece", Scope::Both).unwrap();
    // Hidden entries are catalog donors, not extra active meshes.
    wardrobe.add(pale, "pale-donor", Scope::Both).unwrap();
    wardrobe.add(net, "net-donor", Scope::Both).unwrap();
    wardrobe.set_visible("pale-donor", false).unwrap();
    wardrobe.set_visible("net-donor", false).unwrap();
    (wardrobe, pale_key, net_key)
}

fn set(side: LegSide, edit: FieldEdit) -> EditCommand {
    EditCommand::Set { side, edit }
}

fn donor(key: &AssetRef) -> Field<Donor> {
    Field::Override { value: Donor { product: key.clone() } }
}

fn active(outcome: &LegOutcome) -> &ResolvedLeg {
    match outcome {
        LegOutcome::Active { descriptor } => descriptor,
        other => panic!("expected an active descriptor, got {other:?}"),
    }
}

fn is_unsupported(outcome: &LegOutcome, expected: UnsupportedReason) {
    assert!(matches!(outcome, LegOutcome::Unsupported { reason } if *reason == expected));
}

fn is_inactive(outcome: &LegOutcome, expected: InactiveReason) {
    assert!(matches!(outcome, LegOutcome::Inactive { reason } if *reason == expected));
}

fn apply_all(seed: &LegOverrides, wardrobe: &Wardrobe, commands: &[EditCommand]) -> LegOverrides {
    commands.iter().fold(seed.clone(), |state, edit| state.apply(wardrobe, edit).unwrap())
}

#[test]
fn shared_legacy_matches_both_sides_and_never_edits_recipe() {
    let (wardrobe, _, _) = setup();
    let expected = Recipe::from_json(BLACK).unwrap();
    let old = wardrobe.context().clone().into_recipe().unwrap();
    assert_eq!(old, expected);
    let saved = wardrobe.to_json_pretty().unwrap();
    let overrides = LegOverrides::new(&wardrobe, "main-piece").unwrap();
    let [left, right] = overrides.resolve(&wardrobe).unwrap();
    assert_eq!(left.side, LegSide::Left);
    assert_eq!(right.side, LegSide::Right);
    let l = active(&left.outcome);
    assert_eq!(l, active(&right.outcome));
    assert_eq!(l.effective_coverage, old.silhouette.coverage_bounds());
    assert_eq!(l.length.rest_length_mm, old.industrial.relaxed_length_mm);
    assert_eq!(l.base_color, old.textile.base_color);
    assert_eq!(l.weave, old.textile.weave_type);
    assert_eq!(l.toe.open, old.silhouette.open_toe);
    assert_eq!(l.toe.reinforced, old.textile.reinforced_toe);
    assert_eq!(l.pattern.unwrap().motif, old.textile.pattern);
    assert_eq!(wardrobe.to_json_pretty().unwrap(), saved);
    assert_eq!(wardrobe.context().clone().into_recipe().unwrap(), expected);
}

#[test]
fn same_weave_black_pale_and_pairwise_compatible_net_sheer() {
    let (wardrobe, pale, net) = setup();
    let seed = LegOverrides::new(&wardrobe, "main-piece").unwrap();
    let b = seed.resolve(&wardrobe).unwrap();
    let pale_only = seed.apply(&wardrobe, &set(LegSide::Right, FieldEdit::Material {
        value: donor(&pale),
    })).unwrap();
    let a = pale_only.resolve(&wardrobe).unwrap();
    assert_eq!(a[0], b[0]);
    assert_eq!(active(&a[1].outcome).base_color, [0.75, 0.8, 0.85]);
    assert_eq!(active(&a[1].outcome).material.donor_product, pale);
    assert_eq!(active(&a[1].outcome).knit.donor_product, active(&b[1].outcome).knit.donor_product);

    let incomplete = seed.apply(&wardrobe, &set(LegSide::Left, FieldEdit::Material {
        value: donor(&net),
    })).unwrap();
    is_unsupported(&incomplete.resolve(&wardrobe).unwrap()[0].outcome,
        UnsupportedReason::IncompatibleLegacyDonors);
    let paired = incomplete.apply(&wardrobe, &set(LegSide::Left, FieldEdit::Knit {
        value: donor(&net),
    })).unwrap();
    let a = paired.resolve(&wardrobe).unwrap();
    assert_eq!(active(&a[0].outcome).weave, WeaveType::Fishnet);
    assert_eq!(active(&a[0].outcome).material.donor_product, net);
    assert_eq!(active(&a[0].outcome).knit.donor_product, net);
    assert_eq!(active(&a[1].outcome).weave, WeaveType::PlainSheerNylon);
    assert_eq!(a[1], b[1]);
}

#[test]
fn long_short_toe_disabled_fields_and_bare_side_are_distinct() {
    let (wardrobe, _, _) = setup();
    let seed = LegOverrides::new(&wardrobe, "main-piece").unwrap();
    let long_short = apply_all(&seed, &wardrobe, &[
        set(LegSide::Right, FieldEdit::Length {
            value: Field::Override { value: LengthSpec {
                cut: CutType::Ankle, s_start: 0.0, s_end: 0.24, rest_length_mm: 180.0,
            }},
        }),
        set(LegSide::Right, FieldEdit::Toe {
            value: Field::Override { value: ToeSpec { open: true, reinforced: false }},
        }),
        set(LegSide::Right, FieldEdit::Pattern { value: Field::Disabled {} }),
    ]);
    let sides = long_short.resolve(&wardrobe).unwrap();
    assert_eq!(sides[0], seed.resolve(&wardrobe).unwrap()[0]);
    let r = active(&sides[1].outcome);
    assert_eq!(r.length.rest_length_mm, 180.0);
    assert_eq!(r.effective_coverage, [0.065, 0.24]);
    assert!(r.toe.open && !r.toe.reinforced);
    assert_eq!(r.pattern, None);

    let unresolved = long_short.apply(&wardrobe, &set(LegSide::Right, FieldEdit::Material {
        value: Field::Disabled {},
    })).unwrap();
    is_unsupported(&unresolved.resolve(&wardrobe).unwrap()[1].outcome,
        UnsupportedReason::RequiredFieldDisabled);

    let bare = long_short.apply(&wardrobe, &set(LegSide::Right, FieldEdit::State {
        value: SideState::Disabled,
    })).unwrap();
    is_inactive(&bare.resolve(&wardrobe).unwrap()[1].outcome, InactiveReason::DisabledSide);
    assert_eq!(bare.apply(&wardrobe, &EditCommand::Restore {
        side: LegSide::Right, field: FieldName::State,
    }).unwrap(), long_short);
    assert_eq!(long_short.apply(&wardrobe, &EditCommand::RestoreSide {
        side: LegSide::Right,
    }).unwrap(), seed);
}

#[test]
fn copy_mirror_swap_and_replay_never_change_physical_handedness() {
    let (wardrobe, _, net) = setup();
    let original_wardrobe = wardrobe.to_json_pretty().unwrap();
    let seed = LegOverrides::new(&wardrobe, "main-piece").unwrap();
    let edits = [
        set(LegSide::Left, FieldEdit::Material { value: donor(&net) }),
        set(LegSide::Left, FieldEdit::Knit { value: donor(&net) }),
        set(LegSide::Left, FieldEdit::Pattern { value: Field::Override { value: PatternSpec {
            motif: PatternType::Argyle, scale: 1.5, opacity: 0.8, color: Some([0.1, 0.2, 0.3]),
            u: PatternU::Native,
        }}}),
    ];
    let a = apply_all(&seed, &wardrobe, &edits);
    let copy = a.apply(&wardrobe, &EditCommand::Copy { from: LegSide::Left, to: LegSide::Right }).unwrap();
    let sides = copy.resolve(&wardrobe).unwrap();
    assert_eq!(active(&sides[0].outcome), active(&sides[1].outcome));
    let mirror_command = EditCommand::Mirror {
        from: LegSide::Left, to: LegSide::Right, convention: MirrorConvention::ReflectMaterialU,
    };
    let mirror = a.apply(&wardrobe, &mirror_command).unwrap();
    let b = mirror.resolve(&wardrobe).unwrap();
    let l = active(&b[0].outcome);
    let r = active(&b[1].outcome);
    assert_eq!((l.material.clone(), l.knit.clone()), (r.material.clone(), r.knit.clone()));
    assert_eq!(l.pattern.unwrap().u, PatternU::Native);
    assert_eq!(r.pattern.unwrap().u, PatternU::ReflectU);
    assert_eq!(r.pattern.unwrap().u.map_u(0.125).unwrap(), 0.875);
    assert_eq!(r.pattern.unwrap().u.map_u(r.pattern.unwrap().u.map_u(0.125).unwrap()).unwrap(), 0.125);
    assert!(PatternU::ReflectU.map_u(f64::NAN).is_err());
    let material = wardrobe.template(&net).unwrap();
    let Material::Legacy { industrial, .. } = &material.material.data else { unreachable!() };
    assert_eq!(industrial.scy.as_ref().unwrap().hand, reachin_core::covered::Hand::Z);
    assert_eq!(wardrobe.to_json_pretty().unwrap(), original_wardrobe);

    let swapped = mirror.apply(&wardrobe, &EditCommand::Swap {}).unwrap();
    assert_eq!(active(&swapped.resolve(&wardrobe).unwrap()[0].outcome), r);
    assert_eq!(swapped.apply(&wardrobe, &EditCommand::Swap {}).unwrap(), mirror);
    let reopened = LegOverrides::from_json(&mirror.to_json_pretty().unwrap()).unwrap();
    assert_eq!(reopened, mirror);
    let emitted_commands: Vec<EditCommand> = {
        let mut all = edits.to_vec();
        all.push(mirror_command);
        serde_json::from_str(&serde_json::to_string(&all).unwrap()).unwrap()
    };
    assert_eq!(apply_all(&seed, &wardrobe, &emitted_commands), mirror);
}

#[test]
fn mirror_inherited_and_disabled_patterns_have_explicit_meanings() {
    let (wardrobe, _, _) = setup();
    let seed = LegOverrides::new(&wardrobe, "main-piece").unwrap();
    let command = EditCommand::Mirror {
        from: LegSide::Left, to: LegSide::Right, convention: MirrorConvention::ReflectMaterialU,
    };
    let mirrored = seed.apply(&wardrobe, &command).unwrap();
    assert!(matches!(mirrored.input().sides[0].pattern, Field::Inherit { .. }));
    assert!(matches!(mirrored.input().sides[1].pattern, Field::Override { value: PatternSpec { u: PatternU::ReflectU, .. }}));
    let disabled = seed.apply(&wardrobe, &set(LegSide::Left, FieldEdit::Pattern {
        value: Field::Disabled {},
    })).unwrap();
    let copied = disabled.apply(&wardrobe, &command).unwrap();
    assert!(matches!(copied.input().sides[1].pattern, Field::Disabled {}));
    assert!(active(&copied.resolve(&wardrobe).unwrap()[1].outcome).pattern.is_none());
}

#[test]
fn scope_and_nonlegacy_shared_waist_are_not_silently_resolved() {
    let source = ProductDocument::migrate_json("source", BLACK).unwrap();
    let mut single = Wardrobe::new(source.clone(), "one", Scope::Left).unwrap();
    let state = LegOverrides::new(&single, "one").unwrap();
    is_inactive(&state.resolve(&single).unwrap()[1].outcome, InactiveReason::OutsideScope);
    assert!(state.apply(&single, &EditCommand::Swap {}).is_err());
    assert!(state.apply(&single, &set(LegSide::Right, FieldEdit::State {
        value: SideState::Disabled,
    })).is_err());
    single.set_visible("one", false).unwrap();
    is_inactive(&state.resolve(&single).unwrap()[0].outcome, InactiveReason::HiddenPiece);
    single.set_visible("one", true).unwrap();
    assert!(matches!(state.resolve(&single).unwrap()[0].outcome, LegOutcome::Active { .. }));

    let mut tights = source.into_recipe().unwrap();
    tights.silhouette.cut_type = CutType::Pantyhose;
    tights.silhouette.s_end = 0.9;
    let tights = Wardrobe::new(ProductDocument::from_recipe("shared-waist", tights).unwrap(), "tights", Scope::Both).unwrap();
    let state = LegOverrides::new(&tights, "tights").unwrap();
    for s in state.resolve(&tights).unwrap() {
        is_unsupported(&s.outcome, UnsupportedReason::SharedWaist);
    }
    let typed = ProductDocument::from_json(include_str!("../../../../validation/product-v1/plain-cotton.json")).unwrap();
    let typed = Wardrobe::new(typed, "cotton", Scope::Both).unwrap();
    for s in LegOverrides::new(&typed, "cotton").unwrap().resolve(&typed).unwrap() {
        is_unsupported(&s.outcome, UnsupportedReason::NonLegacyStocking);
    }
}

#[test]
fn strict_wire_stale_refs_and_bad_direct_fields_leave_original_unchanged() {
    let (wardrobe, pale, _) = setup();
    let seed = LegOverrides::new(&wardrobe, "main-piece").unwrap();
    let baseline = seed.to_json_pretty().unwrap();
    let mut bad = seed.input().clone();
    bad.sides[1].side = LegSide::Left;
    assert!(LegOverrides::try_from(bad).is_err());
    let mut bad = seed.input().clone();
    bad.sides[0].length = Field::Override { value: LengthSpec {
        cut: CutType::Ankle, s_start: 0.0, s_end: 0.24, rest_length_mm: f64::NAN,
    }};
    assert!(LegOverrides::try_from(bad).is_err());
    let mut bad = seed.input().clone();
    bad.product.revision += 1;
    let stale = LegOverrides::try_from(bad).unwrap();
    assert!(stale.resolve(&wardrobe).is_err());
    let mut stale_donor = pale.clone();
    stale_donor.revision += 1;
    assert!(seed.apply(&wardrobe, &set(LegSide::Left, FieldEdit::Material {
        value: donor(&stale_donor),
    })).is_err());
    assert!(seed.apply(&wardrobe, &set(LegSide::Left, FieldEdit::Material {
        value: donor(&AssetRef { id: String::new(), revision: 0 }),
    })).is_err());
    assert!(seed.apply(&wardrobe, &set(LegSide::Left, FieldEdit::Pattern {
        value: Field::Override { value: PatternSpec {
            motif: PatternType::Argyle, scale: 1., opacity: 1.1, color: None, u: PatternU::Native,
        }},
    })).is_err());

    let original: Value = serde_json::from_str(&baseline).unwrap();
    for (path, value) in [
        ("/version", json!(2)),
        ("/product", json!(["black/product", 1])),
        ("/sides/0", json!(["left","enabled",{"mode":"inherit"}])),
        ("/sides/0/length", json!({"mode":"inherit", "value":42})),
        ("/sides/0/length", json!({"mode":"override","value":[
            "ankle",0.0,0.24,180.0
        ]})),
        ("/sides/0/length", json!({"mode":"override","value":{
            "cut":"ankle","s_start":0.0,"s_end":0.24,"rest_length_mm":-1
        }})),
        ("/sides/0/material", json!({"mode":"override","value":{"product":["pale/product",1]}})),
        ("/sides/0/material", json!({"mode":"override","value":{"product":{"id":"","revision":0}}})),
    ] {
        let mut invalid = original.clone();
        *invalid.pointer_mut(path).unwrap() = value;
        assert!(serde_json::from_value::<LegOverrides>(invalid).is_err(), "{path}");
    }
    let duplicate = baseline.replacen("\"version\": 1", "\"version\": 1, \"version\":1", 1);
    assert_ne!(duplicate, baseline);
    assert!(LegOverrides::from_json(&duplicate).is_err());
    assert!(serde_json::from_str::<EditCommand>(r#"{"operation":"swap","extra":true}"#).is_err());
    assert_eq!(seed.to_json_pretty().unwrap(), baseline);
}

#[test]
fn all_tagged_readers_require_named_objects_and_string_tags() {
    for invalid in [
        json!(["inherit"]),
        json!(["override", {"value":{"cut":"ankle", "s_start":0.0, "s_end":0.24, "rest_length_mm":180.0}}]),
        json!({"mode":0}),
        json!({"mode":"inherit","extra":0}),
        json!({"mode":"override","value":{"cut":0,"s_start":0.0,"s_end":0.24,"rest_length_mm":180.0}}),
    ] {
        assert!(serde_json::from_value::<Field<LengthSpec>>(invalid.clone()).is_err(), "{invalid}");
    }
    assert!(serde_json::from_str::<Field<LengthSpec>>(r#"{"mode":"inherit","m\u006fde":"inherit"}"#).is_err());
    assert!(serde_json::from_value::<Field<LengthSpec>>(json!({"mode":"inherit"})).is_ok());

    for invalid in [
        json!(["length", {"mode":"inherit"}]),
        json!({"field":1,"value":{"mode":"inherit"}}),
        json!({"field":"length","value":{"mode":0}}),
        json!({"field":"length","value":["inherit"]}),
        json!({"field":"state","value":0}),
        json!({"field":"pattern","value":{"mode":"override","value":{
            "motif":"argyle","scale":1.0,"opacity":1.0,"color":null,"u":0
        }}}),
        json!({"field":"pattern","value":{"mode":"override","value":{
            "motif":0,"scale":1.0,"opacity":1.0,"color":null,"u":"native"
        }}}),
    ] {
        assert!(serde_json::from_value::<FieldEdit>(invalid.clone()).is_err(), "{invalid}");
    }
    assert!(serde_json::from_str::<FieldEdit>(r#"{"field":"length","value":{"mode":"inherit","mode":"inherit"}}"#).is_err());

    for invalid in [
        json!(["swap"]),
        json!({"operation":6}),
        json!({"operation":"swap","extra":true}),
        json!({"operation":"set","side":0,"edit":{"field":"length","value":{"mode":"inherit"}}}),
        json!({"operation":"set","side":"left","edit":{"field":1,"value":{"mode":"inherit"}}}),
        json!({"operation":"set","side":"left","edit":{"field":"length","value":{"mode":0}}}),
        json!({"operation":"set","side":"left","edit":["length",{"mode":"inherit"}]}),
        json!({"operation":"restore","side":"left","field":0}),
        json!({"operation":"mirror","from":"left","to":"right","convention":0}),
        json!({"operation":"copy","from":0,"to":"right"}),
    ] {
        assert!(serde_json::from_value::<EditCommand>(invalid.clone()).is_err(), "{invalid}");
    }
    assert!(serde_json::from_str::<EditCommand>(r#"{"operation":"set","side":"left","edit":{"field":"length","value":{"mode":"inherit","m\u006fde":"disabled"}}}"#).is_err());
    let set_value = json!({"operation":"set","side":"left","edit":{"field":"length","value":{"mode":"inherit"}}});
    assert_eq!(serde_json::from_value::<EditCommand>(set_value.clone()).unwrap(), set(
        LegSide::Left, FieldEdit::Length { value: Field::Inherit {} }
    ));
    assert!(serde_json::from_value::<LegSide>(json!(0)).is_err());
    assert!(serde_json::from_value::<PatternU>(json!(0)).is_err());

    let (wardrobe, _, _) = setup();
    let seed = LegOverrides::new(&wardrobe, "main-piece").unwrap();
    let wire: Value = serde_json::from_str(&seed.to_json_pretty().unwrap()).unwrap();
    for (path, value) in [
        ("/scope", json!(0)),
        ("/sides/0/side", json!(0)),
        ("/sides/0/state", json!(0)),
        ("/sides/0/length", json!(["inherit"])),
        ("/sides/0/length", json!({"mode":0})),
        ("/sides/0/length", json!({"mode":"override","value":{"cut":0,
            "s_start":0.0,"s_end":0.24,"rest_length_mm":180.0}})),
    ] {
        let mut malformed = wire.clone();
        *malformed.pointer_mut(path).unwrap() = value;
        assert!(serde_json::from_value::<LegOverrides>(malformed).is_err(), "{path}");
    }
}

#[test]
fn exact_legacy_f32_minimum_coverage_is_accepted_but_never_clamped() {
    let (wardrobe, _, _) = setup();
    let seed = LegOverrides::new(&wardrobe, "main-piece").unwrap();
    let start = 0.2_f32;
    let minimum = (start + 0.08).min(1.0);
    let length = |s_end| LengthSpec {
        cut: CutType::Ankle,
        s_start: start,
        s_end,
        rest_length_mm: 180.0,
    };
    let valid = seed.apply(&wardrobe, &set(LegSide::Right, FieldEdit::Length {
        value: Field::Override { value: length(minimum) },
    })).unwrap();
    let sides = valid.resolve(&wardrobe).unwrap();
    assert_eq!(active(&sides[1].outcome).effective_coverage, [start, minimum]);

    let mut record = valid.input().clone();
    let invalid = length(minimum.next_down());
    assert!(invalid.s_end < minimum);
    record.sides[1].length = Field::Override { value: invalid };
    assert!(LegOverrides::try_from(record.clone()).is_err());
    assert!(serde_json::from_value::<LegOverrides>(serde_json::to_value(&record).unwrap()).is_err());
    assert!(valid.apply(&wardrobe, &set(LegSide::Right, FieldEdit::Length {
        value: Field::Override { value: invalid },
    })).is_err());
    assert_eq!(active(&valid.resolve(&wardrobe).unwrap()[1].outcome).effective_coverage, [start, minimum]);
}
