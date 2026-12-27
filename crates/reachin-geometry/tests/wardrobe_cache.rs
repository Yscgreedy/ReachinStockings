use reachin_core::{
    BuiltinMannequin, Recipe, find_preset,
    leg_override::{EditCommand, FieldEdit, LegSide, SideState},
    product::ProductDocument,
    wardrobe::{Scope, Wardrobe},
    wardrobe_replay::{Command::*, Session},
};
use reachin_geometry::{
    GeneratedMesh, generate_stocking_assets,
    wardrobe_cache::{PreviewCache, Replay},
};
use std::sync::Arc;

const BLACK: &str = "sheer_20d_black";
const WHITE: &str = "white_lace_bridal";
fn design(id: &str) -> ProductDocument {
    ProductDocument::from_recipe(id, find_preset(id).unwrap()).unwrap()
}
fn start(base: &str) -> Session {
    Session::new(Wardrobe::new(design(base), "a", Scope::Both).unwrap())
}
fn add(s: &mut Session, other: &str) {
    s.apply(Add {
        id: "b".into(),
        template: Box::new(design(other)),
        scope: Scope::Both,
    })
    .unwrap();
}
fn same_mesh(x: &GeneratedMesh, y: &GeneratedMesh) {
    assert_eq!(x.name, y.name);
    fn same<T: bytemuck::Pod>(x: &[T], y: &[T]) {
        assert!(bytemuck::cast_slice::<_, u8>(x) == bytemuck::cast_slice::<_, u8>(y));
    }
    same(&x.vertices, &y.vertices);
    same(&x.indices, &y.indices);
    same(&x.quads, &y.quads);
    same(&x.squish_morph_deltas, &y.squish_morph_deltas);
    assert!(!x.indices.is_empty());
}
fn check(
    label: &str,
    s: &Session,
    cache: &mut PreviewCache,
    generated: &[&str],
    hits: &[&str],
) -> Replay {
    let json = s.to_json_pretty().unwrap();
    assert!(Recipe::from_json(&json).is_err());
    let reopened = Session::from_json(&json).unwrap();
    let first = cache.render(s).unwrap();
    let hot = cache.render(&reopened).unwrap();
    let cold = PreviewCache::default().render(&reopened).unwrap();
    let ids: Vec<_> = s
        .wardrobe()
        .inner_to_outer()
        .filter(|p| p.visible)
        .map(|p| &p.id)
        .collect();
    for (mode, r) in [("first", &first), ("hot", &hot), ("cold", &cold)] {
        println!(
            "{label} {mode} ids={ids:?} hits={:?} builds={} {:?} composition_hit={} sha256={}",
            r.hits,
            r.generated.len(),
            r.generated,
            r.composition_hit,
            r.frame.sha256
        );
        assert_eq!(
            ids,
            r.frame.layers.iter().map(|(id, _)| id).collect::<Vec<_>>()
        );
        assert_eq!(first.frame.sha256, r.frame.sha256);
    }
    assert_eq!(
        cold.generated.len(),
        if matches!(label, "duplicate" | "neutral-pair") {
            1
        } else {
            ids.len()
        }
    );
    assert_eq!(first.generated, generated);
    assert_eq!(first.hits, hits);
    assert!(!first.composition_hit && hot.composition_hit && !cold.composition_hit);
    assert!(hot.generated.is_empty());
    assert_eq!(hot.hits.iter().collect::<Vec<_>>(), ids);
    assert!(Arc::ptr_eq(&first.frame, &hot.frame));
    for ((_, x), (_, y)) in first.frame.layers.iter().zip(&cold.frame.layers) {
        same_mesh(x, y);
    }
    first
}

