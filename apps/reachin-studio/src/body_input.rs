use std::path::{Path, PathBuf};

use reachin_core::{
    BodyInputOrientation, BodyInputUnits, BuiltinMannequin, ExternalBodyInput, Recipe,
};

use serde::{Deserialize, Serialize};

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct BodyInputDraft {
    pub orientation: Option<BodyInputOrientation>,
    pub units: Option<BodyInputUnits>,
}

impl BodyInputDraft {
    pub fn from_recipe(recipe: &Recipe) -> Self {
        match recipe.body_input {
            Some(input) => Self {
                orientation: Some(input.orientation),
                units: Some(input.units),
            },
            None => Self::default(),
        }
    }

    pub fn choose_orientation(mut self, orientation: Option<BodyInputOrientation>) -> Self {
        self.orientation = orientation;
        if orientation.is_none() {
            self.units = None;
        }
        self
    }

    pub fn choose_units(mut self, units: BodyInputUnits) -> Self {
        if self.orientation.is_some() {
            self.units = Some(units);
        }
        self
    }

    fn selection(self) -> Result<Option<ExternalBodyInput>, &'static str> {
        match (self.orientation, self.units) {
            (None, None) => Ok(None),
            (Some(orientation), Some(units)) => Ok(Some(ExternalBodyInput { orientation, units })),
            _ => Err("请先选择完整的轴向与单位"),
        }
    }

    pub fn can_apply(self, recipe: &Recipe) -> bool {
        has_external_path(recipe) && self.selection().is_ok()
    }

    /// Selecting draft values must never trigger a body reload; only this
    /// explicit apply mutates the recipe. Reapplying the same value is a retry.
    pub fn apply(self, recipe: &mut Recipe) -> Result<(), &'static str> {
        if !has_external_path(recipe) {
            return Err("请先导入外部人台");
        }
        recipe.body_input = self.selection()?;
        Ok(())
    }
}

pub(crate) fn has_external_path(recipe: &Recipe) -> bool {
    recipe
        .body_mesh_path
        .as_deref()
        .is_some_and(|p| !p.trim().is_empty())
}

pub(crate) fn external_selected(recipe: &Recipe) -> bool {
    recipe.body_mesh_path.is_some() || recipe.body_mesh_required || recipe.body_input.is_some()
}

pub(crate) fn set_external_path(recipe: &mut Recipe, path: String) {
    recipe.body_mesh_path = Some(path);
}

pub(crate) fn select_builtin(recipe: &mut Recipe, mannequin: BuiltinMannequin) {
    recipe.pose.mannequin = mannequin;
    recipe.body_mesh_path = None;
    recipe.body_mesh_required = false;
    recipe.body_input = None;
}

/// Scan gitignored `local_mannequins/` folders (CWD and next to executable)
/// for locally exported UE 5.9 / Blender `.glb` or `.obj` mannequins.
pub(crate) fn scan_local_mannequins() -> Vec<PathBuf> {
    let mut dirs = vec![PathBuf::from("local_mannequins")];
    if let Ok(exe) = std::env::current_exe()
        && let Some(parent) = exe.parent()
    {
        dirs.push(parent.join("local_mannequins"));
    }
    scan_local_mannequins_in(&dirs)
}

fn scan_local_mannequins_in(dirs: &[PathBuf]) -> Vec<PathBuf> {
    let mut out = Vec::new();
    for dir in dirs {
        let Ok(entries) = std::fs::read_dir(dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if !path.is_file() {
                continue;
            }
            let ext = path
                .extension()
                .and_then(|e| e.to_str())
                .map(|e| e.to_ascii_lowercase());
            if matches!(ext.as_deref(), Some("glb" | "obj")) {
                let is_dup = out.iter().any(|existing: &PathBuf| {
                    same_canonical(existing, &path)
                });
                if !is_dup {
                    out.push(path);
                }
            }
        }
    }
    out.sort_by(|a, b| {
        let an = a.file_name().and_then(|n| n.to_str()).unwrap_or_default();
        let bn = b.file_name().and_then(|n| n.to_str()).unwrap_or_default();
        an.to_ascii_lowercase().cmp(&bn.to_ascii_lowercase())
    });
    out
}

