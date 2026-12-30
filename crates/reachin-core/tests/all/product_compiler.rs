use reachin_core::{
    BodyInputOrientation, BodyInputUnits, BuiltinMannequin, CutType, ExternalBodyInput,
    GarmentClass, LightingPreset, PRESETS, PresetCutDefaults, Recipe, StyleProfile, create_design,
    product::{Knit, ProductDocument, RestPattern},
    product_compiler::{
        BodyBinding, Capability, Compilation, CompilerReport, DiagnosticCode, compile_product,
    },
};

const BLACK: &str = include_str!("../../../../validation/asset-v1/black.rsk.json");
const PLAIN: &str = include_str!("../../../../validation/product-v1/plain-cotton.json");
const TERRY: &str = include_str!("../../../../validation/product-v1/thick-terry.json");
const PLATING: &str = include_str!("../../../../validation/product-v1/cotton-plating.json");

fn legacy(document: &ProductDocument) -> (Recipe, CompilerReport) {
    let Compilation::Legacy { recipe, report } = compile_product(document).unwrap() else {
        panic!("expected a checked legacy route")
    };
    assert_eq!(report.solver_input, Capability::LegacyInputAvailable);
    assert_eq!(report.geometry_input, Capability::LegacyInputAvailable);
    assert_eq!(report.material_input, Capability::LegacyInputAvailable);
    assert!(report.diagnostics.is_empty());
    assert_eq!(report.hosts.cli_product_document, Capability::LegacyInputAvailable);
    for host in [
        report.hosts.studio_product_document,
        report.hosts.blender_product_document,
        report.hosts.unreal_product_document,
    ] {
        assert_eq!(host, Capability::NotIntegrated);
    }
    (*recipe, report)
}

fn unsupported(document: &ProductDocument) -> CompilerReport {
    let Compilation::Unsupported(report) = compile_product(document).unwrap() else {
        panic!("unsupported product must not yield a Recipe")
    };
    assert_eq!(report.hosts.cli_product_document, report.solver_input);
    report
}

#[test]
fn legacy_presets_and_recipes_preserve_exact_solver_input() {
    for preset in PRESETS {
        for cut in [PresetCutDefaults::BundledCc0, PresetCutDefaults::Nominal] {
            let recipe = create_design(Some(preset.id), cut).unwrap();
            let document = ProductDocument::from_recipe(preset.id, recipe.clone()).unwrap();
            let (actual, _) = legacy(&document);
            assert_eq!(actual, recipe);
            assert_eq!(actual.to_json_pretty().unwrap(), recipe.to_json_pretty().unwrap());
        }
    }
    for input in [
        BLACK,
        include_str!("../../../../validation/asset-v1/mist-tangent97.rsk.json"),
        include_str!("../../../../validation/asset-v1/charcoal-tangent97.rsk.json"),
        include_str!("../../../../validation/comparison-v1/light_matte_sheer.rsk.json"),
        include_str!("../../../../validation/comparison-v1/narrow_gloss_sheer.rsk.json"),
        include_str!("../../../reachin-cli/tests/fixtures/explicit-legacy-decoration.rsk.json"),
    ] {
        let document = ProductDocument::migrate_json("fixture", input).unwrap();
        let (recovered, _) = legacy(&document);
        assert_eq!(recovered, Recipe::from_json(input).unwrap());
    }
}

#[test]
fn same_product_can_rebind_to_all_three_bundled_body_identities() {
    let template = ProductDocument::migrate_json("catalog/black", BLACK).unwrap();
    let (_, original) = legacy(&template);
    let mut bindings = std::collections::HashSet::new();
    for mannequin in BuiltinMannequin::ALL {
        let mut document = template.clone();
        document.body.data.mannequin = mannequin;
        document.body.key.revision += 1;
        document.instance.data.body = document.body.key.clone();
        let (recipe, report) = legacy(&document);
        assert_eq!(recipe.pose.mannequin, mannequin);
        assert_eq!(
            report.body_binding,
            BodyBinding::Bundled { mannequin, manifest_id: mannequin.id() }
        );
        assert_eq!(report.dependencies.product_definition, original.dependencies.product_definition);
        assert_eq!(report.dependencies.material_structure, original.dependencies.material_structure);
        assert_eq!(report.dependencies.scene, original.dependencies.scene);
        assert_eq!(report.dependencies.export_options, original.dependencies.export_options);
        assert_ne!(report.dependencies.complete_document, original.dependencies.complete_document);
        assert!(bindings.insert(report.dependencies.wear_binding));
        assert_eq!(document.product, template.product);
        assert_eq!(document.material, template.material);
    }
    assert_eq!(bindings.len(), 3);
}