#[test]
fn single_and_duplicate_then_isolate_one_edit() {
    let mut s = start(BLACK);
    let mut cache = PreviewCache::default();
    let one = check("single", &s, &mut cache, &["a"], &[]);
    let original = find_preset(BLACK).unwrap();
    assert_eq!(
        s.single_recipe_json().unwrap(),
        design(BLACK).to_recipe_json().unwrap()
    );
    same_mesh(
        &one.frame.layers[0].1,
        &generate_stocking_assets(&original).lod0,
    );
    s.apply(Copy {
        source: "a".into(),
        id: "b".into(),
    })
    .unwrap();
    assert!(s.single_recipe_json().is_err());
    let pair = check("duplicate", &s, &mut cache, &[], &["a", "b"]);
    assert!(Arc::ptr_eq(
        &pair.frame.layers[0].1,
        &pair.frame.layers[1].1
    ));
    // Match the supported over-knee domain of single_leg_cli. The original
    // thigh-high intersects a shared triangle at the top of the leg.
    let mut neutral = find_preset(BLACK).unwrap();
    neutral.silhouette.cut_type = reachin_core::CutType::OverKnee;
    neutral.silhouette.s_end = 0.62;
    neutral.export.fit_basis = reachin_core::ExportFitBasis::TargetNeutral;
    let neutral = ProductDocument::from_recipe(BLACK, neutral).unwrap();
    let mut s = Session::new(Wardrobe::new(neutral, "a", Scope::Both).unwrap());
    s.apply(Copy {
        source: "a".into(),
        id: "b".into(),
    })
    .unwrap();
    let neutral_pair = check("neutral-pair", &s, &mut cache, &["a"], &["b"]);
    s.apply(Leg {
        id: "b".into(),
        edit: Box::new(EditCommand::Set {
            side: LegSide::Right,
            edit: FieldEdit::State {
                value: SideState::Disabled,
            },
        }),
    })
    .unwrap();
    let edit = check("edit", &s, &mut cache, &["b"], &["a"]);
    assert_ne!(edit.frame.sha256, neutral_pair.frame.sha256);
    assert!(Arc::ptr_eq(
        &edit.frame.layers[0].1,
        &neutral_pair.frame.layers[0].1
    ));
    assert!(!Arc::ptr_eq(
        &edit.frame.layers[0].1,
        &edit.frame.layers[1].1
    ));
}
#[test]
fn nude_net_and_context_change() {
    let mut s = start("sheer_nude_10d");
    add(&mut s, "fishnet_thigh_high");
    let mut cache = PreviewCache::default();
    let before = check("nude-net", &s, &mut cache, &["a", "b"], &[]);
    let mut body = design("sheer_nude_10d");
    body.body.data.mannequin = BuiltinMannequin::Cc0FemaleAthletic;
    let mut changed = Session::new(Wardrobe::new(body, "a", Scope::Both).unwrap());
    add(&mut changed, "fishnet_thigh_high");
    let after = check("body", &changed, &mut cache, &["a", "b"], &[]);
    for i in 0..2 {
        let vertices = |r: &Replay| {
            r.frame.layers[i]
                .1
                .vertices
                .iter()
                .map(|v| v.position)
                .collect::<Vec<_>>()
        };
        assert!(vertices(&before) != vertices(&after));
    }
}
#[test]
fn black_white_order_and_visibility() {
    let mut s = start(BLACK);
    add(&mut s, WHITE);
    let mut cache = PreviewCache::default();
    let before = check("black-white", &s, &mut cache, &["a", "b"], &[]);
    s.apply(Reorder {
        inner_to_outer: vec!["b".into(), "a".into()],
    })
    .unwrap();
    let after = check("white-black", &s, &mut cache, &[], &["b", "a"]);
    assert_ne!(before.frame.sha256, after.frame.sha256);
    s.apply(Visibility {
        id: "b".into(),
        visible: false,
    })
    .unwrap();
    assert!(s.single_recipe_json().is_err());
    let hidden = check("hide", &s, &mut cache, &[], &["a"]);
    assert!(Arc::ptr_eq(
        &hidden.frame.layers[0].1,
        &before.frame.layers[0].1
    ));
}

