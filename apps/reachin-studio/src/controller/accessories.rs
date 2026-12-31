//! Pure-Rust accessory authoring, socket attachment, and kit persistence methods
//! on `StudioController` (zero NSH dependencies).

use std::path::Path;

use reachin_core::{
    AccessoryAnchor, AccessoryItem, AccessoryKind, AccessoryKit, AccessoryMaterial, ParentSocket,
    find_accessory_kit,
};
use serde::{Deserialize, Serialize};

use super::StudioController;

#[allow(dead_code)]
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct AccessoryUiMeta {
    pub id: String,
    pub is_compound: bool,
    pub effective_hardware_material: AccessoryMaterial,
}

impl AccessoryUiMeta {
    pub fn from_items(items: &[AccessoryItem]) -> Vec<Self> {
        items
            .iter()
            .map(|item| Self {
                id: item.id.clone(),
                is_compound: item.kind.is_compound(),
                effective_hardware_material: item.effective_hardware_material(),
            })
            .collect()
    }
}

pub fn accessory_kit_label(id: &str) -> &'static str {
    match id {
        "french_garter" => "法式吊袜带",
        "tech_harness_chain" => "机能腿环链",
        "lolita_frill_bow" => "洛丽塔花边结",
        "ballet_lacing" => "芭蕾交叉系带",
        _ => "配饰方案",
    }
}

pub fn next_accessory_id(items: &[AccessoryItem]) -> String {
    let mut n = items.len() + 1;
    loop {
        let cand = format!("acc_{n}");
        if !items.iter().any(|i| i.id == cand) {
            return cand;
        }
        n += 1;
    }
}

impl StudioController {
    pub fn set_keep_accessories_on_preset(&mut self, keep: bool) {
        self.keep_accessories_on_preset = keep;
    }

    pub fn select_accessory(&mut self, id: Option<String>) {
        self.selected_accessory = id.clone();
        {
            let mut guard = self.shared.lock().unwrap_or_else(|e| e.into_inner());
            guard.set_selected_accessory(id);
        }
        self.waker.wake();
    }

    pub fn apply_accessory_kit(&mut self, id: &str) -> bool {
        let Some(kit) = find_accessory_kit(id) else {
            return false;
        };
        let first = kit.accessories.first().map(|a| a.id.clone());
        let accessories = kit.accessories;
        self.mutate(move |rc| rc.accessories = accessories.clone());
        self.select_accessory(first);
        self.export_status = format!("已应用配饰方案：{}", accessory_kit_label(id));
        true
    }

    pub fn clear_accessories(&mut self) {
        self.mutate(|rc| rc.accessories.clear());
        self.select_accessory(None);
    }

    pub fn add_accessory(&mut self, kind: AccessoryKind, item_name: &str) -> String {
        let new_id = next_accessory_id(&self.recipe.accessories);
        let id_clone = new_id.clone();
        let mut item = AccessoryItem::new(new_id, item_name, kind);
        // Auto-attach a fresh ornament to the currently selected accessory when helpful.
        if matches!(
            item.kind,
            AccessoryKind::BowRibbon { .. }
                | AccessoryKind::Hardware { .. }
                | AccessoryKind::Charm { .. }
        ) && let Some(sel) = self.selected_accessory.clone()
            && self.recipe.accessories.iter().any(|a| a.id == sel)
        {
            let sock = match self
                .recipe
                .accessories
                .iter()
                .find(|a| a.id == sel)
                .map(|a| &a.kind)
            {
                Some(AccessoryKind::GarterBelt { .. }) => ParentSocket::ClipFront,
                Some(AccessoryKind::Hardware { .. }) | Some(AccessoryKind::BowRibbon { .. }) => {
                    ParentSocket::Bottom
                }
                _ => ParentSocket::Front,
            };
            item.anchor = AccessoryAnchor::AttachTo {
                parent_id: sel,
                socket: sock,
                offset_s: 0.0,
                offset_theta_deg: 0.0,
                normal_offset: 0.002,
            };
        }
        self.mutate(move |rc| rc.accessories.push(item.clone()));
        self.select_accessory(Some(id_clone.clone()));
        id_clone
    }

    pub fn duplicate_accessory(&mut self, id: &str) -> Option<String> {
        let orig = self.recipe.accessories.iter().find(|a| a.id == id)?.clone();
        let new_id = next_accessory_id(&self.recipe.accessories);
        let mut copy = orig;
        copy.id = new_id.clone();
        copy.name = format!("{} 副本", copy.name);
        self.mutate(move |rc| rc.accessories.push(copy.clone()));
        self.select_accessory(Some(new_id.clone()));
        Some(new_id)
    }

    pub fn delete_accessory(&mut self, id: &str) -> bool {
        let target = id.to_owned();
        let existed = self.recipe.accessories.iter().any(|a| a.id == target);
        if !existed {
            return false;
        }
        let retain_id = target.clone();
        self.mutate(move |rc| rc.accessories.retain(|a| a.id != retain_id));
        if self.selected_accessory.as_deref() == Some(target.as_str()) {
            let fallback = self.recipe.accessories.first().map(|a| a.id.clone());
            self.select_accessory(fallback);
        }
        true
    }

    pub fn reorder_accessory(&mut self, id: &str, to_index: usize) -> bool {
        let Some(from_index) = self.recipe.accessories.iter().position(|a| a.id == id) else {
            return false;
        };
        if to_index >= self.recipe.accessories.len() {
            return false;
        }
        if from_index != to_index {
            self.mutate(move |rc| {
                let item = rc.accessories.remove(from_index);
                rc.accessories.insert(to_index, item);
            });
        }
        true
    }

