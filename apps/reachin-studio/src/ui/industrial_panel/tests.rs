//! Dispatch the events a desktop host would send to the mounted Material/Yarn UI.
//! Use the real StudioCtx and ViewportState; no window, GPU, or file picker is involved.
use super::*;
use nsh_core::{
    ApproxTextEngine, Core, EventKind, EventMask, EventPayload, MountBatch, MountItem, NodeId, ROOT_ID,
    element::Root,
};
use std::{cell::RefCell, collections::HashMap};

thread_local! {
    static VIEWPORT: RefCell<Option<SharedViewportState>> = const { RefCell::new(None) };
}

#[component]
fn IndustrialInputFixture() -> impl IntoElement {
    let initial = create_design(Some("sheer_20d_black"), PresetCutDefaults::BundledCc0)
        .expect("built-in startup preset");
    let ctx = StudioCtx::new(initial);
    VIEWPORT.with(|slot| *slot.borrow_mut() = Some(ctx.shared.clone()));
    super::super::build_material_tab(ctx, signal(false))
}

/// Track only the mounted labels, ancestry and event masks needed by this fixture.
struct MountedPanel {
    core: Core<ApproxTextEngine>,
    parent: HashMap<NodeId, NodeId>,
    text: HashMap<NodeId, String>,
    events: HashMap<NodeId, EventMask>,
    shared: SharedViewportState,
}

impl MountedPanel {
    fn new() -> Self {
        let mut core = Core::new(ApproxTextEngine, size(px(1024.0), px(4000.0)));
        core.mount_root(&Root::of::<IndustrialInputFixture>());
        let first = core.commit().expect("initial Material panel mount");
        let mut panel = Self {
            core,
            parent: HashMap::new(),
            text: HashMap::new(),
            events: HashMap::new(),
            shared: VIEWPORT.with(|slot| slot.borrow_mut().take().expect("mounted Studio context")),
        };
        panel.apply_batch(first);
        panel
    }