#[test]
fn reuse_unfitted_material_structure_across_short_and_long_products() {
    let long = Recipe::from_json(BLACK).unwrap();
    let mut short = long.clone();
    short.silhouette.cut_type = CutType::Ankle;
    short.silhouette.s_end = CutType::Ankle.default_s_end();
    short.industrial.relaxed_length_mm = 220.0;
    short.industrial.relaxed_circumference_mm = 210.0;
    let long_doc = ProductDocument::from_recipe("catalog/long", long.clone()).unwrap();
    let short_doc = ProductDocument::from_recipe("catalog/short", short.clone()).unwrap();
    let (long_result, a) = legacy(&long_doc);
    let (short_result, b) = legacy(&short_doc);
    assert_eq!(long_result, long);
    assert_eq!(short_result, short);
    assert_ne!(long_doc.material.key, short_doc.material.key);
    assert_eq!(a.dependencies.material_structure, b.dependencies.material_structure);
    assert_ne!(a.dependencies.product_definition, b.dependencies.product_definition);
    assert_ne!(a.dependencies.complete_document, b.dependencies.complete_document);

    // Typed fabric can share an authored structure even when neither
    // product can be compiled into the legacy solver.
    let mut cotton = ProductDocument::from_json(PLAIN).unwrap();
    cotton.material.data = serde_json::from_str(PLATING).unwrap();
    let a = unsupported(&cotton).dependencies;
    let RestPattern::Nominal { length_mm, .. } = &mut cotton.rest_pattern.data else {
        panic!("expected nominal rest dimensions")
    };
    *length_mm = 200.0;
    let b = unsupported(&cotton).dependencies;
    assert_eq!(a.material_structure, b.material_structure);
    assert_ne!(a.product_definition, b.product_definition);
}

#[test]
fn scene_and_export_domains_change_independently_from_material_structure() {
    let template = ProductDocument::migrate_json("fixture", BLACK).unwrap();
    let (_, baseline) = legacy(&template);
    let base = baseline.dependencies;
    let mut changed = template.clone();
    changed.scene.style.lighting = LightingPreset::WarmRim;
    changed.scene.style.profile = StyleProfile::AnimeNpr;
    changed.scene.style.rim_strength = 0.25;
    let (recipe, report) = legacy(&changed);
    assert_eq!(recipe.style.profile, StyleProfile::AnimeNpr);
    let scene = report.dependencies;
    assert_eq!(scene.material_structure, base.material_structure);
    assert_eq!(scene.product_definition, base.product_definition);
    assert_eq!(scene.wear_binding, base.wear_binding);
    assert_eq!(scene.export_options, base.export_options);
    assert_ne!(scene.scene, base.scene);
    assert_ne!(scene.complete_document, base.complete_document);

    let mut changed = template.clone();
    changed.export.macro_resolution = 1024;
    changed.export.export_lods = false;
    let (recipe, report) = legacy(&changed);
    assert_eq!(recipe.export, changed.export);
    let export = report.dependencies;
    assert_eq!(export.material_structure, base.material_structure);
    assert_eq!(export.product_definition, base.product_definition);
    assert_eq!(export.wear_binding, base.wear_binding);
    assert_eq!(export.scene, base.scene);
    assert_ne!(export.export_options, base.export_options);
    assert_ne!(export.complete_document, base.complete_document);
}

#[test]
fn material_content_changes_are_not_hidden_by_unchanged_resource_ids() {
    let mut document = ProductDocument::migrate_json("fixture", BLACK).unwrap();
    let (_, original) = legacy(&document);
    let Knit::Legacy(textile) = &mut document.knit.data else {
        panic!("expected legacy textile")
    };
    textile.denier = 25.0;
    let (_, changed) = legacy(&document);
    assert_ne!(changed.dependencies.material_structure, original.dependencies.material_structure);
    assert_ne!(changed.dependencies.product_definition, original.dependencies.product_definition);
    assert_ne!(changed.dependencies.complete_document, original.dependencies.complete_document);
    assert_eq!(changed.dependencies.wear_binding, original.dependencies.wear_binding);
    assert_eq!(changed.dependencies.scene, original.dependencies.scene);
    assert_eq!(changed.dependencies.export_options, original.dependencies.export_options);
}

#[test]
fn nominal_and_typed_products_have_locatable_unsupported_diagnostics_no_legacy_input() {
    for input in [PLAIN, TERRY] {
        let document = ProductDocument::from_json(input).unwrap();
        let report = unsupported(&document);
        assert_eq!(report.solver_input, Capability::Unsupported);
        assert_eq!(report.geometry_input, Capability::Unsupported);
        assert_eq!(report.material_input, Capability::Unsupported);
        for (code, path) in [
            (DiagnosticCode::UnsupportedMaterial, "/material/data"),
            (DiagnosticCode::UnsupportedKnit, "/knit/data"),
            (DiagnosticCode::UnsupportedCraft, "/craft/data"),
            (DiagnosticCode::UnsupportedRestPattern, "/rest_pattern/data"),
            (DiagnosticCode::UnsupportedWearState, "/wear_state/data"),
        ] {
            assert!(report.diagnostics.iter().any(|d| d.code == code && d.path == path));
        }
    }
    let mut document = ProductDocument::from_json(PLAIN).unwrap();
    document.material.data = serde_json::from_str(PLATING).unwrap();
    let report = unsupported(&document);
    assert!(report.document_capabilities.typed_fabric);
    assert_eq!(report.solver_input, Capability::Unsupported);
    assert!(report.diagnostics.iter().any(|d| d.code == DiagnosticCode::UnsupportedMaterial));
}