#[test]
fn same_ids_new_wear_or_product_and_unsupported_edit() {
    use reachin_core::leg_override::Field;
    let mut cache = PreviewCache::default();
    let mut s = start(BLACK);
    add(&mut s, WHITE);
    let original = cache.render(&s).unwrap();
    let mut revised = design(WHITE);
    revised.wear_state.key.revision += 1;
    revised.instance.data.wear_state = revised.wear_state.key.clone();
    let mut changed = start(BLACK);
    changed
        .apply(Add {
            id: "b".into(),
            template: Box::new(revised),
            scope: Scope::Both,
        })
        .unwrap();
    let wear = check("wear-revision", &changed, &mut cache, &["b"], &["a"]);
    // Legacy wear has no physical parameters. A new revision invalidates the
    // old binding even when the generated mesh bytes are identical.
    assert_eq!(original.frame.sha256, wear.frame.sha256);
    let mut replacement = start(BLACK);
    add(&mut replacement, "fishnet_thigh_high");
    let product = check("product", &replacement, &mut cache, &["b"], &["a"]);
    assert_ne!(original.frame.sha256, product.frame.sha256);
    replacement
        .apply(Leg {
            id: "b".into(),
            edit: Box::new(EditCommand::Set {
                side: LegSide::Left,
                edit: FieldEdit::Pattern {
                    value: Field::Disabled {},
                },
            }),
        })
        .unwrap();
    let err = cache.render(&replacement).err().unwrap();
    assert!(err.contains("pieces[b]: sides[0]"), "{err}");
}

fn assert_unchanged_hot(cache: &mut PreviewCache, valid: &Session, before: &Replay, ids: &[&str]) {
    let restored = cache.render(valid).unwrap();
    assert!(restored.composition_hit);
    assert_eq!(restored.hits, ids);
    assert!(restored.generated.is_empty());
    assert!(Arc::ptr_eq(&restored.frame, &before.frame));
}

#[test]
fn valid_legacy_non_stocking_refuses_warm_and_cold() {
    use reachin_core::{
        GarmentClass,
        product_compiler::{Compilation, compile_product},
    };
    let base = design(BLACK);
    let mut glove = base.clone();
    glove.product.data.garment_class = GarmentClass::Glove;
    assert!(glove.validate().is_ok());
    assert!(matches!(
        compile_product(&glove).unwrap(),
        Compilation::Unsupported(_)
    ));
    // Legacy conversion alone is NOT an eligibility check: this otherwise
    // valid all-legacy document used to produce a bilateral stocking.
    assert!(glove.clone().into_recipe().is_ok());
    let valid = Session::new(Wardrobe::new(base, "a", Scope::Both).unwrap());
    let bad = Session::new(Wardrobe::new(glove, "a", Scope::Both).unwrap());
    let bad = Session::from_json(&bad.to_json_pretty().unwrap()).unwrap();
    let mut cold = PreviewCache::default();
    let cold_err = cold.render(&bad).err().unwrap();
    assert!(cold_err.contains("UnsupportedGarmentClass"), "{cold_err}");
    let cold_valid = cold.render(&valid).unwrap();
    assert_eq!(cold_valid.generated, ["a"]);
    assert!(!cold_valid.composition_hit);
    let mut warm = PreviewCache::default();
    let before = warm.render(&valid).unwrap();
    assert_eq!(warm.render(&bad).err().unwrap(), cold_err);
    assert_unchanged_hot(&mut warm, &valid, &before, &["a"]);
    // Exercise the same non-Stocking check as a visible non-context piece,
    // not just through the shared-context preflight.
    let mut bad_piece = valid.clone();
    let mut other =
        ProductDocument::from_recipe("visible-glove", find_preset(BLACK).unwrap()).unwrap();
    other.product.data.garment_class = GarmentClass::Glove;
    bad_piece
        .apply(Add {
            id: "b".into(),
            template: Box::new(other),
            scope: Scope::Both,
        })
        .unwrap();
    let err = PreviewCache::default().render(&bad_piece).err().unwrap();
    assert!(
        err.contains("pieces[b]") && err.contains("UnsupportedGarmentClass"),
        "{err}"
    );
    assert_eq!(warm.render(&bad_piece).err().unwrap(), err);
    assert_unchanged_hot(&mut warm, &valid, &before, &["a"]);
    println!("legacy glove warm/cold refusal matched: {cold_err}; visible glove: {err}");
}