fn same_canonical(a: &Path, b: &Path) -> bool {
    match (std::fs::canonicalize(a), std::fs::canonicalize(b)) {
        (Ok(ca), Ok(cb)) => ca == cb,
        _ => a == b,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use BodyInputOrientation::*;
    use BodyInputUnits::*;

    #[test]
    fn auto_and_incomplete_drafts_never_guess_or_edit_recipe() {
        let mut recipe = Recipe::default();
        assert!(!external_selected(&recipe));
        let auto = BodyInputDraft::from_recipe(&recipe);
        assert!(!auto.can_apply(&recipe));
        assert!(auto.apply(&mut recipe).is_err());
        assert!(recipe.body_input.is_none());

        set_external_path(&mut recipe, "external.obj".into());
        let initial = recipe.clone();
        assert!(auto.can_apply(&recipe));
        assert_eq!(auto.choose_units(Mm), auto);
        for orientation in [YUpPositiveZ, YUpNegativeZ, ZUpPositiveY, ZUpNegativeY] {
            let axes = auto.choose_orientation(Some(orientation));
            assert!(!axes.can_apply(&recipe));
            assert!(axes.apply(&mut recipe).is_err());
            assert_eq!(recipe, initial);
            for units in [M, Dm, Cm, Mm] {
                let mut target = recipe.clone();
                let draft = axes.choose_units(units);
                assert!(draft.can_apply(&target));
                assert_eq!(target, initial);
                draft.apply(&mut target).unwrap();
                assert_eq!(
                    target.body_input,
                    Some(ExternalBodyInput { orientation, units })
                );
                assert_eq!(BodyInputDraft::from_recipe(&target), draft);
                draft.apply(&mut target).unwrap();
                assert_eq!(
                    target.body_input,
                    Some(ExternalBodyInput { orientation, units })
                );
                assert_eq!(target.body_mesh_path.as_deref(), Some("external.obj"));
            }
        }
    }

    #[test]
    fn configured_replay_reimport_reset_and_builtin_are_deliberate() {
        let input = ExternalBodyInput {
            orientation: ZUpPositiveY,
            units: Mm,
        };
        let recipe = Recipe {
            body_mesh_required: true,
            body_input: Some(input),
            ..Recipe::default()
        };
        let saved = recipe.to_json_pretty().unwrap();
        let mut recipe = Recipe::from_json(&saved).unwrap();
        let draft = BodyInputDraft::from_recipe(&recipe);
        assert!(external_selected(&recipe));
        assert!(!has_external_path(&recipe));
        assert!(!draft.can_apply(&recipe));
        assert!(draft.apply(&mut recipe).is_err());

        set_external_path(&mut recipe, "first.glb".into());
        assert_eq!(recipe.body_input, Some(input));
        assert!(draft.can_apply(&recipe));
        let modified = draft.choose_orientation(Some(YUpNegativeZ));
        assert_eq!(modified.units, Some(Mm));
        assert_eq!(recipe.body_input, Some(input));
        set_external_path(&mut recipe, "second.obj".into());
        assert_eq!(BodyInputDraft::from_recipe(&recipe), draft);

        let auto = draft.choose_orientation(None);
        assert_eq!(auto, BodyInputDraft::default());
        assert_eq!(recipe.body_input, Some(input));
        auto.apply(&mut recipe).unwrap();
        assert!(recipe.body_input.is_none());
        assert!(serde_json::to_value(&recipe).unwrap().get("body_input").is_none());

        draft.apply(&mut recipe).unwrap();
        for mannequin in BuiltinMannequin::ALL {
            let mut builtin = recipe.clone();
            select_builtin(&mut builtin, mannequin);
            assert_eq!(builtin.pose.mannequin, mannequin);
            assert!(!external_selected(&builtin));
            assert!(!has_external_path(&builtin));
            assert!(builtin.body_input.is_none());
            assert!(!draft.can_apply(&builtin));
        }
    }

    #[test]
    fn empty_path_is_not_an_editable_external_body() {
        let mut recipe = Recipe::default();
        set_external_path(&mut recipe, "  ".into());
        assert!(external_selected(&recipe));
        assert!(!has_external_path(&recipe));
        let draft = BodyInputDraft::default()
            .choose_orientation(Some(YUpPositiveZ))
            .choose_units(M);
        assert!(draft.apply(&mut recipe).is_err());
        assert!(recipe.body_input.is_none());
    }

    #[test]
    fn scan_local_mannequins_filters_and_dedups() {
        let dir = std::env::temp_dir().join(format!("reachin_local_mq_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("quinn.glb"), b"stub").unwrap();
        std::fs::write(dir.join("BlenderBody.OBJ"), b"stub").unwrap();
        std::fs::write(dir.join("ignore.txt"), b"stub").unwrap();
        let found = scan_local_mannequins_in(&[dir.clone(), dir.clone()]);
        assert_eq!(found.len(), 2);
        assert_eq!(
            found[0].file_name().unwrap().to_str().unwrap(),
            "BlenderBody.OBJ"
        );
        assert_eq!(
            found[1].file_name().unwrap().to_str().unwrap(),
            "quinn.glb"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }
}
