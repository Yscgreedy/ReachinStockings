use std::{
    path::PathBuf,
    sync::{Arc, OnceLock},
};

use reachin_core::{BuiltinMannequin, ExternalBodyInput, Recipe};

use crate::{BodyProfile, ImportedBodyMesh};

const CC0_STANDARD: &str = include_str!("../assets/mannequins/cc0_female_lower.obj");
const CC0_GENERIC: &str = include_str!("../assets/mannequins/cc0_female_generic_lower.obj");
const CC0_ATHLETIC: &str = include_str!("../assets/mannequins/cc0_female_athletic_lower.obj");

static BUNDLED_STANDARD: OnceLock<Result<Arc<ImportedBodyMesh>, String>> = OnceLock::new();
static BUNDLED_GENERIC: OnceLock<Result<Arc<ImportedBodyMesh>, String>> = OnceLock::new();
static BUNDLED_ATHLETIC: OnceLock<Result<Arc<ImportedBodyMesh>, String>> = OnceLock::new();

pub type SharedBodyProfile = Arc<dyn BodyProfile + Send + Sync>;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BodySource {
    External(PathBuf),
    ExternalConfigured(PathBuf, ExternalBodyInput),
    Bundled(BuiltinMannequin),
}

impl BodySource {
    pub const BUNDLED_DEFAULT: Self = Self::Bundled(BuiltinMannequin::Cc0FemaleStandard);

    pub fn from_recipe(recipe: &Recipe) -> Result<Self, String> {
        match recipe.body_mesh_path.as_deref() {
            Some(path) if path.trim().is_empty() => Err("external mannequin path is empty".into()),
            Some(path) => match recipe.body_input {
                Some(input) => Ok(Self::ExternalConfigured(PathBuf::from(path), input)),
                None => Ok(Self::External(PathBuf::from(path))),
            },
            None if recipe.body_mesh_required => Err(
                "this recipe requires an external mannequin; pass --body <mesh.obj|mesh.glb> or import it in Studio"
                    .into(),
            ),
            None if recipe.body_input.is_some() => Err(
                "explicit body axes and units require an external mannequin; pass --body <mesh.obj|mesh.glb> or import it in Studio".into(),
            ),
            None => Ok(Self::Bundled(recipe.pose.mannequin)),
        }
    }

    pub fn load(&self) -> Result<SharedBodyProfile, String> {
        let profile: SharedBodyProfile = match self {
            Self::External(path) => Arc::new(
                ImportedBodyMesh::from_file(path)
                    .map_err(|err| format!("load external mannequin failed: {err}"))?,
            ),
            Self::ExternalConfigured(path, input) => Arc::new(
                ImportedBodyMesh::from_file_with_input(path, Some(*input))
                    .map_err(|err| format!("load external mannequin failed: {err}"))?,
            ),
            Self::Bundled(mannequin) => bundled_cc0_mannequin(*mannequin)?.clone(),
        };
        Ok(profile)
    }

    pub fn is_external(&self) -> bool {
        matches!(self, Self::External(_) | Self::ExternalConfigured(..))
    }

    pub fn manifest_id(&self) -> &'static str {
        match self {
            Self::External(_) | Self::ExternalConfigured(..) => "external",
            Self::Bundled(mannequin) => mannequin.id(),
        }
    }
}

pub(crate) fn bundled_cc0_mannequin(
    mannequin: BuiltinMannequin,
) -> Result<&'static Arc<ImportedBodyMesh>, String> {
    let (slot, raw) = match mannequin {
        BuiltinMannequin::Cc0FemaleStandard => (&BUNDLED_STANDARD, CC0_STANDARD),
        BuiltinMannequin::Cc0FemaleGeneric => (&BUNDLED_GENERIC, CC0_GENERIC),
        BuiltinMannequin::Cc0FemaleAthletic => (&BUNDLED_ATHLETIC, CC0_ATHLETIC),
    };
    slot.get_or_init(|| {
        ImportedBodyMesh::from_obj(raw)
            .map(Arc::new)
            .map_err(|err| format!("load bundled CC0 mannequin ({}) failed: {err}", mannequin.id()))
    })
    .as_ref()
    .map_err(Clone::clone)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn configured_source_requires_external_path_and_participates_in_cache_identity() {
        let mut recipe = Recipe::default();
        let input = ExternalBodyInput {
            orientation: reachin_core::BodyInputOrientation::ZUpPositiveY,
            units: reachin_core::BodyInputUnits::Mm,
        };
        recipe.body_input = Some(input);
        assert!(
            BodySource::from_recipe(&recipe)
                .unwrap_err()
                .contains("external mannequin")
        );
        recipe.body_mesh_path = Some("body.obj".into());
        let source = BodySource::from_recipe(&recipe).unwrap();
        assert_eq!(
            source,
            BodySource::ExternalConfigured("body.obj".into(), input)
        );
        assert!(source.is_external());
        assert_eq!(source.manifest_id(), "external");
        recipe.body_input.as_mut().unwrap().units = reachin_core::BodyInputUnits::Cm;
        assert_ne!(source, BodySource::from_recipe(&recipe).unwrap());
        recipe.body_input = None;
        assert_ne!(source, BodySource::from_recipe(&recipe).unwrap());
    }

    #[test]
    fn selects_explicit_body_and_loads_all_builtin_cc0_mannequins() {
        let mut recipe = Recipe::default();
        assert_eq!(
            BodySource::from_recipe(&recipe),
            Ok(BodySource::Bundled(BuiltinMannequin::Cc0FemaleStandard))
        );

        for mannequin in BuiltinMannequin::ALL {
            recipe.pose.mannequin = mannequin;
            let source = BodySource::from_recipe(&recipe).unwrap();
            assert_eq!(source, BodySource::Bundled(mannequin));
            assert_eq!(source.manifest_id(), mannequin.id());
            let body = source.load().expect("bundled CC0 mannequin should load");
            let override_mesh = body
                .preview_mesh_override_with_squish_bands(&[])
                .expect("CC0 mannequin provides override mesh");
            assert!(!override_mesh.0.is_empty(), "{mannequin:?} empty positions");
            assert!(!override_mesh.2.is_empty(), "{mannequin:?} empty indices");
            for weights in &override_mesh.4 {
                let sum: f32 = weights.iter().sum();
                assert!((sum - 1.0).abs() < 1e-3, "{mannequin:?} bad weight sum {sum}");
            }
        }

        // Legacy use_cc0_mannequin=false deserializes cleanly and resolves to built-in CC0.
        let legacy: Recipe = Recipe::from_json(
            &serde_json::to_string(&recipe)
                .unwrap()
                .replace("\"mannequin\":\"cc0_female_athletic\"", "\"use_cc0_mannequin\":false"),
        )
        .unwrap();
        assert_eq!(
            BodySource::from_recipe(&legacy),
            Ok(BodySource::Bundled(BuiltinMannequin::Cc0FemaleStandard))
        );

        recipe.body_mesh_path = Some("synthetic lower body.obj".into());
        recipe.body_mesh_required = true;
        assert_eq!(
            BodySource::from_recipe(&recipe),
            Ok(BodySource::External("synthetic lower body.obj".into()))
        );

        recipe.body_mesh_path = None;
        assert!(
            BodySource::from_recipe(&recipe)
                .unwrap_err()
                .contains("--body")
        );
        recipe.body_mesh_path = Some(" ".into());
        assert!(
            BodySource::from_recipe(&recipe)
                .unwrap_err()
                .contains("empty")
        );
    }
}