#[test]
fn hidden_typed_context_refuses_same_old_keys_without_poisoning_frame() {
    use reachin_core::{
        product::{Craft, Knit, Material, RestPattern, WearState},
        product_compiler::{Compilation, compile_product},
    };
    fn hidden_context(context: ProductDocument, visible: ProductDocument) -> Session {
        let mut s = Session::new(Wardrobe::new(context, "context", Scope::Both).unwrap());
        s.apply(Add {
            id: "b".into(),
            template: Box::new(visible),
            scope: Scope::Both,
        })
        .unwrap();
        s.apply(Visibility {
            id: "context".into(),
            visible: false,
        })
        .unwrap();
        s
    }
    let base = ProductDocument::from_recipe("base", find_preset(BLACK).unwrap()).unwrap();
    let visible = ProductDocument::from_recipe("visible", find_preset(BLACK).unwrap()).unwrap();
    let mut typed = base.clone();
    typed.material.data = Material::SpunCotton { yarn_tex: 20. };
    typed.knit.data = Knit::Plain {};
    typed.craft.data = Craft::SeamedToe {};
    typed.rest_pattern.data = RestPattern::Nominal {
        length_mm: 400.,
        circumference_mm: 240.,
    };
    typed.wear_state.data = WearState::Positioned {
        height_mm: 0.,
        twist_deg: 0.,
    };
    assert!(typed.validate().is_ok());
    assert!(matches!(
        compile_product(&typed).unwrap(),
        Compilation::Unsupported(_)
    ));
    assert!(typed.clone().into_recipe().is_err());
    let valid = hidden_context(base, visible.clone());
    let bad = hidden_context(typed, visible);
    let bad = Session::from_json(&bad.to_json_pretty().unwrap()).unwrap();
    // Reproduce the exact historical hot/cold fail-open: the old digest
    // dependencies for visible b and composition are genuinely identical.
    let old_valid = valid.cache_keys().unwrap();
    let old_bad = bad.cache_keys().unwrap();
    assert_eq!(old_valid.pieces["b"], old_bad.pieces["b"]);
    assert_eq!(old_valid.composition, old_bad.composition);
    assert_eq!(
        valid.wardrobe().context().scene,
        bad.wardrobe().context().scene
    );
    assert_eq!(
        valid.wardrobe().context().export,
        bad.wardrobe().context().export
    );
    let mut cold = PreviewCache::default();
    let cold_err = cold.render(&bad).err().unwrap();
    assert!(
        cold_err.contains("context_product") && cold_err.contains("UnsupportedMaterial"),
        "{cold_err}"
    );
    let cold_valid = cold.render(&valid).unwrap();
    assert_eq!(cold_valid.generated, ["b"]);
    assert!(!cold_valid.composition_hit);
    let mut warm = PreviewCache::default();
    let before = warm.render(&valid).unwrap();
    assert_eq!(warm.render(&bad).err().unwrap(), cold_err);
    assert_unchanged_hot(&mut warm, &valid, &before, &["b"]);
    // An empty visible composition consumes no context data. Preserve
    // its existing legitimate behavior without consulting a mesh cache.
    let mut empty = bad.clone();
    empty
        .apply(Visibility {
            id: "b".into(),
            visible: false,
        })
        .unwrap();
    let first = warm.render(&empty).unwrap();
    assert!(first.frame.layers.is_empty() && first.generated.is_empty() && first.hits.is_empty());
    assert!(!first.composition_hit);
    let second = warm.render(&empty).unwrap();
    assert!(second.composition_hit && Arc::ptr_eq(&first.frame, &second.frame));
    println!("typed hidden context equal old keys refused identically: {cold_err}");
}

