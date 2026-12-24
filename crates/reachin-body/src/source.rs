use std::{
    path::PathBuf,
    sync::{Arc, OnceLock},
};

use reachin_core::{ExternalBodyInput, Recipe};

use crate::{BodyProfile, ImportedBodyMesh, ReferenceMannequin};

const CC0_MANNEQUIN: &str = include_str!("../assets/mannequins/cc0_female_lower.obj");
static BUNDLED_BODY: OnceLock<Result<Arc<ImportedBodyMesh>, String>> = OnceLock::new();

pub type SharedBodyProfile = Arc<dyn BodyProfile + Send + Sync>;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BodySource {
    External(PathBuf),
    ExternalConfigured(PathBuf, ExternalBodyInput),
    BundledCc0,
    Procedural,
}

impl BodySource {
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
            None if recipe.pose.use_cc0_mannequin => Ok(Self::BundledCc0),
            None => Ok(Self::Procedural),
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
            Self::BundledCc0 => bundled_cc0_mannequin()?.clone(),
            Self::Procedural => Arc::new(ReferenceMannequin::new()),
        };
        Ok(profile)
    }

    pub fn is_external(&self) -> bool {
        matches!(self, Self::External(_) | Self::ExternalConfigured(..))
    }

    pub fn manifest_id(&self) -> &'static str {
        match self {
            Self::External(_) | Self::ExternalConfigured(..) => "external",
            Self::BundledCc0 => "builtin_cc0_female_lower",
            Self::Procedural => "builtin_reference_mannequin",
        }
    }
}

pub(crate) fn bundled_cc0_mannequin() -> Result<&'static Arc<ImportedBodyMesh>, String> {
    BUNDLED_BODY
        .get_or_init(|| {
            ImportedBodyMesh::from_obj(CC0_MANNEQUIN)
                .map(Arc::new)
                .map_err(|err| format!("load bundled CC0 mannequin failed: {err}"))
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
        assert!(BodySource::from_recipe(&recipe).unwrap_err().contains("external mannequin"));
        recipe.body_mesh_path = Some("body.obj".into());
        let source = BodySource::from_recipe(&recipe).unwrap();
        assert_eq!(source, BodySource::ExternalConfigured("body.obj".into(), input));
        assert!(source.is_external());
        assert_eq!(source.manifest_id(), "external");
        recipe.body_input.as_mut().unwrap().units = reachin_core::BodyInputUnits::Cm;
        assert_ne!(source, BodySource::from_recipe(&recipe).unwrap());
        recipe.body_input = None;
        assert_ne!(source, BodySource::from_recipe(&recipe).unwrap());
    }

    #[test]
    fn selects_explicit_body_before_bundled_or_procedural() {
        let mut recipe = Recipe::default();
        assert_eq!(BodySource::from_recipe(&recipe), Ok(BodySource::BundledCc0));

        recipe.pose.use_cc0_mannequin = false;
        assert_eq!(BodySource::from_recipe(&recipe), Ok(BodySource::Procedural));

        recipe.body_mesh_path = Some("synthetic lower body.obj".into());
        recipe.body_mesh_required = true;
        for use_cc0 in [false, true] {
            recipe.pose.use_cc0_mannequin = use_cc0;
            assert_eq!(
                BodySource::from_recipe(&recipe),
                Ok(BodySource::External("synthetic lower body.obj".into()))
            );
        }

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