    pub fn update_accessory(&mut self, id: &str, mut f: impl FnMut(&mut AccessoryItem)) {
        let target = id.to_owned();
        self.mutate(move |rc| {
            if let Some(item) = rc.accessories.iter_mut().find(|a| a.id == target) {
                f(item);
            }
        });
    }

    pub fn load_accessory_kit_json(
        &mut self,
        display_name: &str,
        content: &str,
    ) -> Result<(), String> {
        match AccessoryKit::from_json(content) {
            Ok(kit) => {
                let first = kit.accessories.first().map(|a| a.id.clone());
                let accessories = kit.accessories;
                self.mutate(move |rc| rc.accessories = accessories.clone());
                self.select_accessory(first);
                self.export_status = format!("已加载配饰方案：{display_name}");
                Ok(())
            }
            Err(err) => {
                let msg = format!("配饰方案格式错误：{err}");
                self.export_status = msg.clone();
                Err(msg)
            }
        }
    }

    #[allow(dead_code)]
    pub fn load_accessory_kit_from_path(&mut self, path: &Path) -> Result<(), String> {
        let name = path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("kit")
            .to_owned();
        let content = std::fs::read_to_string(path).map_err(|err| {
            let msg = format!("读取失败：{err}");
            self.export_status = msg.clone();
            msg
        })?;
        self.load_accessory_kit_json(&name, &content)
    }

    #[allow(dead_code)]
    pub fn save_accessory_kit_to_path(&mut self, path: &Path) -> Result<(), String> {
        let kit = AccessoryKit::new("Custom Accessory Kit", self.recipe.accessories.clone());
        let json = kit.to_json_pretty().map_err(|e| {
            let msg = format!("保存失败：{e}");
            self.export_status = msg.clone();
            msg
        })?;
        std::fs::write(path, json).map_err(|e| {
            let msg = format!("保存失败：{e}");
            self.export_status = msg.clone();
            msg
        })?;
        let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("kit");
        self.export_status = format!("已保存配饰方案：{name}");
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ornament_auto_attaches_with_socket_heuristic_and_duplicate_delete_selection() {
        let mut ctrl = StudioController::new_default();
        ctrl.clear_accessories();
        let belt_id = ctrl.add_accessory(AccessoryKind::default_garter_belt(), "吊袜带");
        assert_eq!(ctrl.selected_accessory.as_deref(), Some(belt_id.as_str()));

        // Adding a bow while a GarterBelt is selected attaches to ClipFront
        let bow_id = ctrl.add_accessory(AccessoryKind::default_bow_ribbon(), "蝴蝶结");
        let bow = ctrl
            .recipe
            .accessories
            .iter()
            .find(|a| a.id == bow_id)
            .unwrap();
        assert!(matches!(
            bow.anchor,
            AccessoryAnchor::AttachTo {
                ref parent_id,
                socket: ParentSocket::ClipFront,
                normal_offset,
                ..
            } if parent_id == &belt_id && (normal_offset - 0.002).abs() < 1e-6
        ));

        // Adding a charm while a BowRibbon is selected attaches to Bottom
        let charm_id = ctrl.add_accessory(AccessoryKind::default_charm(), "挂坠");
        let charm = ctrl
            .recipe
            .accessories
            .iter()
            .find(|a| a.id == charm_id)
            .unwrap();
        assert!(matches!(
            charm.anchor,
            AccessoryAnchor::AttachTo {
                ref parent_id,
                socket: ParentSocket::Bottom,
                ..
            } if parent_id == &bow_id
        ));

        // Duplicate appends " 副本" and selects copy
        let copy_id = ctrl.duplicate_accessory(&charm_id).unwrap();
        assert_eq!(ctrl.selected_accessory.as_deref(), Some(copy_id.as_str()));
        let copy = ctrl
            .recipe
            .accessories
            .iter()
            .find(|a| a.id == copy_id)
            .unwrap();
        assert_eq!(copy.name, "挂坠 副本");

        // Deleting selected item falls back to first accessory
        assert!(ctrl.delete_accessory(&copy_id));
        assert_eq!(ctrl.selected_accessory.as_deref(), Some(belt_id.as_str()));
    }

    #[test]
    fn kit_apply_and_preset_keep_accessories_policy() {
        let mut ctrl = StudioController::new_default();
        assert!(ctrl.apply_accessory_kit("french_garter"));
        assert!(!ctrl.recipe.accessories.is_empty());
        assert_eq!(
            ctrl.selected_accessory.as_deref(),
            ctrl.recipe.accessories.first().map(|a| a.id.as_str())
        );
        let kept_count = ctrl.recipe.accessories.len();

        // Preset keeps accessories when keep_accessories_on_preset == true
        ctrl.set_keep_accessories_on_preset(true);
        assert!(ctrl.apply_preset("velvet_120d_matte"));
        assert_eq!(ctrl.recipe.accessories.len(), kept_count);
        assert_eq!(ctrl.active_preset.as_deref(), Some("velvet_120d_matte"));

        // Preset clears selection & replaces accessories when keep_accessories_on_preset == false
        ctrl.set_keep_accessories_on_preset(false);
        assert!(ctrl.apply_preset("sheer_20d_black"));
        assert!(ctrl.selected_accessory.is_none());

        // Path save & reload roundtrip
        let path = std::env::temp_dir().join(format!("reachin_acc_kit_{}.json", std::process::id()));
        assert!(ctrl.apply_accessory_kit("french_garter"));
        let expected = ctrl.recipe.accessories.clone();
        ctrl.save_accessory_kit_to_path(&path).unwrap();
        ctrl.clear_accessories();
        assert!(ctrl.recipe.accessories.is_empty());
        ctrl.load_accessory_kit_from_path(&path).unwrap();
        assert_eq!(ctrl.recipe.accessories, expected);
        let _ = std::fs::remove_file(&path);
    }
}