#[test]
fn late_real_generation_refusal_is_atomic_and_ignored_template_body_stays_ignored() {
    use reachin_core::product_compiler::{Compilation, compile_product};
    use reachin_geometry::generate_single_leg_assets;
    let previous = start(WHITE);
    let mut neutral = find_preset(BLACK).unwrap();
    // Use the actual selected-source neutral domain; do not rely on the
    // earlier pose/fit-basis precondition to manufacture a failure.
    neutral.export.fit_basis = reachin_core::ExportFitBasis::TargetNeutral;
    let valid_first = Session::new(
        Wardrobe::new(
            ProductDocument::from_recipe(BLACK, neutral.clone()).unwrap(),
            "a",
            Scope::Both,
        )
        .unwrap(),
    );
    let mut bad = valid_first.clone();
    // The actual single-leg mesher refuses this neutral thigh-high source
    // coverage (shared source triangle). The first bilateral piece is valid
    // and must not remain in the cache after the later generation error.
    let single = ProductDocument::from_recipe("unsupported-single", neutral).unwrap();
    let single_recipe = single.clone().into_recipe().unwrap();
    assert!(matches!(
        compile_product(&single).unwrap(),
        Compilation::Legacy { .. }
    ));
    let expected = generate_single_leg_assets(&single_recipe, LegSide::Left)
        .err()
        .unwrap();
    assert!(
        expected.contains("shared or unresolved source triangle"),
        "{expected}"
    );
    bad.apply(Add {
        id: "b".into(),
        template: Box::new(single),
        scope: Scope::Left,
    })
    .unwrap();
    let mut cold = PreviewCache::default();
    let err = cold.render(&bad).err().unwrap();
    assert_eq!(err, format!("pieces[b]: {expected}"));
    let after_cold = cold.render(&valid_first).unwrap();
    assert_eq!(after_cold.generated, ["a"]);
    assert!(after_cold.hits.is_empty() && !after_cold.composition_hit);
    let mut warm = PreviewCache::default();
    let before = warm.render(&previous).unwrap();
    assert_eq!(warm.render(&bad).err().unwrap(), err);
    assert_unchanged_hot(&mut warm, &previous, &before, &["a"]);
    let after_warm = warm.render(&valid_first).unwrap();
    assert_eq!(after_warm.generated, ["a"]);
    assert!(after_warm.hits.is_empty() && !after_warm.composition_hit);
    same_mesh(&after_warm.frame.layers[0].1, &after_cold.frame.layers[0].1);
    // Non-context template body is retained as provenance, not loaded.
    // Capability preflight must compile the *effective* visible recipe
    // against the shared bundled context, not reject its ignored template
    // body or silently look up an external asset.
    let mut external =
        ProductDocument::from_recipe("other-body", find_preset(BLACK).unwrap()).unwrap();
    external.body.data.mesh_required = true;
    assert!(matches!(
        compile_product(&external).unwrap(),
        Compilation::Unsupported(_)
    ));
    let mut valid_with_external_template = valid_first.clone();
    valid_with_external_template
        .apply(Add {
            id: "b".into(),
            template: Box::new(external),
            scope: Scope::Both,
        })
        .unwrap();
    let r = warm.render(&valid_with_external_template).unwrap();
    assert_eq!(r.hits, ["a"]);
    assert_eq!(r.generated, ["b"]);
    same_mesh(&r.frame.layers[0].1, &r.frame.layers[1].1);
    println!(
        "late actual generation refused atomically: {err}; valid first rebuilt on both caches; effective shared bundled body preserved"
    );
}

