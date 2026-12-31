//! Pure-Rust static wear replay controller (zero NSH / UI framework dependencies).
//! Standalone inspection of verified bind packages — never mutates the viewport `Recipe`.

use std::path::Path;

use reachin_core::leg_override::LegSide;
use reachin_export::wear_targets::{Adjustment, WearSession};
use serde::{Deserialize, Serialize};

pub const INITIAL_WEAR_STATUS: &str = "按资产侧别载入，左右独立保存。";
pub const UNLOADED_WEAR_SUMMARY: &str = "尚未载入";

#[derive(Clone, Copy, Debug)]
pub enum WearAction {
    Open,
    Select(usize),
    Step(isize),
    Edit(Adjustment),
    Command,
    Snapshot,
    Report,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct WearSnapshot {
    pub selected: usize,
    pub paths: [String; 3],
    pub output: String,
    pub command: String,
    pub status: String,
    pub summary: String,
    pub quantities: String,
    pub warnings: String,
    pub loaded: [bool; 2],
}

pub struct WearController {
    slots: [Option<WearSession>; 2],
    selected: usize,
    paths: [String; 3],
    output: String,
    command: String,
    status: String,
    summary: String,
    quantities: String,
    warnings: String,
}

impl Default for WearController {
    fn default() -> Self {
        Self::new()
    }
}

impl WearController {
    pub fn new() -> Self {
        Self {
            slots: [None, None],
            selected: 0,
            paths: std::array::from_fn(|_| String::new()),
            output: String::new(),
            command: String::new(),
            status: INITIAL_WEAR_STATUS.to_owned(),
            summary: UNLOADED_WEAR_SUMMARY.to_owned(),
            quantities: String::new(),
            warnings: String::new(),
        }
    }

    #[allow(dead_code)]
    pub fn selected(&self) -> usize {
        self.selected
    }

    pub fn set_path(&mut self, index: usize, value: String) {
        if let Some(slot) = self.paths.get_mut(index) {
            *slot = value;
        }
    }

    #[allow(dead_code)]
    pub fn set_paths(&mut self, paths: [String; 3]) {
        self.paths = paths;
    }

    pub fn set_output(&mut self, value: String) {
        self.output = value;
    }

    pub fn set_command(&mut self, value: String) {
        self.command = value;
    }

    #[allow(dead_code)]
    pub fn summary(&self) -> &str {
        &self.summary
    }

    #[allow(dead_code)]
    pub fn quantities(&self) -> &str {
        &self.quantities
    }

    #[allow(dead_code)]
    pub fn warnings(&self) -> &str {
        &self.warnings
    }

    pub fn snapshot(&self) -> WearSnapshot {
        WearSnapshot {
            selected: self.selected,
            paths: self.paths.clone(),
            output: self.output.clone(),
            command: self.command.clone(),
            status: self.status.clone(),
            summary: self.summary.clone(),
            quantities: self.quantities.clone(),
            warnings: self.warnings.clone(),
            loaded: [self.slots[0].is_some(), self.slots[1].is_some()],
        }
    }

    pub fn refresh(&mut self) {
        let Some(s) = &self.slots[self.selected] else {
            self.summary = UNLOADED_WEAR_SUMMARY.to_owned();
            self.quantities.clear();
            self.warnings.clear();
            return;
        };
        let (i, n) = s.position();
        let r = s.report();
        let h = &r["fold_handoff"];
        let p = &h["reference_partition"];
        let t = &h["targets"];
        self.summary = format!(
            "{i}/{n} · {} · 高度 {} mm · 扭转 {}°",
            r["effective_id"].as_str().unwrap_or_default(),
            t["wear_height_mm"],
            t["twist_deg"]
        );
        self.quantities = format!(
            "铺展 {} · 堆积预留 {} · 未分配 {} mm",
            p["target_laid_out_reference_mm"],
            p["target_reserved_accumulation_reference_mm"],
            p["target_unassigned_reference_mm"]
        );
        let latest = r["events"].as_array().and_then(|v| v.last());
        self.warnings = if let Some(reason) = latest.and_then(|e| e["reason"].as_str()) {
            format!("已保留上一步 · {reason}")
        } else {
            format!(
                "锚点 {} · 待验证约束 {} · 详见报告",
                h["anchors"].as_array().map_or(0, Vec::len),
                h["pending"].as_array().map_or(0, Vec::len)
            )
        };
    }

    pub fn run(&mut self, action: WearAction) -> Result<&'static str, String> {
        if let WearAction::Select(i) = action {
            if i >= self.slots.len() {
                return Err("无效的资产侧别索引".to_owned());
            }
            self.selected = i;
            return Ok("已切换独立回放");
        }
        if let WearAction::Open = action {
            let s = WearSession::open(
                Path::new(self.paths[0].trim()),
                Path::new(self.paths[1].trim()),
                Path::new(self.paths[2].trim()),
            )?;
            let i = usize::from(s.side() == LegSide::Right);
            self.slots[i] = Some(s);
            self.selected = i;
            return Ok("已验证资产与快照");
        }
        let s = self.slots[self.selected]
            .as_mut()
            .ok_or_else(|| "请先载入该侧快照".to_owned())?;
        let (i, n) = s.position();
        match action {
            WearAction::Select(_) | WearAction::Open => unreachable!(),
            WearAction::Step(delta) => s.seek(i.saturating_add_signed(delta).min(n))?,
            WearAction::Snapshot => {
                s.save_snapshot(Path::new(self.output.trim()))?;
                return Ok("已保存当前步骤及之前的命令");
            }
            WearAction::Report => {
                s.save_report(Path::new(self.output.trim()))?;
                return Ok("已保存诊断与褶皱交接报告");
            }
            WearAction::Command => {
                s.apply(&self.command)?;
            }
            WearAction::Edit(edit) => {
                s.adjust(edit)?;
            }
        }
        Ok("已回放 · 仅静态目标")
    }

