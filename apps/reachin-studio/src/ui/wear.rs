//! Thin NSH view wrapper over pure-Rust `controller::wear::WearController`.
//! Standalone inspection of a verified bind package; never mutates the viewport `Recipe`.

use std::cell::RefCell;

use super::*;
use crate::controller::StudioController;
use crate::controller::wear::{WearAction, WearSnapshot};
use reachin_export::wear_targets::Adjustment;

#[derive(Clone)]
pub(super) struct Panel {
    ctrl: Rc<RefCell<StudioController>>,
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
    pub(super) fn new(ctrl: Rc<RefCell<StudioController>>) -> Self {
        let snap = ctrl.borrow().wear().snapshot();
        Self {
            ctrl,
            selected: signal(snap.selected),
            paths: snap.paths.map(signal),
            output: signal(snap.output),
            command: signal(snap.command),
            status: signal(snap.status),
            summary: signal(snap.summary),
            quantities: signal(snap.quantities),
            warnings: signal(snap.warnings),
        }
    }

    fn sync(&self, snap: WearSnapshot) {
        if self.selected.get() != snap.selected {
            self.selected.set(snap.selected);
        }
        if self.status.get() != snap.status {
            self.status.set(snap.status);
        }
        if self.summary.get() != snap.summary {
            self.summary.set(snap.summary);
        }
        if self.quantities.get() != snap.quantities {
            self.quantities.set(snap.quantities);
        }
        if self.warnings.get() != snap.warnings {
            self.warnings.set(snap.warnings);
        }
    }

    fn button(&self, label: &'static str, action: WearAction) -> impl IntoElement + use<> {
        let ctx = self.clone();
        let selected = self.selected;
        action_button(
            label,
            move || matches!(action, WearAction::Select(i) if selected.get() == i),
            move || {
                let snap = {
                    let mut guard = ctx.ctrl.borrow_mut();
                    let wear = guard.wear_mut();
                    let _ = wear.execute(action);
                    wear.snapshot()
                };
                ctx.sync(snap);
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
        let c0 = self.ctrl.clone();
        let c1 = self.ctrl.clone();
        let c2 = self.ctrl.clone();
        let c_cmd = self.ctrl.clone();
        let c_out = self.ctrl.clone();

        card()
            .child(card_title("静态穿着回放"))
            .child(subtle_label("独立资产诊断 · 不改变当前视口或网格"))
            .child(field("单腿包目录", package, move |txt| {
                c0.borrow_mut().wear_mut().set_path(0, txt);
            }))
            .child(field("分区请求 JSON", fit, move |txt| {
                c1.borrow_mut().wear_mut().set_path(1, txt);
            }))
            .child(field("穿着快照 JSON", snapshot, move |txt| {
                c2.borrow_mut().wear_mut().set_path(2, txt);
            }))
            .child(
                row()
                    .child(self.button("载入", WearAction::Open))
                    .child(self.button("左腿", WearAction::Select(0)))
                    .child(self.button("右腿", WearAction::Select(1))),
            )
            .child(line(self.summary))
            .child(line(self.quantities))
            .child(line(self.warnings))
            .child(
                row()
                    .child(self.button("起点", WearAction::Step(isize::MIN)))
                    .child(self.button("上一步", WearAction::Step(-1)))
                    .child(self.button("下一步", WearAction::Step(1)))
                    .child(self.button("末步", WearAction::Step(isize::MAX))),
            )
            .child(
                row()
                    .child(self.button(
                        "降低 10 mm",
                        WearAction::Edit(Adjustment::HeightMm(-10.)),
                    ))
                    .child(self.button(
                        "升高 10 mm",
                        WearAction::Edit(Adjustment::HeightMm(10.)),
                    ))
                    .child(self.button("恢复", WearAction::Edit(Adjustment::Reset))),
            )
            .child(
                row()
                    .child(self.button(
                        "扭转 −5°",
                        WearAction::Edit(Adjustment::TwistDeg(-5.)),
                    ))
                    .child(self.button(
                        "扭转 +5°",
                        WearAction::Edit(Adjustment::TwistDeg(5.)),
                    )),
            )
            .child(field("完整 set / reset 命令 JSON", self.command, move |txt| {
                c_cmd.borrow_mut().wear_mut().set_command(txt);
            }))
            .child(self.button("追加命令", WearAction::Command))
            .child(field("新输出文件路径", self.output, move |txt| {
                c_out.borrow_mut().wear_mut().set_output(txt);
            }))
            .child(
                row()
                    .child(self.button("保存快照", WearAction::Snapshot))
                    .child(self.button("导出报告", WearAction::Report)),
            )
            .child(line(self.status))
    }
}

fn field(
    label: &'static str,
    value: Signal<String>,
    on_update: impl Fn(String) + 'static,
) -> impl IntoElement {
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
                .on_change(move |txt: &str| {
                    let owned = txt.to_owned();
                    value.set(owned.clone());
                    on_update(owned);
                }),
        )
}

#[cfg(test)]
mod tests;