#[test]
fn legacy_import_flag_and_signed_zero_recipe_projection_preserve_valid_inputs() {
    use reachin_core::product_compiler::{Compilation, compile_product};
    let mut base = design(BLACK);
    // Explicit positive-zero baseline for the four fields whose public
    // legacy serializer also omits negative zero. Keep exposure at its
    // ordinary omitted default; the cache projection carries all five.
    base.scene.style.macro_dof = 0.;
    base.scene.style.bloom_strength = 0.;
    base.scene.style.flyaway_fuzz = 0.;
    base.scene.style.env_hdri_rotation_deg = 0.;
    base.scene.style.env_hdri_exposure = 1.;
    let positive = Session::new(Wardrobe::new(base.clone(), "a", Scope::Both).unwrap());
    let mut legacy = base.clone();
    legacy.body.data.use_cc0_mannequin = false;
    assert!(legacy.validate().is_ok());
    let legacy = ProductDocument::from_json(&legacy.to_json_pretty().unwrap()).unwrap();
    let Compilation::Legacy { recipe, .. } = compile_product(&legacy).unwrap() else {
        panic!("legacy import flag must not disable the bundled body")
    };
    assert!(!recipe.pose.use_cc0_mannequin && recipe.uses_bundled_cc0());
    let direct = generate_stocking_assets(&recipe).lod0;
    let legacy = Session::new(Wardrobe::new(legacy, "a", Scope::Both).unwrap());
    let reopened = Session::from_json(&legacy.to_json_pretty().unwrap()).unwrap();
    // The import-only field is actually absent from legacy Recipe JSON;
    // existing serializer and Recipe defaults must remain unchanged.
    let ordinary = serde_json::to_value(&recipe).unwrap();
    assert!(ordinary["pose"].get("use_cc0_mannequin").is_none());
    let cold = PreviewCache::default().render(&reopened).unwrap();
    assert_eq!(cold.generated, ["a"]);
    same_mesh(&direct, &cold.frame.layers[0].1);
    let mut warm = PreviewCache::default();
    let old = warm.render(&positive).unwrap();
    let first = warm.render(&legacy).unwrap();
    assert_eq!(first.generated, ["a"]);
    assert!(!first.composition_hit && !Arc::ptr_eq(&old.frame, &first.frame));
    same_mesh(&direct, &first.frame.layers[0].1);
    assert_eq!(first.frame.sha256, cold.frame.sha256);
    assert_unchanged_hot(&mut warm, &reopened, &first, &["a"]);
    // A valid in-memory signed-zero style preserves actual input bits even
    // though the historical compact wire omits these visual defaults. Use
    // the same import flag/body/product as the positive-zero baseline so a
    // different mesh-key result truly exercises the complete recipe data.
    let mut signed = base;
    signed.scene.style.macro_dof = -0.;
    signed.scene.style.bloom_strength = -0.;
    signed.scene.style.flyaway_fuzz = -0.;
    signed.scene.style.env_hdri_rotation_deg = -0.;
    assert!(signed.validate().is_ok());
    let Compilation::Legacy { recipe, .. } = compile_product(&signed).unwrap() else {
        panic!("signed zero style is valid")
    };
    for actual in [
        recipe.style.macro_dof,
        recipe.style.bloom_strength,
        recipe.style.flyaway_fuzz,
        recipe.style.env_hdri_rotation_deg,
    ] {
        assert_eq!(actual.to_bits(), (-0_f32).to_bits());
    }
    let ordinary_signed = serde_json::to_value(&recipe).unwrap();
    for name in [
        "macro_dof",
        "bloom_strength",
        "flyaway_fuzz",
        "env_hdri_rotation_deg",
        "env_hdri_exposure",
    ] {
        assert!(ordinary_signed["style"].get(name).is_none());
    }
    let signed = Session::new(Wardrobe::new(signed, "a", Scope::Both).unwrap());
    let signed_cold = PreviewCache::default().render(&signed).unwrap();
    let signed_warm = warm.render(&signed).unwrap();
    assert_eq!(signed_warm.generated, ["a"]);
    assert!(!signed_warm.composition_hit);
    assert!(!Arc::ptr_eq(
        &old.frame.layers[0].1,
        &signed_warm.frame.layers[0].1
    ));
    same_mesh(
        &generate_stocking_assets(&recipe).lod0,
        &signed_warm.frame.layers[0].1,
    );
    same_mesh(
        &signed_cold.frame.layers[0].1,
        &signed_warm.frame.layers[0].1,
    );
    assert_unchanged_hot(&mut warm, &signed, &signed_warm, &["a"]);
    let positive_again = warm.render(&positive).unwrap();
    assert_eq!(positive_again.hits, ["a"]);
    assert!(
        positive_again.generated.is_empty()
            && Arc::ptr_eq(&positive_again.frame.layers[0].1, &old.frame.layers[0].1)
    );
    println!(
        "legacy import false actual {:?} {}V/{}T warm/cold parity; signed-zero style distinct structural mesh key with direct parity",
        direct.name,
        direct.vertex_count(),
        direct.tri_count()
    );
}
