//! Standalone inspection of a verified bind package. Never mutate the viewport Recipe.
use super::*;
use reachin_core::leg_override::LegSide;
use reachin_export::wear_targets::{Adjustment, WearSession};
use std::cell::RefCell;

#[derive(Clone)]
pub(super) struct Panel {
    slots: Rc<RefCell<[Option<WearSession>; 2]>>,
    selected: Signal<usize>,
    paths: [Signal<String>; 3],
    output: Signal<String>,
    command: Signal<String>,
    status: Signal<String>,
    summary: Signal<String>,
    quantities: Signal<String>,
    warnings: Signal<String>,
}

impl Panel {
    pub(super) fn new() -> Self {
        Self {
            slots: Rc::new(RefCell::new([None, None])),
            selected: signal(0),
            paths: std::array::from_fn(|_| signal(String::new())),
            output: signal(String::new()),
            command: signal(String::new()),
            status: signal("按资产侧别载入，左右独立保存。".to_owned()),
            summary: signal("尚未载入".to_owned()),
            quantities: signal(String::new()),
            warnings: signal(String::new()),
        }
    }

    fn refresh(&self) {
        let slots = self.slots.borrow();
        let Some(s) = &slots[self.selected.get()] else {
            self.summary.set("尚未载入".into());
            self.quantities.set(String::new());
            self.warnings.set(String::new());
            return;
        };
        let (i, n) = s.position();
        let r = s.report();
        let h = &r["fold_handoff"];
        let p = &h["reference_partition"];
        let t = &h["targets"];
        self.summary.set(format!(
            "{i}/{n} · {} · 高度 {} mm · 扭转 {}°",
            r["effective_id"].as_str().unwrap_or_default(),
            t["wear_height_mm"],
            t["twist_deg"]
        ));
        self.quantities.set(format!(
            "铺展 {} · 堆积预留 {} · 未分配 {} mm",
            p["target_laid_out_reference_mm"],
            p["target_reserved_accumulation_reference_mm"],
            p["target_unassigned_reference_mm"]
        ));
        let latest = r["events"].as_array().and_then(|v| v.last());
        self.warnings.set(
            if let Some(reason) = latest.and_then(|e| e["reason"].as_str()) {
                format!("已保留上一步 · {reason}")
            } else {
                format!(
                    "锚点 {} · 待验证约束 {} · 详见报告",
                    h["anchors"].as_array().map_or(0, Vec::len),
                    h["pending"].as_array().map_or(0, Vec::len)
                )
            },
        );
    }

    fn run(&self, action: Action) -> Result<&'static str, String> {
        if let Action::Select(i) = action {
            self.selected.set(i);
            return Ok("已切换独立回放");
        }
        if let Action::Open = action {
            let [package, fit, snapshot] = self.paths.map(|s| s.get());
            let s = WearSession::open(
                Path::new(package.trim()),
                Path::new(fit.trim()),
                Path::new(snapshot.trim()),
            )?;
            let i = usize::from(s.side() == LegSide::Right);
            self.slots.borrow_mut()[i] = Some(s);
            self.selected.set(i);
            return Ok("已验证资产与快照");
        }
        let mut slots = self.slots.borrow_mut();
        let s = slots[self.selected.get()]
            .as_mut()
            .ok_or("请先载入该侧快照")?;
        let (i, n) = s.position();
        let output = self.output.get();
        match action {
            Action::Select(_) | Action::Open => unreachable!(),
            Action::Step(delta) => s.seek(i.saturating_add_signed(delta).min(n))?,
            Action::Snapshot => {
                s.save_snapshot(Path::new(output.trim()))?;
                return Ok("已保存当前步骤及之前的命令");
            }
            Action::Report => {
                s.save_report(Path::new(output.trim()))?;
                return Ok("已保存诊断与褶皱交接报告");
            }
            Action::Command => {
                s.apply(&self.command.get())?;
            }
            Action::Edit(edit) => {
                s.adjust(edit)?;
            }
        }
        Ok("已回放 · 仅静态目标")
    }

    fn button(&self, label: &'static str, action: Action) -> impl IntoElement + use<> {
        let ctx = self.clone();
        let selected = self.selected;
        action_button(
            label,
            move || matches!(action,Action::Select(i) if selected.get()==i),
            move || {
                let result = ctx.run(action);
                ctx.status
                    .set(result.map(str::to_owned).unwrap_or_else(|e| e));
                ctx.refresh();
            },
        )
    }

    pub(super) fn view(&self) -> impl IntoElement + use<> {
        let [package, fit, snapshot] = self.paths;
        let row = || view().flex_row().gap(px(5.0));
        let line = |s: Signal<String>| {
            text(move || s.get())
                .text_size(px(11.))
                .text_color(text_secondary())
        };
        card()
            .child(card_title("静态穿着回放"))
            .child(subtle_label("独立资产诊断 · 不改变当前视口或网格"))
            .child(field("单腿包目录", package))
            .child(field("分区请求 JSON", fit))
            .child(field("穿着快照 JSON", snapshot))
            .child(
                row()
                    .child(self.button("载入", Action::Open))
                    .child(self.button("左腿", Action::Select(0)))
                    .child(self.button("右腿", Action::Select(1))),
            )
            .child(line(self.summary))
            .child(line(self.quantities))
            .child(line(self.warnings))
            .child(
                row()
                    .child(self.button("起点", Action::Step(isize::MIN)))
                    .child(self.button("上一步", Action::Step(-1)))
                    .child(self.button("下一步", Action::Step(1)))
                    .child(self.button("末步", Action::Step(isize::MAX))),
            )
            .child(
                row()
                    .child(self.button("降低 10 mm", Action::Edit(Adjustment::HeightMm(-10.))))
                    .child(self.button("升高 10 mm", Action::Edit(Adjustment::HeightMm(10.))))
                    .child(self.button("恢复", Action::Edit(Adjustment::Reset))),
            )
            .child(
                row()
                    .child(self.button("扭转 −5°", Action::Edit(Adjustment::TwistDeg(-5.))))
                    .child(self.button("扭转 +5°", Action::Edit(Adjustment::TwistDeg(5.)))),
            )
            .child(field("完整 set / reset 命令 JSON", self.command))
            .child(self.button("追加命令", Action::Command))
            .child(field("新输出文件路径", self.output))
            .child(
                row()
                    .child(self.button("保存快照", Action::Snapshot))
                    .child(self.button("导出报告", Action::Report)),
            )
            .child(line(self.status))
    }
}