    /// Execute an action, record the localized status string, and refresh summary/warnings.
    pub fn execute(&mut self, action: WearAction) -> Result<&'static str, String> {
        let result = self.run(action);
        self.status = match &result {
            Ok(msg) => (*msg).to_owned(),
            Err(err) => err.clone(),
        };
        self.refresh();
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_slots_do_not_edit_or_save() {
        let mut wear = WearController::new();
        let root = std::env::temp_dir().join(format!("reachin-empty-wear-{}-{}",
            std::process::id(),
            std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()));
        std::fs::create_dir(&root).expect("fresh empty-slot output directory");
        for i in [0, 1] {
            let output = root.join(format!("side-{i}.json"));
            wear.set_output(output.to_string_lossy().into_owned());
            assert!(!output.exists());
            wear.run(WearAction::Select(i)).unwrap();
            wear.refresh();
            assert!(wear.run(WearAction::Edit(Adjustment::Reset)).is_err());
            assert!(wear.run(WearAction::Report).is_err());
            assert!(!output.exists());
            assert!(wear.run(WearAction::Snapshot).is_err());
            assert!(!output.exists());
            assert!(wear.run(WearAction::Command).is_err());
            assert_eq!(wear.summary(), UNLOADED_WEAR_SUMMARY);
        }
        assert!(wear.run(WearAction::Select(2)).is_err());
        std::fs::remove_dir(root).expect("no empty-slot output files");
    }

    #[test]
    fn snapshot_serializes_and_tracks_field_edits() {
        let mut wear = WearController::new();
        wear.set_paths([
            "pkg".to_owned(),
            "fit.json".to_owned(),
            "wear.json".to_owned(),
        ]);
        wear.set_output("out.json".to_owned());
        wear.set_command("{\"op\":\"reset\"}".to_owned());
        let err = wear.execute(WearAction::Edit(Adjustment::HeightMm(-10.0)));
        assert!(err.is_err());
        let snap = wear.snapshot();
        assert_eq!(snap.loaded, [false, false]);
        assert_eq!(snap.paths, ["pkg", "fit.json", "wear.json"]);
        assert_eq!(snap.output, "out.json");
        assert_eq!(snap.status, "请先载入该侧快照");
        let json = serde_json::to_string(&snap).expect("serialize wear snapshot");
        let back: WearSnapshot = serde_json::from_str(&json).expect("deserialize wear snapshot");
        assert_eq!(back, snap);
    }

    #[test]
    #[ignore = "requires both generated 400 mm packages, see STATIC_WEAR_TARGETS.md"]
    fn controller_replays_both_cli_fixtures() {
        use std::path::PathBuf;

        let mut wear = WearController::new();
        let roots = ["REACHIN_WEAR_LEFT", "REACHIN_WEAR_RIGHT"]
            .map(|key| PathBuf::from(std::env::var_os(key).unwrap()));
        for (index, root) in roots.iter().enumerate() {
            wear.set_paths([
                root.join("knee-high-400").display().to_string(),
                root.join("fit-request.json").display().to_string(),
                root.join("wear-state-request.json").display().to_string(),
            ]);
            assert_eq!(
                wear.execute(WearAction::Open).unwrap(),
                "已验证资产与快照"
            );
            assert_eq!(wear.selected(), index);
            wear.execute(WearAction::Step(isize::MIN)).unwrap();
            for step in 0..=4 {
                if step > 0 {
                    wear.execute(WearAction::Step(1)).unwrap();
                }
                assert!(wear.summary().contains(&format!("{step}/4")));
                if step == 2 {
                    assert!(wear.warnings().contains("overlap"));
                }
                if step == 3 {
                    assert!(wear.quantities().contains("堆积预留 40.0"));
                }
                let out = root.join(format!("controller-{}-{step}.json", std::process::id()));
                wear.set_output(out.display().to_string());
                assert_eq!(
                    wear.execute(WearAction::Report).unwrap(),
                    "已保存诊断与褶皱交接报告"
                );
                assert_eq!(
                    std::fs::read(&out).unwrap(),
                    std::fs::read(root.join(format!("cli-{step}.json"))).unwrap()
                );
                std::fs::remove_file(out).unwrap();
            }
        }
        wear.execute(WearAction::Edit(Adjustment::HeightMm(-10.0)))
            .unwrap();
        assert!(wear.summary().contains("高度 390.0"));
        wear.execute(WearAction::Edit(Adjustment::TwistDeg(5.0)))
            .unwrap();
        assert!(wear.summary().contains("扭转 5.0°"));
        assert!(wear.summary().contains("高度 390.0"));
        wear.execute(WearAction::Select(0)).unwrap();
        assert_eq!(wear.selected(), 0);
        assert!(wear.summary().contains("高度 400.0"));
        wear.execute(WearAction::Select(1)).unwrap();
        assert_eq!(wear.selected(), 1);
        wear.execute(WearAction::Edit(Adjustment::Reset)).unwrap();
        assert!(wear.summary().contains("高度 400.0"));
    }
}