    fn flush(&mut self) {
        if let Some(batch) = self.core.commit() {
            self.apply_batch(batch);
        }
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

    fn attached(&self, mut id: NodeId) -> bool {
        // A removed parent may still have descendants in the native cache.
        for _ in 0..=self.parent.len() {
            if id == ROOT_ID {
                return true;
            }
            let Some(parent) = self.parent.get(&id) else {
                return false;
            };
            id = *parent;
        }
        panic!("cyclic mounted ancestry");
    }

    fn listens(&self, id: NodeId, event: EventKind) -> bool {
        self.events.get(&id).is_some_and(|events| events.contains(event))
    }

    fn press_targets(&self, label: &str) -> Vec<NodeId> {
        let mut targets = Vec::new();
        for (&id, text) in &self.text {
            if text != label || !self.attached(id) {
                continue;
            }
            let mut node = id;
            loop {
                if self.listens(node, EventKind::Press) {
                    targets.push(node);
                    break;
                }
                let Some(parent) = self.parent.get(&node) else {
                    break;
                };
                node = *parent;
            }
        }
        targets.sort_unstable();
        targets.dedup();
        targets
    }

    fn press_target(&self, label: &str) -> NodeId {
        let targets = self.press_targets(label);
        assert_eq!(targets.len(), 1, "expected one press target for {label:?}");
        targets[0]
    }

    fn below(&self, mut node: NodeId, ancestor: NodeId) -> bool {
        for _ in 0..=self.parent.len() {
            if node == ancestor {
                return true;
            }
            let Some(parent) = self.parent.get(&node) else {
                return false;
            };
            node = *parent;
        }
        panic!("cyclic mounted ancestry");
    }

    /// Find a repeated numeric display within the nearest mounted field row.
    fn press_target_near(&self, label: &str, field: &str) -> NodeId {
        let anchors: Vec<_> = self.text.iter()
            .filter_map(|(&id, value)| (value == field && self.attached(id)).then_some(id))
            .collect();
        assert_eq!(anchors.len(), 1, "one field label {field:?}");
        let mut ancestor = anchors[0];
        let candidates = self.press_targets(label);
        while let Some(parent) = self.parent.get(&ancestor) {
            ancestor = *parent;
            let near: Vec<_> = candidates.iter().copied()
                .filter(|&id| self.below(id, ancestor))
                .collect();
            if !near.is_empty() {
                assert_eq!(near.len(), 1, "one {label:?} control within {field:?}");
                return near[0];
            }
        }
        panic!("no {label:?} control for {field:?}");
    }

    fn shows(&self, label: &str) -> bool {
        self.text.iter().any(|(&id, value)| value == label && self.attached(id))
    }

    fn kpi_value(&self, label: &str) -> String {
        let anchors: Vec<_> = self.text.iter()
            .filter_map(|(&id, value)| (value == label && self.attached(id)).then_some(id))
            .collect();
        assert_eq!(anchors.len(), 1, "one KPI label {label:?}");
        let anchor = anchors[0];
        let mut ancestor = anchor;
        while let Some(parent) = self.parent.get(&ancestor) {
            ancestor = *parent;
            let values: Vec<_> = self.text.iter().filter_map(|(&id, value)| {
                (id != anchor && self.attached(id) && self.below(id, ancestor)).then_some(value)
            }).collect();
            if !values.is_empty() {
                assert_eq!(values.len(), 1, "one value for KPI {label:?}");
                return values[0].clone();
            }
        }
        panic!("KPI {label:?} has no mounted value");
    }

    fn text_containing(&self, fragment: &str) -> String {
        let matched: Vec<_> = self.text.iter()
            .filter_map(|(&id, value)| {
                (value.contains(fragment) && self.attached(id)).then_some(value)
            })
            .collect();
        assert_eq!(matched.len(), 1, "one mounted summary containing {fragment:?}");
        matched[0].clone()
    }

    fn press(&mut self, label: &str) {
        let target = self.press_target(label);
        assert!(self.core.component_event(target, EventKind::Press, &EventPayload::None));
        self.flush();
    }

    fn enter_number(&mut self, shown: &str, entered: &str) {
        let target = self.press_target(shown);
        self.enter_number_at(target, shown, entered);
    }

    fn enter_number_near(&mut self, field: &str, shown: &str, entered: &str) {
        let target = self.press_target_near(shown, field);
        self.enter_number_at(target, shown, entered);
    }

    fn enter_number_at(&mut self, target: NodeId, shown: &str, entered: &str) {
        assert!(self.core.component_event(target, EventKind::Press, &EventPayload::None));
        self.flush();
        let inputs: Vec<_> = self
            .events
            .keys()
            .copied()
            .filter(|&id| self.attached(id) && self.listens(id, EventKind::SubmitEditing))
            .collect();
        assert_eq!(inputs.len(), 1, "one active numeric edit for {shown:?}");
        let input = inputs[0];
        self.core.input_changed(input, entered, 1);
        let payload = EventPayload::Text {
            text: entered.to_owned(),
            count: 1,
        };
        assert!(self.core.component_event(input, EventKind::ChangeText, &payload));
        self.flush();
        assert!(self.core.component_event(input, EventKind::SubmitEditing, &payload));
        self.flush();
    }

    fn recipe(&self) -> Recipe {
        self.shared.lock().unwrap().recipe.clone()
    }

    fn revision(&self) -> u64 {
        self.shared.lock().unwrap().recipe_revision
    }
}

fn close(a: f64, b: f64) {
    assert!((a - b).abs() < 1e-9, "{a} != {b}");
}

#[test]
fn industrial_panel_accepts_numeric_input_units_and_preserves_provenance() {
    let mut panel = MountedPanel::new();
    panel.press("纱线");
    panel.press("填入标称示例");

    let mut example =
        IndustrialSpec::parse(include_str!("../../../../../docs/industrial-v1.json")).unwrap();
    example.tension = Some(reachin_core::tension::default_nominal_profile());
    assert_eq!(panel.recipe().industrial, example);

    panel.press("外包丝 1");
    assert!(panel.shows("PA66 · 20.00 D · 22.22 dtex · 0.83 DPF"));
    assert_eq!(panel.kpi_value("DPF"), "0.83"); // KPI reads StudioCtx.recipe, not the draft.
    panel.enter_number("24F", "7");
    let seven = panel.recipe();
    let outer = &seven.industrial.components[1];
    close(outer.denier(), 20.0);
    close(outer.dpf(), 20.0 / 7.0);
    assert_eq!(outer.filaments, 7);
    assert!(panel.shows("PA66 · 20.00 D · 22.22 dtex · 2.86 DPF"));
    assert_eq!(panel.kpi_value("DPF"), "2.86");
    assert_eq!(seven.industrial.scy, example.scy);
    assert_eq!(seven.industrial.fabric_source, Source::Nominal);

    panel.press("dtex");
    let metric = panel.recipe();
    assert_eq!(metric.industrial.components[1].unit, Unit::Dtex);
    close(metric.industrial.components[1].linear_density, 20.0 / 0.9);
    close(metric.industrial.components[1].denier(), 20.0);
    assert!(panel.shows("22tx")); // rounded display, unrounded stored conversion
    panel.press("D");
    close(panel.recipe().industrial.components[1].linear_density, 20.0);
    assert_eq!(panel.recipe().industrial.components[1].unit, Unit::D);

    // Empty/non-finite/unparseable submissions never reach the live recipe.
    let revision = panel.revision();
    for invalid in ["", "NaN", "not-a-number"] {
        panel.enter_number("20D", invalid);
        assert_eq!(panel.revision(), revision);
        assert_eq!(panel.recipe().industrial, seven.industrial);
    }
    // UI range explicitly clamps zero filaments to one, so no invalid spec is committed.
    panel.enter_number("7F", "0");
    assert_eq!(panel.recipe().industrial.components[1].filaments, 1);
    panel.enter_number("1F", "7");
    panel.enter_number("20D", "31");
    let updated = panel.recipe();
    close(updated.industrial.components[1].linear_density, 31.0);
    assert_eq!(updated.textile.denier, updated.industrial.estimated_denier().unwrap());
    assert_eq!(updated.industrial.fabric_source, Source::Nominal);

    // An explicit optical override remains independent of further yarn edits.
    panel.press("外观");
    panel.press("旦数随纱线联动");
    panel.press("纱线");
    panel.enter_number("31D", "35");
    assert_eq!(panel.recipe().textile.denier, updated.textile.denier);
    assert_eq!(panel.recipe().industrial.components[1].linear_density, 35.0);

    // Provenance is an author-selected flag; toggling it does not supply measurements.
    let tension = panel.recipe().industrial.tension;
    panel.press("实测 (锁定标定曲线)");
    assert_eq!(panel.recipe().industrial.fabric_source, Source::Measured);
    assert_eq!(panel.recipe().industrial.tension, tension);
    panel.press("标称 (自动耦合力学)");
    assert_eq!(panel.recipe().industrial.fabric_source, Source::Nominal);
}

#[test]
fn industrial_panel_keeps_an_editor_after_sample_reset_and_craft_preset() {
    let mut panel = MountedPanel::new();
    panel.press("纱线");
    panel.press("填入标称示例");

    panel.press("DCY");
    panel.press("外包丝 2");
    assert_eq!(panel.recipe().industrial.covering, Covering::DCY);
    assert!(panel.shows("线密度"));
    panel.press("填入标称示例");
    let sample = panel.recipe().industrial;
    assert_eq!(sample.covering, Covering::SCY);
    assert!(panel.shows(&sample.components[0].summary()));
    assert!(panel.shows("线密度"));

    panel.press("DCY");
    panel.press("外包丝 2");
    panel.press("恢复织法默认");
    let restored = panel.recipe();
    let expected = IndustrialSpec::for_weave_default(restored.textile.weave_type);
    assert_eq!(restored.industrial, expected);
    assert!(panel.shows(&expected.components[0].summary()));
    assert_eq!(restored.textile.denier, expected.estimated_denier().unwrap());

    panel.press("DCY");
    panel.press("外包丝 2");
    panel.press("外观");
    panel.press("10D 水晶单丝");
    panel.press("纱线");
    let plain = panel.recipe().industrial;
    assert_eq!(plain.covering, Covering::Plain);
    assert!(panel.shows(&plain.components[0].summary()));
    assert!(panel.shows("线密度"));
}

#[test]
fn industrial_panel_reports_the_selected_cover_process_without_conflicting_labels() {
    let mut panel = MountedPanel::new();
    panel.press("纱线");
    panel.press("填入标称示例");
    let scy = panel.text_containing("成纱估算");
    assert!(scy.contains("1× 螺距估算 0.556 mm"));
    assert!(scy.contains("外层单丝 24F · 1 层"));
    panel.press("模拟单包覆纱");
    assert!(panel.shows("未提供 SCY 包覆工艺；无包覆成纱估算"));
    assert_eq!(panel.kpi_value("成纱 D"), "—");
    assert!(panel.recipe().industrial.scy.is_none());

    panel.press("DCY");
    panel.enter_number_near("外层圈数", "1200/m", "2000");
    panel.press("外包丝 2");
    panel.enter_number("24F", "12");
    let spec = panel.recipe().industrial;
    let process = spec.dcy.unwrap();
    assert_eq!(process.inner_turns_per_m, 1200.0);
    assert_eq!(process.outer_turns_per_m, 2000.0);
    assert_eq!(spec.components[1].filaments, 24);
    assert_eq!(spec.components[2].filaments, 12);
    let dcy = panel.text_containing("成纱估算");
    assert!(dcy.contains("1× 内 / 外螺距估算 0.833 / 0.500 mm"));
    assert!(dcy.contains("外层单丝 12F · 2 层"));

    panel.press("ACY");
    let spec = panel.recipe().industrial;
    assert_eq!(spec.acy.unwrap().nips_per_m, 120.0);
    let acy = panel.text_containing("成纱估算");
    assert!(acy.contains("网络点（输入）120/m"));
    assert!(acy.contains("外层单丝 24F · 1 层"));
    assert!(!acy.contains("螺距"));
    panel.press("模拟空气包覆纱");
    assert!(panel.shows("未提供 ACY 包覆工艺；无包覆成纱估算"));
    assert_eq!(panel.kpi_value("成纱 D"), "—");
    assert!(panel.recipe().industrial.acy.is_none());
}

#[test]
fn industrial_panel_keeps_modeled_density_distinct_from_optical_clamp() {
    let mut panel = MountedPanel::new();
    panel.press("纱线");
    panel.press("填入标称示例");
    panel.press("D");
    panel.enter_number("15D", "120");
    panel.press("外包丝 1");
    panel.enter_number("20D", "120");
    panel.enter_number("3.0×", "1");
    let recipe = panel.recipe();
    let modeled = reachin_core::covered::Bundle::from_spec(&recipe.industrial)
        .unwrap()
        .finished_denier();
    assert!(modeled > 240.0);
    assert_eq!(recipe.industrial.estimated_denier(), Some(180.0));
    assert_eq!(recipe.textile.denier, 180.0);
    assert_eq!(panel.kpi_value("成纱 D"), format!("{modeled:.1}"));
    assert!(panel.text_containing("成纱估算").contains(&format!("成纱估算 {modeled:.2} D")));
}