#[test]
fn nonstocking_legacy_shape_cannot_silently_map_to_stockings() {
    let mut document = ProductDocument::migrate_json("fixture", BLACK).unwrap();
    document.product.data.garment_class = GarmentClass::Sleeve;
    assert!(document.validate().unwrap().legacy_recipe_roundtrip);
    let report = unsupported(&document);
    assert_eq!(report.geometry_input, Capability::Unsupported);
    assert!(report.diagnostics.iter().any(|d| d.code == DiagnosticCode::UnsupportedGarmentClass
        && d.path == "/product/data/garment_class"));
}

#[test]
fn external_body_requests_require_resolution_instead_of_bundled_fallback() {
    let template = ProductDocument::migrate_json("fixture", BLACK).unwrap();
    for path in ["/body/data/mesh_path", "/body/data/mesh_required", "/body/data/input"] {
        let mut document = template.clone();
        match path {
            "/body/data/mesh_path" => document.body.data.mesh_path = Some("unresolved.obj".into()),
            "/body/data/mesh_required" => document.body.data.mesh_required = true,
            _ => {
                document.body.data.input = Some(ExternalBodyInput {
                    orientation: BodyInputOrientation::YUpPositiveZ,
                    units: BodyInputUnits::M,
                })
            }
        }
        let report = unsupported(&document);
        assert_eq!(report.solver_input, Capability::RequiresExternalBody);
        assert_eq!(report.geometry_input, Capability::RequiresExternalBody);
        assert_eq!(report.material_input, Capability::LegacyInputAvailable);
        assert_eq!(report.body_binding, BodyBinding::ExternalUnresolved);
        assert!(report.diagnostics.iter().any(|d| d.code == DiagnosticCode::ExternalBodyRequired
            && d.path == path));
    }
    // This retired legacy switch is preserved verbatim but does not select an
    // external mesh when the old body-source fields are absent.
    let mut document = template;
    document.body.data.use_cc0_mannequin = false;
    let (recipe, report) = legacy(&document);
    assert!(!recipe.pose.use_cc0_mannequin);
    assert!(matches!(report.body_binding, BodyBinding::Bundled { .. }));
}

#[test]
fn invalid_direct_documents_are_rejected_before_capabilities_or_fingerprints() {
    let template = ProductDocument::migrate_json("fixture", BLACK).unwrap();
    let mut broken = template.clone();
    let Knit::Legacy(textile) = &mut broken.knit.data else {
        panic!("expected legacy textile")
    };
    textile.denier = f32::NAN;
    assert!(compile_product(&broken).unwrap_err().contains("invalid ProductDocument"));
    let mut broken = template.clone();
    let Knit::Legacy(textile) = &mut broken.knit.data else {
        panic!("expected legacy textile")
    };
    textile.specular_roughness_override = Some(2.0);
    assert!(compile_product(&broken).is_err());
    let mut broken = template.clone();
    broken.scene.style.rim_strength = f32::INFINITY;
    assert!(compile_product(&broken).is_err());
    let mut broken = template.clone();
    broken.instance.data.body.revision += 1;
    assert!(compile_product(&broken).unwrap_err().contains("unresolved body"));
    let mut broken = template;
    broken.version += 1;
    assert!(compile_product(&broken).unwrap_err().contains("unsupported product version"));
}

#[test]
fn report_fingerprints_are_deterministic_on_checked_roundtrip_and_domain_separated() {
    let document = ProductDocument::migrate_json("fixture", BLACK).unwrap();
    let copy = ProductDocument::from_json(&document.to_json_pretty().unwrap()).unwrap();
    let (_, original) = legacy(&document);
    let (_, restored) = legacy(&copy);
    assert_eq!(original, restored);
    let fp = &original.dependencies;
    let digests = [
        &fp.product_definition, &fp.material_structure, &fp.wear_binding,
        &fp.scene, &fp.export_options, &fp.complete_document,
    ];
    assert!(digests.iter().all(|s| s.len() == 64 && s.bytes().all(|c|
        c.is_ascii_digit() || (b'a'..=b'f').contains(&c))));
    assert_eq!(digests.into_iter().collect::<std::collections::HashSet<_>>().len(), 6);
}