#[derive(Clone, Copy)]
enum Action {
    Open,
    Select(usize),
    Step(isize),
    Edit(Adjustment),
    Command,
    Snapshot,
    Report,
}

fn field(label: &'static str, value: Signal<String>) -> impl IntoElement {
    view()
        .flex_col()
        .gap(px(3.))
        .child(subtle_label(label))
        .child(
            input()
                .w_full()
                .h(px(26.))
                .px(px(5.))
                .rounded(px(5.))
                .bg(bg_well())
                .text_size(px(11.))
                .text_color(text_primary())
                .value(move || value.get())
                .on_change(move |txt: &str| value.set(txt.to_owned())),
        )
}

#[cfg(test)]
mod tests {
    use super::*;
    use nsh_core::element::reactive::Runtime;

    #[test]
    fn empty_slots_do_not_edit_or_save() {
        let runtime = Runtime::default();
        let _entered = runtime.enter();
        let panel = Panel::new();
        for i in [0, 1] {
            panel.run(Action::Select(i)).unwrap();
            panel.refresh();
            assert!(panel.run(Action::Edit(Adjustment::Reset)).is_err());
            assert!(panel.run(Action::Report).is_err());
            assert_eq!(panel.summary.get(), "尚未载入");
        }
    }

    #[test]
    #[ignore = "requires both generated 400 mm packages, see STATIC_WEAR_TARGETS.md"]
    fn studio_replays_both_cli_fixtures() {
        let runtime = Runtime::default();
        let _entered = runtime.enter();
        let panel = Panel::new();
        let roots = ["REACHIN_WEAR_LEFT", "REACHIN_WEAR_RIGHT"]
            .map(|key| std::path::PathBuf::from(std::env::var_os(key).unwrap()));
        for (index, root) in roots.iter().enumerate() {
            for (path, name) in panel.paths.iter().zip([
                "knee-high-400",
                "fit-request.json",
                "wear-state-request.json",
            ]) {
                path.set(root.join(name).display().to_string());
            }
            panel.run(Action::Open).unwrap();
            assert_eq!(panel.selected.get(), index);
            panel.run(Action::Step(-4)).unwrap();
            for step in 0..=4 {
                if step > 0 {
                    panel.run(Action::Step(1)).unwrap();
                }
                panel.refresh();
                if step == 2 {
                    assert!(panel.warnings.get().contains("overlap"));
                }
                if step == 3 {
                    assert!(panel.quantities.get().contains("40.0"));
                }
                let out = root.join(format!("panel-{}-{step}.json", std::process::id()));
                panel.output.set(out.display().to_string());
                panel.run(Action::Report).unwrap();
                assert_eq!(
                    std::fs::read(&out).unwrap(),
                    std::fs::read(root.join(format!("cli-{step}.json"))).unwrap()
                );
                std::fs::remove_file(out).unwrap();
            }
        }
        panel.run(Action::Edit(Adjustment::HeightMm(-10.))).unwrap();
        panel.refresh();
        assert!(panel.summary.get().contains("390.0"));
        panel.run(Action::Edit(Adjustment::TwistDeg(5.))).unwrap();
        panel.refresh();
        assert!(panel.summary.get().contains("5.0°"));
        assert!(panel.summary.get().contains("390.0"));
        panel.run(Action::Select(0)).unwrap();
        panel.refresh();
        assert!(panel.summary.get().contains("400.0"));
        panel.run(Action::Select(1)).unwrap();
        panel.run(Action::Edit(Adjustment::Reset)).unwrap();
        panel.refresh();
        assert!(panel.summary.get().contains("400.0"));
    }
}
