//! Replay through the mounted controls, not a second invocation of the controller API.

use std::collections::HashMap;
use std::path::PathBuf;

use nsh_core::{
    ApproxTextEngine, Core, EventKind, EventMask, EventPayload, MountBatch, MountItem, NodeId,
    ROOT_ID, element::Root,
};

use super::*;

#[component]
fn WearReplayFixture() -> impl IntoElement {
    let ctrl = Rc::new(RefCell::new(StudioController::new_default()));
    let panel = Panel::new(ctrl);
    let selected = panel.selected;
    view()
        .flex_col()
        .child(panel.view())
        .child(text(move || format!("wear replay side {}", selected.get())))
}

struct MountedWearPanel {
    core: Core<ApproxTextEngine>,
    parent: HashMap<NodeId, NodeId>,
    text: HashMap<NodeId, String>,
    events: HashMap<NodeId, EventMask>,
}

impl MountedWearPanel {
    fn new() -> Self {
        let mut core = Core::new(ApproxTextEngine, size(px(1024.0), px(1600.0)));
        core.mount_root(&Root::of::<WearReplayFixture>());
        let first = core.commit().expect("initial Wear panel mount");
        let mut panel = Self {
            core,
            parent: HashMap::new(),
            text: HashMap::new(),
            events: HashMap::new(),
        };
        panel.apply_batch(first);
        panel
    }

    fn apply_batch(&mut self, batch: MountBatch) {
        for item in batch.items {
            match item {
                MountItem::Insert { child, parent, .. } => {
                    self.parent.insert(child, parent);
                }
                MountItem::Remove { id } => {
                    self.parent.remove(&id);
                }
                MountItem::Delete { id } => {
                    self.parent.remove(&id);
                    self.text.remove(&id);
                    self.events.remove(&id);
                }
                MountItem::Text { id, text, .. } => {
                    self.text.insert(id, text.text.to_string());
                }
                MountItem::Events { id, events } => {
                    self.events.insert(id, events);
                }
                _ => {}
            }
        }
    }

    fn flush(&mut self) {
        if let Some(batch) = self.core.commit() {
            self.apply_batch(batch);
        }
    }

    fn ancestors(&self, id: NodeId) -> impl Iterator<Item = NodeId> + '_ {
        std::iter::successors(Some(id), |node| self.parent.get(node).copied())
            .take(self.parent.len() + 1)
    }

    fn attached(&self, id: NodeId) -> bool {
        self.ancestors(id).any(|node| node == ROOT_ID)
    }

    fn listens(&self, id: NodeId, event: EventKind) -> bool {
        self.events
            .get(&id)
            .is_some_and(|mask| mask.contains(event))
    }

    fn label(&self, label: &str) -> NodeId {
        let ids: Vec<_> = self
            .text
            .iter()
            .filter_map(|(&id, text)| (text == label && self.attached(id)).then_some(id))
            .collect();
        assert_eq!(ids.len(), 1, "one mounted label {label:?}");
        ids[0]
    }

    fn shows(&self, fragment: &str) -> bool {
        self.text
            .iter()
            .any(|(&id, value)| value.contains(fragment) && self.attached(id))
    }

    fn press(&mut self, label: &str) {
        let target = self
            .ancestors(self.label(label))
            .find(|&id| self.listens(id, EventKind::Press))
            .unwrap_or_else(|| panic!("no mounted button for {label:?}"));
        assert!(
            self.core
                .component_event(target, EventKind::Press, &EventPayload::None)
        );
        self.flush();
    }

    fn enter(&mut self, label: &str, value: String) {
        let anchor = self.label(label);
        let input = self
            .ancestors(anchor)
            .find_map(|field| {
                let inputs: Vec<_> = self
                    .events
                    .keys()
                    .copied()
                    .filter(|&id| {
                        self.listens(id, EventKind::ChangeText)
                            && self.ancestors(id).any(|node| node == field)
                    })
                    .collect();
                if inputs.is_empty() {
                    return None;
                }
                assert_eq!(inputs.len(), 1, "one mounted input for {label:?}");
                Some(inputs[0])
            })
            .unwrap_or_else(|| panic!("no mounted input for {label:?}"));
        self.core.input_changed(input, &value, 1);
        assert!(self.core.component_event(
            input,
            EventKind::ChangeText,
            &EventPayload::Text {
                text: value,
                count: 1,
            },
        ));
        self.flush();
    }
}

#[test]
fn empty_slots_do_not_edit_or_save() {
    let mut panel = MountedWearPanel::new();
    for (index, label) in ["左腿", "右腿"].into_iter().enumerate() {
        panel.press(label);
        assert!(panel.shows(&format!("wear replay side {index}")));
        panel.press("恢复");
        assert!(panel.shows("请先载入该侧快照"));
        assert!(panel.shows("尚未载入"));
        panel.press("导出报告");
        assert!(panel.shows("请先载入该侧快照"));
    }
}

#[test]
#[ignore = "requires both generated 400 mm packages, see STATIC_WEAR_TARGETS.md"]
fn studio_replays_both_cli_fixtures() {
    let mut panel = MountedWearPanel::new();
    let roots = ["REACHIN_WEAR_LEFT", "REACHIN_WEAR_RIGHT"]
        .map(|key| PathBuf::from(std::env::var_os(key).unwrap()));
    for (index, root) in roots.iter().enumerate() {
        for (label, name) in [
            ("单腿包目录", "knee-high-400"),
            ("分区请求 JSON", "fit-request.json"),
            ("穿着快照 JSON", "wear-state-request.json"),
        ] {
            panel.enter(label, root.join(name).display().to_string());
        }
        panel.press("载入");
        assert!(panel.shows("已验证资产与快照"));
        assert!(panel.shows(&format!("wear replay side {index}")));
        panel.press("起点");
        for step in 0..=4 {
            if step > 0 {
                panel.press("下一步");
            }
            if step == 2 {
                assert!(panel.shows("overlap"));
            }
            if step == 3 {
                assert!(panel.shows("堆积预留 40.0"));
            }
            let out = root.join(format!("panel-{}-{step}.json", std::process::id()));
            panel.enter("新输出文件路径", out.display().to_string());
            panel.press("导出报告");
            assert!(panel.shows("已保存诊断与褶皱交接报告"));
            assert_eq!(
                std::fs::read(&out).unwrap(),
                std::fs::read(root.join(format!("cli-{step}.json"))).unwrap()
            );
            std::fs::remove_file(out).unwrap();
        }
    }
    panel.press("降低 10 mm");
    assert!(panel.shows("高度 390.0"));
    panel.press("扭转 +5°");
    assert!(panel.shows("扭转 5.0°"));
    assert!(panel.shows("高度 390.0"));
    panel.press("左腿");
    assert!(panel.shows("wear replay side 0"));
    assert!(panel.shows("高度 400.0"));
    panel.press("右腿");
    assert!(panel.shows("wear replay side 1"));
    panel.press("恢复");
    assert!(panel.shows("高度 400.0"));
}
