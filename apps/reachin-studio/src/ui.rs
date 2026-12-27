use std::{
    path::Path,
    rc::Rc,
    sync::{Arc, Mutex},
    time::Duration,
};

use nsh_core::{element::input, prelude::*};
use nsh_gpu::GpuViewExt;
use reachin_core::{
    AccessoryKit, BodyInputOrientation, BodyInputUnits, BuiltinMannequin, CutType, DebugViewMode,
    ExportFitBasis, ExportProfile, ExternalBodyInput, GarmentCutTemplate, LightingPreset,
    MannequinFinish, NormalConvention, OpenPbrSurface, PRESETS, PatternType, PosePreset,
    PresetCutDefaults, Recipe, StyleProfile, WeaveType, create_design, create_design_for_body,
    render_budget::RenderTriangleBudget,
};
use reachin_export::{DisplayCamera, export_package_with_camera, validate_optics_v1_resolution};
use reachin_gpu::{SharedViewportState, ViewportState};

use crate::accessories_ui::build_accessories_tab;
use crate::body_input::{
    BodyInputDraft, external_selected, has_external_path, scan_local_mannequins, select_builtin,
    set_external_path,
};
use crate::export_budget;
use crate::industrial::Draft;
use crate::viewport::{
    BundlePreview, NshStockingAdapter, SharedBundlePreview, WakerHandle, edit_viewport_recipe,
};

// ── Refined Studio Dark Palette ───────────────────────────────────────────────

pub(super) fn bg_canvas() -> Rgba {
    rgb(0x12141a)
}
pub(super) fn bg_panel() -> Rgba {
    rgb(0x191c24)
}
pub(super) fn bg_card() -> Rgba {
    rgb(0x20242f)
}
pub(super) fn bg_well() -> Rgba {
    rgb(0x13161d)
}
pub(super) fn bg_hover() -> Rgba {
    rgb(0x2a2f3d)
}
pub(super) fn bg_accent() -> Rgba {
    rgb(0x7c6cf0)
}
pub(super) fn bg_accent_soft() -> Rgba {
    rgb(0x292544)
}
pub(super) fn text_primary() -> Rgba {
    rgb(0xf0f2f8)
}
pub(super) fn text_secondary() -> Rgba {
    rgb(0xb6bdcc)
}
pub(super) fn text_muted() -> Rgba {
    rgb(0x7d8596)
}
pub(super) fn border_subtle() -> Rgba {
    rgb(0x2b3040)
}

// ── Localization Helpers ──────────────────────────────────────────────────────

fn cut_label(c: CutType) -> &'static str {
    match c {
        CutType::Ankle => "船袜",
        CutType::KneeHigh => "中筒",
        CutType::OverKnee => "过膝",
        CutType::ThighHigh => "大腿袜",
        CutType::Pantyhose => "连裤袜",
    }
}

fn weave_label(w: WeaveType) -> &'static str {
    match w {
        WeaveType::PlainSheerNylon => "平纹",
        WeaveType::MicroRib => "罗纹",
        WeaveType::Fishnet => "渔网",
        WeaveType::OpaqueVelvet => "天鹅绒",
    }
}

fn style_label(s: StyleProfile) -> &'static str {
    match s {
        StyleProfile::PhotorealPbr => "写实 PBR",
        StyleProfile::StylizedPbr => "风格化",
        StyleProfile::AnimeNpr => "二次元",
    }
}

fn debug_label(d: DebugViewMode) -> &'static str {
    match d {
        DebugViewMode::Shaded => "正常",
        DebugViewMode::UvGrid => "UV",
        DebugViewMode::QuadWireframe => "线框",
        DebugViewMode::HoopStretch => "环向",
        DebugViewMode::AxialStretch => "轴向",
        DebugViewMode::Shear => "剪切",
        DebugViewMode::AreaRatio => "面积",
        DebugViewMode::Gap => "间隙",
        DebugViewMode::Contact => "接触",
    }
}

fn lighting_label(l: LightingPreset) -> &'static str {
    match l {
        LightingPreset::FashionSoftbox => "柔光",
        LightingPreset::WarmRim => "暖逆光",
        LightingPreset::HighKey => "高亮",
        LightingPreset::DramaticDark => "暗调",
        LightingPreset::AnimeKey => "二次元",
        LightingPreset::StudioCobalt => "影棚钴蓝",
    }
}

fn pattern_label(p: PatternType) -> &'static str {
    match p {
        PatternType::None => "无",
        PatternType::TopStripes => "条纹",
        PatternType::PolkaDot => "波点",
        PatternType::Argyle => "菱格",
        PatternType::HeartMotif => "爱心",
        PatternType::DiamondJacquard => "菱格提花",
        PatternType::EyeletLace => "镂空蕾丝",
    }
}

fn pose_label(p: PosePreset) -> &'static str {
    match p {
        PosePreset::Relaxed => "自然",
        PosePreset::Contrapposto => "微倾",
        PosePreset::HighHeel => "高跟",
        PosePreset::WalkStride => "步态",
        PosePreset::Seated => "坐姿",
        PosePreset::SeatedCrossed => "坐姿交叠",
        PosePreset::Squat => "蹲姿",
        PosePreset::APose => "A-Pose",
    }
}

fn finish_label(f: MannequinFinish) -> &'static str {
    match f {
        MannequinFinish::NaturalSkin => "自然肤质",
        MannequinFinish::StudioClay => "素模灰泥",
    }
}

fn body_axes_label(orientation: BodyInputOrientation) -> &'static str {
    match orientation {
        BodyInputOrientation::YUpPositiveZ => "Y 上 / +Z 前",
        BodyInputOrientation::YUpNegativeZ => "Y 上 / −Z 前",
        BodyInputOrientation::ZUpPositiveY => "Z 上 / +Y 前",
        BodyInputOrientation::ZUpNegativeY => "Z 上 / −Y 前",
    }
}

fn body_unit_label(units: BodyInputUnits) -> &'static str {
    match units {
        BodyInputUnits::M => "m",
        BodyInputUnits::Dm => "dm",
        BodyInputUnits::Cm => "cm",
        BodyInputUnits::Mm => "mm",
    }
}

fn body_input_label(input: Option<ExternalBodyInput>) -> String {
    match input {
        Some(input) => format!("{} · {}", body_axes_label(input.orientation), body_unit_label(input.units)),
        None => "自动推断".to_string(),
    }
}

fn preset_meta(id: &str) -> (&'static str, u32) {
    match id {
        "sheer_20d_black" => ("20D 黑丝", 0x1d1b20),
        "glossy_oil_15d" => ("15D 油光", 0x3b2c26),
        "fishnet_thigh_high" => ("渔网大腿", 0x26262e),
        "anime_jk_overknee" => ("二次元过膝", 0x1f222d),
        "velvet_120d_matte" => ("120D 天鹅绒", 0x141418),
        "sheer_nude_10d" => ("10D 裸感", 0xd6b49e),
        "white_lace_bridal" => ("25D 象牙白", 0xedeaf0),
        "jk_striped_overknee" => ("65D 罗纹", 0x2c3040),
        "ripped_fishnet_punk" => ("95D 渔网", 0x3a2028),
        _ => ("预设", 0x7c6cf0),
    }
}

fn format_denier(v: f32) -> String {
    let tier = if v < 25.0 {
        "薄透"
    } else if v < 60.0 {
        "半透"
    } else {
        "厚密"
    };
    format!("{v:.0}D · {tier}")
}

fn format_compact_tris(tris: usize) -> String {
    if tris >= 1000 {
        format!("{:.1}k", tris as f32 / 1000.0)
    } else {
        tris.to_string()
    }
}

// ── Inspector Tabs & Camera Presets ───────────────────────────────────────────

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum InspectorTab {
    Style,
    Material,
    Accessories,
    Body,
    Export,
}

impl InspectorTab {
    const ALL: [InspectorTab; 5] = [
        InspectorTab::Style,
        InspectorTab::Material,
        InspectorTab::Accessories,
        InspectorTab::Body,
        InspectorTab::Export,
    ];

    fn label(self) -> &'static str {
        match self {
            InspectorTab::Style => "款式",
            InspectorTab::Material => "材质",
            InspectorTab::Accessories => "配饰",
            InspectorTab::Body => "人台",
            InspectorTab::Export => "导出",
        }
    }
}

#[derive(Clone, Copy)]
struct CameraViewpoint {
    label: &'static str,
    yaw: f32,
    pitch: f32,
    distance: f32,
    target: [f32; 3],
}

const CAMERA_VIEWPOINTS: [CameraViewpoint; 5] = [
    CameraViewpoint {
        label: "正面",
        yaw: 0.0,
        pitch: 0.10,
        distance: 1.52,
        target: [0.0, 0.50, 0.02],
    },
    CameraViewpoint {
        label: "3/4",
        yaw: 0.55,
        pitch: 0.14,
        distance: 1.52,
        target: [0.0, 0.50, 0.02],
    },
    CameraViewpoint {
        label: "侧面",
        yaw: std::f32::consts::FRAC_PI_2,
        pitch: 0.10,
        distance: 1.52,
        target: [0.0, 0.50, 0.02],
    },
    CameraViewpoint {
        label: "背面",
        yaw: std::f32::consts::PI,
        pitch: 0.10,
        distance: 1.52,
        target: [0.0, 0.50, 0.02],
    },
    CameraViewpoint {
        label: "特写",
        yaw: 0.28,
        pitch: 0.06,
        distance: 0.78,
        target: [0.0, 0.58, 0.02],
    },
];

const YARN_COLORS: [(&str, [f32; 3]); 5] = [
    ("黑", [0.055, 0.05, 0.062]),
    ("咖", [0.16, 0.10, 0.08]),
    ("肤", [0.68, 0.48, 0.38]),
    ("白", [0.85, 0.83, 0.87]),
    ("酒红", [0.22, 0.055, 0.085]),
];

const SKIN_TONES: [(&str, u32, [f32; 3]); 4] = [
    ("冷白", 0xf5d7c6, [0.92, 0.72, 0.58]),
    ("自然", 0xe8c0a8, [0.89, 0.72, 0.62]),
    ("暖麦", 0xc98e68, [0.58, 0.30, 0.16]),
    ("深肤", 0x6b402a, [0.16, 0.065, 0.032]),
];

const EXPORT_RESOLUTIONS: [u32; 5] = [256, 512, 1024, 2048, 4096];

fn color_close(a: [f32; 3], b: [f32; 3]) -> bool {
    (a[0] - b[0]).abs() < 0.02 && (a[1] - b[1]).abs() < 0.02 && (a[2] - b[2]).abs() < 0.02
}

fn apply_viewpoint(shared: &SharedViewportState, waker: &WakerHandle, vp: CameraViewpoint) {
    {
        let mut guard = shared.lock().unwrap_or_else(|e| e.into_inner());
        guard.camera.yaw = vp.yaw;
        guard.camera.pitch = vp.pitch;
        guard.camera.distance = vp.distance;
        guard.camera.target.x = vp.target[0];
        guard.camera.target.y = vp.target[1];
        guard.camera.target.z = vp.target[2];
        guard.camera_revision = guard.camera_revision.wrapping_add(1);
    }
    waker.wake();
}

// ── Shared Studio Context ─────────────────────────────────────────────────────

#[derive(Clone)]
pub(super) struct StudioCtx {
    wear: wear::Panel,
    bundle: SharedBundlePreview,
    bundle_ui: Signal<BundlePreview>,
    pub(super) shared: SharedViewportState,
    pub(super) waker: WakerHandle,
    pub(super) recipe: Signal<Recipe>,
    pub(super) active_preset: Signal<Option<&'static str>>,
    pub(super) active_tab: Signal<InspectorTab>,
    pub(super) keep_accessories_on_preset: Signal<bool>,
    pub(super) selected_accessory: Signal<Option<String>>,
    pub(super) stats_compact: Signal<String>,
    pub(super) stats_detail: Signal<String>,
    pub(super) body_mesh_error: Signal<Option<String>>,
    pub(super) body_mesh_pending: Signal<bool>,
    hdri_name: Signal<Option<String>>,
    pub(super) body_input_draft: Signal<BodyInputDraft>,
    pub(super) industrial_draft: Signal<Draft>,
    pub(super) denier_linked: Signal<bool>,
    pub(super) export_status: Signal<String>,
    pub(super) exporting: Signal<bool>,
    render_budget_target: Signal<String>,
    render_budget_error: Signal<Option<String>>,
}

impl StudioCtx {
    fn new(initial: Recipe) -> Self {
        let shared: SharedViewportState = Arc::new(Mutex::new(ViewportState::new(initial.clone())));
        let waker = WakerHandle::default();

        let (init_compact, init_detail) = {
            let s = shared.lock().unwrap_or_else(|e| e.into_inner()).stats;
            (
                format!("LOD0 {}", format_compact_tris(s.lod0_tris)),
                format!(
                    "LOD0: {} tris ({} quads)  ·  LOD1: {}  ·  LOD2: {}",
                    s.lod0_tris, s.lod0_quads, s.lod1_tris, s.lod2_tris
                ),
            )
        };

        let bundle = BundlePreview::from_env();
        let draft_initial = BodyInputDraft::from_recipe(&initial);
        let budget_target = export_budget::custom_target_text(initial.export.render_triangle_budget);
        Self {
            shared,
            waker,
            wear: wear::Panel::new(),
            bundle: Arc::new(Mutex::new(bundle)),
            bundle_ui: signal(bundle),
            industrial_draft: signal(Draft::new(&initial.industrial)),
            denier_linked: signal(true),
            recipe: signal(initial),
            active_preset: signal(Some("sheer_20d_black")),
            active_tab: signal(InspectorTab::Style),
            keep_accessories_on_preset: signal(true),
            selected_accessory: signal(None),
            stats_compact: signal(init_compact),
            stats_detail: signal(init_detail),
            body_mesh_error: signal(None),
            body_mesh_pending: signal(true),
            hdri_name: signal(None),
            body_input_draft: signal(draft_initial),
            export_status: signal("就绪：选择文件夹后一键导出工程资产。".to_string()),
            exporting: signal(false),
            render_budget_target: signal(budget_target),
            render_budget_error: signal(None),
        }
    }

    fn toggle_bundle(&self, filter: bool) {
        let mut next = self.bundle_ui.get();
        if filter {
            next.filter = !next.filter;
        } else {
            next.enabled = !next.enabled;
        }
        next.status = None;
        *self.bundle.lock().unwrap_or_else(|e| e.into_inner()) = next;
        self.bundle_ui.set(next);
        self.waker.wake();
    }

    fn sync_stats(&self) {
        let (preview, s, body_mesh_error, body_mesh_pending) = {
            let guard = self.shared.lock().unwrap_or_else(|e| e.into_inner());
            let preview = *self.bundle.lock().unwrap_or_else(|e| e.into_inner());
            (
                preview,
                guard.stats,
                guard.body_mesh_error.clone(),
                guard.body_mesh_pending,
            )
        };
        if self.bundle_ui.get() != preview {
            self.bundle_ui.set(preview);
        }
        self.body_mesh_pending.set(body_mesh_pending);
        self.body_mesh_error.set(body_mesh_error.clone());
        if body_mesh_pending {
            self.stats_compact.set("网格更新中…".to_string());
            self.stats_detail.set("等待当前网格生成".to_string());
        } else if body_mesh_error.is_some() {
            self.stats_compact.set("人台未加载".to_string());
            self.stats_detail.set("人台加载失败，请检查人台面板".to_string());
        } else {
            let acc_suffix = if s.accessory_tris > 0 {
                format!(" + 配饰 {}", format_compact_tris(s.accessory_tris))
            } else {
                String::new()
            };
            self.stats_compact
                .set(format!("LOD0 {}{}", format_compact_tris(s.lod0_tris), acc_suffix));
            self.stats_detail.set(format!(
                "LOD0: {} tris ({} quads)  ·  配饰: {} tris  ·  LOD1: {}  ·  LOD2: {}",
                s.lod0_tris, s.lod0_quads, s.accessory_tris, s.lod1_tris, s.lod2_tris
            ));
        }
    }

    fn schedule_stats_refresh(&self) {
        let this = self.clone();
        spawn(async move {
            timer(Duration::from_millis(80)).await;
            this.sync_stats();
        });
    }

    pub(super) fn mutate(&self, f: impl FnMut(&mut Recipe)) {
        let next = edit_viewport_recipe(&self.shared, &self.bundle, |state| state.update_recipe(f));
        self.sync_stats();
        self.active_preset.set(None);
        self.recipe.set(next);
        self.waker.wake();
        self.schedule_stats_refresh();
    }

    fn set_render_budget(&self, budget: Option<RenderTriangleBudget>) {
        if self.exporting.get() {
            self.render_budget_error.set(Some("正在导出；请在当前资产包完成后修改预算。".into()));
            return;
        }
        let next = {
            let mut guard = self.shared.lock().unwrap_or_else(|e| e.into_inner());
            guard
                .set_export_render_triangle_budget(budget)
                .then(|| guard.recipe.clone())
        };
        if let Some(next) = next {
            self.recipe.set(next);
        }
        if matches!(budget, Some(RenderTriangleBudget::Custom { .. })) {
            self.render_budget_target
                .set(export_budget::custom_target_text(budget));
        }
        self.render_budget_error.set(None);
    }

    fn apply_custom_render_budget(&self, target: &str) {
        match export_budget::parse_custom_target(target) {
            Ok(budget) => self.set_render_budget(Some(budget)),
            Err(err) => self.render_budget_error.set(Some(err)),
        }
    }

    fn set_loaded_recipe(&self, recipe: Recipe) {
        let next = edit_viewport_recipe(&self.shared, &self.bundle, |state| state.set_recipe(recipe));
        self.sync_stats();
        self.active_preset.set(None);
        self.body_input_draft.set(BodyInputDraft::from_recipe(&next));
        self.industrial_draft.set(Draft::new(&next.industrial));
        self.render_budget_target
            .set(export_budget::custom_target_text(next.export.render_triangle_budget));
        self.render_budget_error.set(None);
        self.recipe.set(next);
        self.waker.wake();
        self.schedule_stats_refresh();
    }

    pub(super) fn select_accessory(&self, id: Option<String>) {
        self.selected_accessory.set(id.clone());
        {
            let mut guard = self.shared.lock().unwrap_or_else(|e| e.into_inner());
            guard.set_selected_accessory(id);
        }
        self.waker.wake();
    }

    fn apply_preset(&self, id: &'static str) {
        let current = self.recipe.get();
        if let Some(mut r) = create_design_for_body(id, &current) {
            if self.keep_accessories_on_preset.get() {
                r.accessories = current.accessories;
            } else {
                self.select_accessory(None);
            }
            self.denier_linked.set(true);
            self.set_loaded_recipe(r);
            self.active_preset.set(Some(id));
        }
    }

    pub(super) fn open_accessory_kit_dialog(&self) {
        let c = self.clone();
        spawn(async move {
            match file_dialog()
                .title("加载配饰方案")
                .button_label("加载")
                .filter(FileFilter::new("Reachin Accessories", ["json"]))
                .open_file()
                .await
            {
                Ok(Some(path)) => {
                    let read_res = blocking(move || {
                        std::fs::read_to_string(&path).map(|text| (path, text))
                    })
                    .await;
                    match read_res {
                        Ok(Ok((path, content))) => match AccessoryKit::from_json(&content) {
                            Ok(kit) => {
                                let first = kit.accessories.first().map(|a| a.id.clone());
                                c.mutate(move |rc| rc.accessories = kit.accessories.clone());
                                c.select_accessory(first);
                                let name = path
                                    .file_name()
                                    .and_then(|n| n.to_str())
                                    .unwrap_or("kit");
                                c.export_status.set(format!("已加载配饰方案：{name}"));
                            }
                            Err(err) => c.export_status.set(format!("配饰方案格式错误：{err}")),
                        },
                        Ok(Err(err)) => c.export_status.set(format!("读取失败：{err}")),
                        Err(err) => c.export_status.set(format!("任务失败：{err:?}")),
                    }
                }
                Ok(None) => {}
                Err(err) => c.export_status.set(format!("打开对话框失败：{err}")),
            }
        });
    }

    pub(super) fn save_accessory_kit_dialog(&self) {
        let c = self.clone();
        let kit = AccessoryKit::new("Custom Accessory Kit", c.recipe.get().accessories);
        spawn(async move {
            match file_dialog()
                .title("保存配饰方案")
                .button_label("保存")
                .file_name("accessories.rsk-acc.json")
                .filter(FileFilter::new("Reachin Accessories", ["json"]))
                .save_file()
                .await
            {
                Ok(Some(path)) => {
                    let write_res = blocking(move || {
                        let json = kit.to_json_pretty().map_err(|e| e.to_string())?;
                        std::fs::write(&path, json).map_err(|e| e.to_string())?;
                        Ok::<_, String>(path)
                    })
                    .await;
                    match write_res {
                        Ok(Ok(path)) => {
                            let name = path
                                .file_name()
                                .and_then(|n| n.to_str())
                                .unwrap_or("kit");
                            c.export_status.set(format!("已保存配饰方案：{name}"));
                        }
                        Ok(Err(err)) => c.export_status.set(format!("保存失败：{err}")),
                        Err(err) => c.export_status.set(format!("任务失败：{err:?}")),
                    }
                }
                Ok(None) => {}
                Err(err) => c.export_status.set(format!("保存对话框失败：{err}")),
            }
        });
    }

    fn choose_builtin(&self, mannequin: BuiltinMannequin) {
        let mut recipe = self.recipe.get();
        select_builtin(&mut recipe, mannequin);
        self.set_loaded_recipe(recipe);
        self.export_status
            .set(format!("已选择 {} 内置人台", mannequin.short_label()));
    }

    fn stage_body_orientation(&self, orientation: Option<BodyInputOrientation>) {
        if has_external_path(&self.recipe.get()) {
            self.body_input_draft
                .set(self.body_input_draft.get().choose_orientation(orientation));
        }
    }

    fn stage_body_units(&self, units: BodyInputUnits) {
        if has_external_path(&self.recipe.get()) {
            self.body_input_draft
                .set(self.body_input_draft.get().choose_units(units));
        }
    }

    fn apply_body_input(&self) {
        let mut recipe = self.recipe.get();
        match self.body_input_draft.get().apply(&mut recipe) {
            Ok(()) => {
                self.set_loaded_recipe(recipe);
                self.export_status.set("坐标与单位已写入配方，载入结果见人台面板".to_string());
            }
            Err(error) => self.export_status.set(error.to_string()),
        }
    }

    fn cancel_body_input_draft(&self) {
        self.body_input_draft
            .set(BodyInputDraft::from_recipe(&self.recipe.get()));
    }

    fn open_body_import_dialog(&self) {
        let c = self.clone();
        spawn(async move {
            match file_dialog()
                .title("导入外部人台模型")
                .button_label("导入")
                .filter(FileFilter::new("3D Mesh", ["obj", "glb"]))
                .open_file()
                .await
            {
                Ok(Some(path)) => {
                    let path_str = path.to_string_lossy().to_string();
                    let name = path
                        .file_name()
                        .and_then(|n| n.to_str())
                        .unwrap_or("body")
                        .to_string();
                    let mut recipe = c.recipe.get();
                    let explicit = recipe.body_input.is_some();
                    set_external_path(&mut recipe, path_str);
                    c.set_loaded_recipe(recipe);
                    let note = if explicit { "（保留配方指定的坐标与单位）" } else { "" };
                    c.export_status.set(format!("已选外部人台：{name}{note}"));
                }
                Ok(None) => {}
                Err(err) => c.export_status.set(format!("选择文件失败：{err}")),
            }
        });
    }

    fn open_hdri_dialog(&self) {
        let c = self.clone();
        spawn(async move {
            match file_dialog()
                .title("加载外部影棚 HDRI")
                .button_label("加载")
                .filter(FileFilter::new("HDRI Environment", ["hdr", "pfm"]))
                .open_file()
                .await
            {
                Ok(Some(path)) => {
                    let name = path
                        .file_name()
                        .and_then(|n| n.to_str())
                        .unwrap_or("HDRI")
                        .to_owned();
                    let selection = c.shared.lock()
                        .unwrap_or_else(|e| e.into_inner())
                        .begin_hdri_selection();
                    c.hdri_name.set(None);
                    c.export_status.set("正在读取 HDRI（临时显示内置影棚）".to_owned());
                    c.waker.wake();
                    let decoded = blocking(move || reachin_gpu::ibl::ExternalHdri::load(&path)).await;
                    let (image, error) = match decoded {
                        Ok(Ok(image)) => (Some(image), None),
                        Ok(Err(err)) => (None, Some(err)),
                        Err(_) => (None, Some("读取 HDRI 失败".to_owned())),
                    };
                    let accepted = c.shared.lock()
                        .unwrap_or_else(|e| e.into_inner())
                        .finish_hdri_selection(selection, image);
                    if !accepted {
                        return; // Newer selection or clear superseded this read.
                    }
                    if let Some(err) = error {
                        c.hdri_name.set(None);
                        c.export_status.set(format!("HDRI 加载失败，已恢复内置影棚：{err}"));
                    } else {
                        c.hdri_name.set(Some(name.clone()));
                        c.export_status.set(format!("已读取 HDRI，启用本地预览：{name}"));
                    }
                    c.waker.wake();
                }
                Ok(None) => {}
                Err(_) => c.export_status.set("选择 HDRI 失败".to_owned()),
            }
        });
    }

    fn clear_local_hdri(&self) {
        self.shared.lock()
            .unwrap_or_else(|e| e.into_inner())
            .clear_hdri_selection();
        self.hdri_name.set(None);
        self.export_status.set("已恢复内置影棚 IBL".to_owned());
        self.waker.wake();
    }

    fn open_recipe_dialog(&self) {
        let c = self.clone();
        spawn(async move {
            match file_dialog()
                .title("打开配方文件")
                .button_label("打开")
                .filter(FileFilter::new("Reachin Recipe", ["json"]))
                .open_file()
                .await
            {
                Ok(Some(path)) => {
                    let read_res = blocking(move || {
                        std::fs::read_to_string(&path).map(|text| (path, text))
                    })
                    .await;
                    match read_res {
                        Ok(Ok((path, content))) => match Recipe::from_json(&content) {
                            Ok(r) => {
                                // Preserve a saved optical override independently of the previous design.
                                c.denier_linked.set(r.industrial.estimated_denier()
                                    .is_some_and(|d| (d - r.textile.denier).abs() < 1e-4));
                                c.set_loaded_recipe(r);
                                let name = path
                                    .file_name()
                                    .and_then(|n| n.to_str())
                                    .unwrap_or("recipe");
                                c.export_status.set(format!("已加载配方：{name}"));
                            }
                            Err(err) => c.export_status.set(format!("配方格式错误：{err}")),
                        },
                        Ok(Err(err)) => c.export_status.set(format!("读取失败：{err}")),
                        Err(err) => c.export_status.set(format!("任务失败：{err:?}")),
                    }
                }
                Ok(None) => {}
                Err(err) => c.export_status.set(format!("打开对话框失败：{err}")),
            }
        });
    }

    fn save_recipe_dialog(&self) {
        let c = self.clone();
        let recipe = c.recipe.get();
        spawn(async move {
            match file_dialog()
                .title("保存配方文件")
                .button_label("保存")
                .file_name("design.rsk.json")
                .filter(FileFilter::new("Reachin Recipe", ["json"]))
                .save_file()
                .await
            {
                Ok(Some(path)) => {
                    let write_res = blocking(move || {
                        let json = recipe.to_json_pretty().map_err(|e| e.to_string())?;
                        std::fs::write(&path, json).map_err(|e| e.to_string())?;
                        Ok::<_, String>(path)
                    })
                    .await;
                    match write_res {
                        Ok(Ok(path)) => {
                            let name = path
                                .file_name()
                                .and_then(|n| n.to_str())
                                .unwrap_or("recipe");
                            c.export_status.set(format!("已保存配方：{name}"));
                        }
                        Ok(Err(err)) => c.export_status.set(format!("保存失败：{err}")),
                        Err(err) => c.export_status.set(format!("任务失败：{err:?}")),
                    }
                }
                Ok(None) => {}
                Err(err) => c.export_status.set(format!("保存对话框失败：{err}")),
            }
        });
    }
}

// ── Reusable Studio UI Primitives ─────────────────────────────────────────────

pub(super) fn card() -> View {
    view()
        .flex_col()
        .gap(px(9.0))
        .p(px(11.0))
        .rounded(px(9.0))
        .bg(bg_card())
        .border(px(1.0))
        .border_color(border_subtle())
}

pub(super) fn card_title(label: &'static str) -> impl IntoElement {
    text(label)
        .text_size(px(11.5))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(text_secondary())
}

pub(super) fn subtle_label(label: &'static str) -> impl IntoElement {
    text(label)
        .text_size(px(10.5))
        .font_weight(FontWeight::MEDIUM)
        .text_color(text_muted())
}

pub(super) fn segmented_well() -> View {
    view()
        .flex_row()
        .items_center()
        .gap(px(2.0))
        .p(px(2.5))
        .rounded(px(7.0))
        .bg(bg_well())
        .border(px(1.0))
        .border_color(border_subtle())
}

pub(super) fn seg_item(
    label: impl Into<SharedString>,
    active: impl Fn() -> bool + 'static,
    on_click: impl Fn() + 'static,
) -> impl IntoElement {
    let label = label.into();
    let active = Rc::new(active);
    let a1 = active.clone();
    let a2 = active;
    view()
        .flex_1()
        .items_center()
        .justify_center()
        .px(px(6.0))
        .py(px(4.5))
        .rounded(px(5.0))
        .bg(move || if a1() { bg_accent() } else { rgba(0x00000000) })
        .cursor_pointer()
        .on_press(move |_: &PressEvent| on_click())
        .child(
            text(label)
                .text_size(px(11.0))
                .font_weight(FontWeight::MEDIUM)
                .text_color(move || if a2() { rgb(0xffffff) } else { text_secondary() }),
        )
}

fn compact_seg_item(
    label: impl Into<SharedString>,
    active: impl Fn() -> bool + 'static,
    on_click: impl Fn() + 'static,
) -> impl IntoElement {
    let label = label.into();
    let active = Rc::new(active);
    let a1 = active.clone();
    let a2 = active;
    view()
        .items_center()
        .justify_center()
        .px(px(8.0))
        .py(px(3.5))
        .rounded(px(5.0))
        .bg(move || if a1() { bg_accent() } else { rgba(0x00000000) })
        .cursor_pointer()
        .on_press(move |_: &PressEvent| on_click())
        .child(
            text(label)
                .text_size(px(11.0))
                .font_weight(FontWeight::MEDIUM)
                .text_color(move || if a2() { rgb(0xffffff) } else { text_secondary() }),
        )
}

pub(super) fn action_button(
    label: impl Into<SharedString>,
    active: impl Fn() -> bool + 'static,
    on_click: impl Fn() + 'static,
) -> impl IntoElement {
    let label = label.into();
    let active = Rc::new(active);
    let a1 = active.clone();
    let a2 = active.clone();
    let a3 = active;
    view()
        .px(px(9.0))
        .py(px(4.5))
        .rounded(px(6.0))
        .border(px(1.0))
        .border_color(move || if a1() { bg_accent() } else { border_subtle() })
        .bg(move || if a2() { bg_accent_soft() } else { bg_hover() })
        .cursor_pointer()
        .on_press(move |_: &PressEvent| on_click())
        .child(
            text(label)
                .text_size(px(11.0))
                .font_weight(FontWeight::MEDIUM)
                .text_color(move || if a3() { rgb(0xffffff) } else { text_primary() }),
        )
}

fn preset_chip(
    label: &'static str,
    dot_hex: u32,
    active: impl Fn() -> bool + 'static,
    on_click: impl Fn() + 'static,
) -> impl IntoElement {
    let active = Rc::new(active);
    let a1 = active.clone();
    let a2 = active.clone();
    let a3 = active;
    view()
        .flex_row()
        .items_center()
        .gap(px(5.0))
        .px(px(8.0))
        .py(px(5.0))
        .rounded(px(6.0))
        .border(px(1.0))
        .border_color(move || if a1() { bg_accent() } else { border_subtle() })
        .bg(move || if a2() { bg_accent_soft() } else { bg_well() })
        .cursor_pointer()
        .on_press(move |_: &PressEvent| on_click())
        .child(
            view()
                .w(px(9.0))
                .h(px(9.0))
                .rounded(px(4.5))
                .bg(rgb(dot_hex))
                .border(px(1.0))
                .border_color(rgba(0xffffff38)),
        )
        .child(
            text(label)
                .text_size(px(11.0))
                .font_weight(FontWeight::MEDIUM)
                .text_color(move || if a3() { rgb(0xffffff) } else { text_primary() }),
        )
}

pub(super) fn switch_row(
    label: &'static str,
    checked: impl Fn() -> bool + 'static,
    on_toggle: impl Fn() + 'static,
) -> impl IntoElement {
    let checked = Rc::new(checked);
    let c1 = checked.clone();
    let c2 = checked.clone();
    let c3 = checked;
    view()
        .flex_row()
        .items_center()
        .justify_between()
        .py(px(2.0))
        .cursor_pointer()
        .on_press(move |_: &PressEvent| on_toggle())
        .child(text(label).text_size(px(11.5)).text_color(text_primary()))
        .child(
            view()
                .w(px(34.0))
                .h(px(18.0))
                .px(px(2.0))
                .rounded(px(9.0))
                .flex_row()
                .items_center()
                .border(px(1.0))
                .border_color(move || if c1() { bg_accent() } else { border_subtle() })
                .bg(move || if c2() { bg_accent() } else { bg_well() })
                .child(view().w(move || if c3() { px(14.0) } else { px(0.0) }))
                .child(
                    view()
                        .w(px(14.0))
                        .h(px(14.0))
                        .rounded(px(7.0))
                        .bg(rgb(0xf6f7fb)),
                ),
        )
}

pub(super) fn studio_slider_with_commit(
    label: &'static str,
    min: f32,
    max: f32,
    get_val: impl Fn() -> f32 + 'static,
    format_val: impl Fn(f32) -> String + 'static,
    set_val: impl Fn(f32) + 'static,
    on_commit: impl Fn() + 'static,
) -> impl IntoElement {
    let track_w = signal(260.0f32);
    let dragging = signal(false);
    let get_val = Rc::new(get_val);
    let g1 = get_val.clone();
    let g2 = get_val;
    let set_val = Rc::new(set_val);
    let s1 = set_val.clone();
    let s2 = set_val;
    let on_commit = Rc::new(on_commit);
    let c_up = on_commit.clone();
    let c_leave = on_commit;

    view()
        .flex_col()
        .gap(px(3.5))
        .child(
            view()
                .flex_row()
                .items_center()
                .justify_between()
                .child(text(label).text_size(px(11.5)).text_color(text_primary()))
                .child(
                    text(move || format_val(g1()))
                        .text_size(px(10.5))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(text_secondary()),
                ),
        )
        .child(
            view()
                .h(px(18.0))
                .w_full()
                .flex_row()
                .items_center()
                .cursor_pointer()
                .on_layout(move |b: &Bounds<Points>| {
                    let w = b.size.width.0;
                    if w > 12.0 {
                        track_w.set(w);
                    }
                })
                .on_press_down(move |e: &PressEvent| {
                    dragging.set(true);
                    let w = track_w.get().max(1.0);
                    let t = (e.position.x.0 / w).clamp(0.0, 1.0);
                    s1(min + (max - min) * t);
                })
                .on_mouse_move(move |e: &MouseEvent| {
                    if dragging.get() || e.pressed_button.is_some() {
                        let w = track_w.get().max(1.0);
                        let t = (e.position.x.0 / w).clamp(0.0, 1.0);
                        s2(min + (max - min) * t);
                    }
                })
                .on_mouse_up(move |_: &MouseEvent| {
                    if dragging.get() {
                        dragging.set(false);
                        c_up();
                    }
                })
                .on_mouse_leave(move |_: &MouseEvent| {
                    if dragging.get() {
                        dragging.set(false);
                        c_leave();
                    }
                })
                .child(
                    view()
                        .h(px(4.0))
                        .rounded(px(2.0))
                        .bg(bg_accent())
                        .w(move || {
                            let t = ((g2() - min) / (max - min)).clamp(0.0, 1.0);
                            let usable = (track_w.get() - 12.0).max(0.0);
                            px(t * usable)
                        }),
                )
                .child(
                    view()
                        .w(px(12.0))
                        .h(px(12.0))
                        .rounded(px(6.0))
                        .bg(rgb(0xf6f7fb))
                        .border(px(2.0))
                        .border_color(bg_accent()),
                )
                .child(view().flex_1().h(px(4.0)).rounded(px(2.0)).bg(bg_well())),
        )
}

pub(super) fn studio_slider(
    label: &'static str,
    min: f32,
    max: f32,
    get_val: impl Fn() -> f32 + 'static,
    format_val: impl Fn(f32) -> String + 'static,
    set_val: impl Fn(f32) + 'static,
) -> impl IntoElement {
    studio_slider_with_commit(label, min, max, get_val, format_val, set_val, || {})
}

fn collapsible_card<E: IntoElement + 'static>(
    title: &'static str,
    badge: &'static str,
    open: Signal<bool>,
    body: impl Fn() -> E + 'static,
) -> impl IntoElement {
    view()
        .flex_col()
        .rounded(px(9.0))
        .bg(bg_card())
        .border(px(1.0))
        .border_color(border_subtle())
        .child(
            view()
                .flex_row()
                .items_center()
                .justify_between()
                .px(px(11.0))
                .py(px(9.0))
                .cursor_pointer()
                .on_press(move |_: &PressEvent| open.set(!open.get()))
                .child(
                    view()
                        .flex_row()
                        .items_center()
                        .gap(px(6.0))
                        .child(
                            text(move || if open.get() { "▾" } else { "▸" })
                                .text_size(px(11.0))
                                .text_color(text_muted()),
                        )
                        .child(card_title(title)),
                )
                .child(
                    text(badge)
                        .text_size(px(10.0))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(text_muted()),
                ),
        )
        .child(when(
            move || open.get(),
            move || {
                view()
                    .flex_col()
                    .gap(px(8.0))
                    .px(px(11.0))
                    .pb(px(11.0))
                    .pt(px(8.0))
                    .border_t(px(1.0))
                    .border_color(border_subtle())
                    .child(body())
            },
        ))
}

fn openpbr_row(label: &'static str, value: impl Fn() -> String + 'static) -> impl IntoElement {
    view()
        .flex_row()
        .items_center()
        .justify_between()
        .py(px(1.5))
        .child(text(label).text_size(px(10.5)).text_color(text_muted()))
        .child(
            text(value)
                .text_size(px(10.5))
                .font_weight(FontWeight::MEDIUM)
                .text_color(text_primary()),
        )
}

fn yarn_swatch(label: &'static str, linear: [f32; 3], ctx: StudioCtx) -> impl IntoElement {
    let r = ctx.recipe;
    let [red, green, blue] = linear.map(srgb_byte);
    let hex = u32::from_be_bytes([0, red, green, blue]);
    view()
        .flex_col()
        .items_center()
        .gap(px(2.5))
        .cursor_pointer()
        .on_press(move |_: &PressEvent| ctx.mutate(|rc| rc.textile.base_color = linear))
        .child(
            view()
                .w(px(24.0))
                .h(px(24.0))
                .rounded(px(12.0))
                .border(px(2.0))
                .border_color(move || {
                    if color_close(r.get().textile.base_color, linear) {
                        bg_accent()
                    } else {
                        border_subtle()
                    }
                })
                .bg(rgb(hex)),
        )
        .child(text(label).text_size(px(9.5)).text_color(text_muted()))
}

fn skin_swatch(label: &'static str, hex: u32, linear: [f32; 3], ctx: StudioCtx) -> impl IntoElement {
    let r = ctx.recipe;
    view()
        .flex_col()
        .items_center()
        .gap(px(2.5))
        .cursor_pointer()
        .on_press(move |_: &PressEvent| ctx.mutate(|rc| rc.textile.skin_color = linear))
        .child(
            view()
                .w(px(24.0))
                .h(px(24.0))
                .rounded(px(12.0))
                .border(px(2.0))
                .border_color(move || {
                    if color_close(r.get().textile.skin_color, linear) {
                        bg_accent()
                    } else {
                        border_subtle()
                    }
                })
                .bg(rgb(hex)),
        )
        .child(text(label).text_size(px(9.5)).text_color(text_muted()))
}

// ── Inspector Tab Panels ──────────────────────────────────────────────────────

fn range_value([min, max]: [f32; 2], fraction: f32) -> f32 {
    min + (max - min) * fraction.clamp(0.0, 1.0)
}

fn range_fraction([min, max]: [f32; 2], value: f32) -> f32 {
    if min == max {
        0.0
    } else {
        ((value - min) / (max - min)).clamp(0.0, 1.0)
    }
}

fn build_style_tab(ctx: StudioCtx, reinf_open: Signal<bool>) -> impl IntoElement {
    let mut panel = view().flex_col().gap(px(10.0));

    // 1. Quick Presets
    let mut preset_grid = view().flex_row().flex_wrap().gap(px(5.0));
    for p in PRESETS {
        let c = ctx.clone();
        let active_sig = ctx.active_preset;
        let id = p.id;
        let (label, dot_hex) = preset_meta(id);
        preset_grid = preset_grid.child(preset_chip(
            label,
            dot_hex,
            move || active_sig.get() == Some(id),
            move || c.apply_preset(id),
        ));
    }
    let keep_on_preset = ctx.keep_accessories_on_preset;
    panel = panel.child(
        card()
            .child(
                view()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .child(card_title("快速预设"))
                    .child(
                        view()
                            .px(px(9.0))
                            .py(px(4.5))
                            .rounded(px(6.0))
                            .border(px(1.0))
                            .border_color(move || {
                                if keep_on_preset.get() {
                                    bg_accent()
                                } else {
                                    border_subtle()
                                }
                            })
                            .bg(move || {
                                if keep_on_preset.get() {
                                    bg_accent_soft()
                                } else {
                                    bg_hover()
                                }
                            })
                            .cursor_pointer()
                            .on_press(move |_: &PressEvent| {
                                keep_on_preset.set(!keep_on_preset.get());
                            })
                            .child(
                                text(move || {
                                    if keep_on_preset.get() {
                                        "保留配饰: 开"
                                    } else {
                                        "保留配饰: 关"
                                    }
                                })
                                .text_size(px(11.0))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(move || {
                                    if keep_on_preset.get() {
                                        rgb(0xffffff)
                                    } else {
                                        text_primary()
                                    }
                                }),
                            ),
                    ),
            )
            .child(preset_grid),
    );

    let recipe = ctx.recipe;
    let clear_decoration = ctx.clone();
    panel = panel.child(when(
        move || recipe.get().has_legacy_decoration(),
        move || {
            let c = clear_decoration.clone();
            card()
                .child(card_title("旧版装饰"))
                .child(subtle_label("此配方的旧版装饰仍会预览和导出。"))
                .child(action_button(
                    "只移除装饰",
                    || false,
                    move || c.mutate(Recipe::clear_legacy_decoration),
                ))
        },
    ));

    // 2. Cut & Silhouette (progressive disclosure for welt controls)
    let mut cut_seg = segmented_well().w_full();
    for cut in CutType::ALL {
        let c1 = ctx.clone();
        let c2 = ctx.clone();
        cut_seg = cut_seg.child(seg_item(
            cut_label(cut),
            move || c1.recipe.get().silhouette.cut_type == cut,
            move || {
                c2.mutate(|r| {
                    r.silhouette.cut_type = cut;
                    r.silhouette.s_end = r.default_s_end_for_cut(cut);
                });
            },
        ));
    }
    let c_s_start = ctx.clone();
    let r_s_start = ctx.recipe;
    let c_s_end = ctx.clone();
    let r_s_end = ctx.recipe;
    let c_welt_height = ctx.clone();
    let r_welt_height = ctx.recipe;
    let r_welt_check = ctx.recipe;
    let c_squish = ctx.clone();
    let r_squish = ctx.recipe;

    panel = panel.child(
        card()
            .child(card_title("长度与版型"))
            .child(cut_seg)
            .child(when(
                move || {
                    let [min, max] = r_s_start.get().silhouette.coverage_start_edit_bounds();
                    min < max
                },
                move || {
                    let c = c_s_start.clone();
                    studio_slider(
                        "下缘高度",
                        0.0,
                        1.0,
                        move || {
                            let sil = r_s_start.get().silhouette;
                            range_fraction(sil.coverage_start_edit_bounds(), sil.coverage_bounds()[0])
                        },
                        move |_| {
                            format!("{:.1}%", r_s_start.get().silhouette.coverage_bounds()[0] * 100.0)
                        },
                        move |t| {
                            c.mutate(|rc| {
                                let sil = &mut rc.silhouette;
                                sil.set_coverage_start(range_value(sil.coverage_start_edit_bounds(), t));
                            });
                        },
                    )
                },
            ))
            .child(when(
                move || {
                    let [min, max] = r_s_start.get().silhouette.coverage_start_edit_bounds();
                    min == max
                },
                move || {
                    text(move || {
                        format!(
                            "下缘高度 {:.1}%（当前长度限制）",
                            r_s_start.get().silhouette.coverage_bounds()[0] * 100.0
                        )
                    })
                    .text_size(px(10.5))
                    .text_color(text_secondary())
                },
            ))
            .child(studio_slider(
                "袜口高度",
                0.0,
                1.0,
                move || {
                    let sil = r_s_end.get().silhouette;
                    range_fraction(sil.coverage_end_edit_bounds(), sil.coverage_bounds()[1])
                },
                move |_| format!("{:.1}%", r_s_end.get().silhouette.coverage_bounds()[1] * 100.0),
                move |t| {
                    c_s_end.mutate(|rc| {
                        let sil = &mut rc.silhouette;
                        sil.set_coverage_end(range_value(sil.coverage_end_edit_bounds(), t));
                    });
                },
            ))
            .child(when(
                move || r_welt_check.get().silhouette.has_welt(),
                move || {
                    let cs = c_squish.clone();
                    let rs = r_squish;
                    let cw = c_welt_height.clone();
                    let rw = r_welt_height;
                    view()
                        .flex_col()
                        .gap(px(7.0))
                        .pt(px(2.0))
                        .child(studio_slider(
                            "大腿勒肉感",
                            0.0,
                            1.0,
                            move || rs.get().silhouette.thigh_squish,
                            |v| format!("{:.0}%", v * 100.0),
                            move |v| cs.mutate(|rc| rc.silhouette.thigh_squish = v),
                        ))
                        .child(studio_slider(
                            "袜口宽度",
                            0.015,
                            0.14,
                            move || rw.get().silhouette.welt_height,
                            |v| format!("{:.1}% 全长", v * 100.0),
                            move |v| cw.mutate(|rc| rc.silhouette.welt_height = v),
                        ))
                },
            )),
    );

    // 3. Key Detail Switches
    let c_toe1 = ctx.clone();
    let c_toe2 = ctx.clone();
    panel = panel.child(
        card()
            .child(card_title("细节开关"))
            .child(switch_row(
                "露趾设计",
                move || c_toe1.recipe.get().silhouette.open_toe,
                move || c_toe2.mutate(|rc| rc.silhouette.open_toe = !rc.silhouette.open_toe),
            )),
    );

    // 4. Collapsible Reinforcement Controls
    let c_rt1 = ctx.clone();
    let c_rt2 = ctx.clone();
    let c_rh1 = ctx.clone();
    let c_rh2 = ctx.clone();
    let c_rg1 = ctx.clone();
    let c_rg2 = ctx.clone();
    panel = panel.child(collapsible_card(
        "加固区设置",
        "脚尖 · 脚跟 · 腰头",
        reinf_open,
        move || {
            let t1 = c_rt1.clone();
            let t2 = c_rt2.clone();
            let h1 = c_rh1.clone();
            let h2 = c_rh2.clone();
            let g1 = c_rg1.clone();
            let g2 = c_rg2.clone();
            view()
                .flex_col()
                .gap(px(5.0))
                .child(switch_row(
                    "脚尖阴影加固",
                    move || t1.recipe.get().textile.reinforced_toe,
                    move || t2.mutate(|rc| rc.textile.reinforced_toe = !rc.textile.reinforced_toe),
                ))
                .child(switch_row(
                    "脚跟水滴加固",
                    move || h1.recipe.get().textile.reinforced_heel,
                    move || {
                        h2.mutate(|rc| rc.textile.reinforced_heel = !rc.textile.reinforced_heel)
                    },
                ))
                .child(switch_row(
                    "腰头加固",
                    move || g1.recipe.get().textile.reinforced_gusset,
                    move || {
                        g2.mutate(|rc| rc.textile.reinforced_gusset = !rc.textile.reinforced_gusset)
                    },
                ))
        },
    ));

    panel
}

// Edit in display sRGB while keeping the recipe and shading inputs linear.
pub(super) fn srgb_byte(linear: f32) -> u8 {
    let v = if linear <= 0.003_130_8 {
        12.92 * linear
    } else {
        1.055 * linear.powf(1.0 / 2.4) - 0.055
    };
    (255.0 * v).round() as u8
}

fn linear_channel(byte: f32) -> f32 {
    let v = byte.round() / 255.0;
    if v <= 0.04045 {
        v / 12.92
    } else {
        ((v + 0.055) / 1.055).powf(2.4)
    }
}

fn rgb_editor(
    ctx: StudioCtx,
    get: impl Fn(&Recipe) -> [f32; 3] + Copy + 'static,
    set: impl Fn(&mut Recipe, [f32; 3]) + Copy + 'static,
) -> impl IntoElement {
    let recipe = ctx.recipe;
    let mut row = view().flex_row().items_center().gap(px(8.0)).child(
        view()
            .w(px(22.0))
            .h(px(30.0))
            .rounded(px(5.0))
            .border(px(1.0))
            .border_color(rgba(0xffffff38))
            .bg(move || {
                let [r, g, b] = get(&recipe.get()).map(srgb_byte);
                rgb(u32::from_be_bytes([0, r, g, b]))
            }),
    );
    for (i, label) in ["R", "G", "B"].into_iter().enumerate() {
        let edit = ctx.clone();
        row = row.child(view().flex_1().child(studio_slider(
            label,
            0.0,
            255.0,
            move || srgb_byte(get(&recipe.get())[i]) as f32,
            |v| format!("{v:.0}"),
            move |v| {
                edit.mutate(|rc| {
                    let mut color = get(rc);
                    color[i] = linear_channel(v);
                    set(rc, color);
                })
            },
        )));
    }
    row
}

fn optional_color(
    ctx: StudioCtx,
    label: &'static str,
    get: fn(&Recipe) -> Option<[f32; 3]>,
    set: fn(&mut Recipe, Option<[f32; 3]>),
    initial: [f32; 3],
) -> impl IntoElement {
    let recipe = ctx.recipe;
    let toggle = ctx.clone();
    let last_color = signal(initial);
    view()
        .flex_col()
        .gap(px(5.0))
        .child(switch_row(
            label,
            move || get(&recipe.get()).is_some(),
            move || {
                toggle.mutate(|rc| {
                    if let Some(color) = get(rc) {
                        last_color.set(color);
                        set(rc, None);
                    } else {
                        set(rc, Some(last_color.get()));
                    }
                })
            },
        ))
        .child(when(
            move || get(&recipe.get()).is_some(),
            move || {
                rgb_editor(
                    ctx.clone(),
                    move |rc| get(rc).unwrap_or(initial),
                    move |rc, color| set(rc, Some(color)),
                )
            },
        ))
}

mod components;
mod wear;
mod industrial_panel;

#[derive(Clone, Copy, PartialEq, Eq)]
enum MaterialSubTab {
    Look,
    Yarn,
    Mechanics,
    Render,
}

impl MaterialSubTab {
    const ALL: [MaterialSubTab; 4] = [
        MaterialSubTab::Look,
        MaterialSubTab::Yarn,
        MaterialSubTab::Mechanics,
        MaterialSubTab::Render,
    ];

    fn label(self) -> &'static str {
        match self {
            MaterialSubTab::Look => "外观",
            MaterialSubTab::Yarn => "纱线",
            MaterialSubTab::Mechanics => "力学",
            MaterialSubTab::Render => "渲染",
        }
    }
}

fn highlight_control(
    ctx: &StudioCtx,
    label: &'static str,
    field: fn(&mut Recipe) -> &mut Option<f32>,
    automatic: fn(&Recipe) -> f32,
    degrees: bool,
) -> impl IntoElement {
    let recipe = ctx.recipe;
    let toggle = ctx.clone();
    let slider = ctx.clone();
    view()
        .flex_col()
        .child(switch_row(
            label,
            move || field(&mut recipe.get()).is_some(),
            move || {
                toggle.mutate(|rc| {
                    let initial = automatic(rc);
                    let value = field(rc);
                    *value = value.is_none().then_some(initial);
                });
            },
        ))
        .child(when(
            move || field(&mut recipe.get()).is_some(),
            move || {
                let edit = slider.clone();
                components::stepper_slider(
                    label,
                    "",
                    0.0,
                    1.0,
                    0.01,
                    move || field(&mut recipe.get()).unwrap_or_default(),
                    move |v| {
                        if degrees {
                            format!("{:.1}°", v * 180.0)
                        } else {
                            format!("{:.0}%", v * 100.0)
                        }
                    },
                    move |v| {
                        edit.mutate(|rc| {
                            if let Some(value) = field(rc) {
                                *value = v;
                            }
                        })
                    },
                )
            },
        ))
}

fn build_material_tab(ctx: StudioCtx, _openpbr_open: Signal<bool>) -> impl IntoElement {
    let subtab = signal(MaterialSubTab::Look);
    let expert_mode = signal(false);
    let active_comp = signal(0usize);

    let mut sub_seg = segmented_well().flex_1();
    for st in MaterialSubTab::ALL {
        sub_seg = sub_seg.child(seg_item(
            st.label(),
            move || subtab.get() == st,
            move || subtab.set(st),
        ));
    }

    let mode_toggle = action_button(
        "工程",
        move || expert_mode.get(),
        move || expert_mode.set(!expert_mode.get()),
    );

    // ── Sub-tab 1: Look (Weave, Craft Quick-Presets, Colors, Optical Controls) ──
    let ctx_look = ctx.clone();
    let look_body = move || {
        let ctx = ctx_look.clone();
        let mut weave_seg = segmented_well().w_full();
        for w in WeaveType::ALL {
            let c1 = ctx.clone();
            let c2 = ctx.clone();
            weave_seg = weave_seg.child(seg_item(
                weave_label(w),
                move || c1.recipe.get().textile.weave_type == w,
                move || {
                    let mut changed = false;
                    let linked = c2.denier_linked.get();
                    c2.mutate(|rc| {
                        if rc.textile.weave_type != w {
                            rc.textile.weave_type = w;
                            rc.industrial =
                                reachin_core::industrial::IndustrialSpec::for_weave_default(w);
                            if linked {
                                rc.sync_denier_from_industrial();
                            }
                            changed = true;
                        }
                    });
                    if changed {
                        c2.industrial_draft
                            .set(Draft::new(&c2.recipe.get().industrial));
                    }
                },
            ));
        }

        let mut craft_grid = view().flex_row().flex_wrap().gap(px(5.0));
        for preset in &crate::industrial::YARN_CRAFT_PRESETS {
            let c_p = ctx.clone();
            let id = preset.id;
            craft_grid = craft_grid.child(
                view()
                    .tooltip(components::tip_box(preset.summary))
                    .child(action_button(preset.label, || false, move || {
                        if let Some((weave, spec, denier, oil, sheen)) =
                            crate::industrial::build_yarn_craft_preset(id)
                        {
                            let linked = c_p.denier_linked.get();
                            c_p.mutate(|rc| {
                                rc.textile.weave_type = weave;
                                rc.industrial = spec.clone();
                                rc.textile.oiliness = oil;
                                rc.textile.sheen = sheen;
                                if linked {
                                    rc.sync_denier_from_industrial();
                                } else {
                                    rc.textile.denier = denier;
                                }
                            });
                            c_p.industrial_draft
                                .set(Draft::new(&c_p.recipe.get().industrial));
                        }
                    })),
            );
        }

        let mut ref_grid = view().flex_row().flex_wrap().gap(px(5.0));
        for preset in &crate::industrial::REFERENCE_LOOK_PRESETS {
            let c_r = ctx.clone();
            let id = preset.id;
            ref_grid = ref_grid.child(
                view()
                    .tooltip(components::tip_box(preset.summary))
                    .child(action_button(preset.label, || false, move || {
                        c_r.mutate(|rc| {
                            crate::industrial::apply_reference_look(id, rc);
                        });
                        c_r.industrial_draft
                            .set(Draft::new(&c_r.recipe.get().industrial));
                    })),
            );
        }

        let mut pattern_grid = view().flex_row().flex_wrap().gap(px(5.0));
        for pat in PatternType::ALL {
            let c_sel = ctx.clone();
            let c_set = ctx.clone();
            pattern_grid = pattern_grid.child(action_button(
                pattern_label(pat),
                move || c_sel.recipe.get().textile.pattern == pat,
                move || c_set.mutate(|rc| rc.textile.pattern = pat),
            ));
        }

        let r_pat_vis = ctx.recipe;
        let r_pat_s = ctx.recipe;
        let c_pat_s = ctx.clone();
        let r_pat_o = ctx.recipe;
        let c_pat_o = ctx.clone();
        let ctx_pat_col = ctx.clone();

        let mut yarn_row = view().flex_row().items_center().justify_between();
        for (label, linear) in YARN_COLORS {
            yarn_row = yarn_row.child(yarn_swatch(label, linear, ctx.clone()));
        }
        let mut skin_row = view().flex_row().items_center().justify_between();
        for (label, hex, linear) in SKIN_TONES {
            skin_row = skin_row.child(skin_swatch(label, hex, linear, ctx.clone()));
        }

        let c_link = ctx.clone();
        let c_d = ctx.clone();
        let r_d = ctx.recipe;
        let d_linked = ctx.denier_linked;
        let d_linked_hint = ctx.denier_linked;
        let transmission = ctx.clone();
        let c_o = ctx.clone();
        let r_o = ctx.recipe;
        let c_sh = ctx.clone();
        let r_sh = ctx.recipe;
        let r_m = ctx.recipe;
        let relief = ctx.clone();
        let variation = ctx.clone();

        view()
            .flex_col()
            .gap(px(9.0))
            .child(
                card()
                    .child(card_title("织法与工艺快选"))
                    .child(weave_seg)
                    .child(subtle_label("纱线工艺快捷预设（悬停查看说明）"))
                    .child(craft_grid)
                    .child(subtle_label("参考质感样板（一键复现）"))
                    .child(ref_grid),
            )
            .child(
                card()
                    .child(card_title("织物组织与提花"))
                    .child(pattern_grid)
                    .child(when(
                        move || r_pat_vis.get().textile.pattern != PatternType::None,
                        move || {
                            let c_ps = c_pat_s.clone();
                            let c_po = c_pat_o.clone();
                            let ctx_pc = ctx_pat_col.clone();
                            view()
                                .flex_col()
                                .gap(px(6.0))
                                .child(components::compact_pair_row(
                                    components::stepper_slider(
                                        "花型缩放",
                                        "提花/镂空花型的平铺密度比例",
                                        0.25,
                                        4.0,
                                        0.1,
                                        move || r_pat_s.get().textile.pattern_scale,
                                        |v| format!("{v:.2}×"),
                                        move |v| c_ps.mutate(|rc| rc.textile.pattern_scale = v),
                                    ),
                                    components::stepper_slider(
                                        "花型强度",
                                        "控制提花浮雕深度或镂空开孔混入比例",
                                        0.0,
                                        1.0,
                                        0.02,
                                        move || r_pat_o.get().textile.pattern_opacity,
                                        |v| format!("{:.0}%", v * 100.0),
                                        move |v| c_po.mutate(|rc| rc.textile.pattern_opacity = v),
                                    ),
                                ))
                                .child(optional_color(
                                    ctx_pc,
                                    "自定义花型纱线色",
                                    |rc| rc.textile.pattern_color,
                                    |rc, color| rc.textile.pattern_color = color,
                                    [0.12, 0.10, 0.11],
                                ))
                        },
                    )),
            )
            .child(
                card()
                    .child(card_title("色彩与肤色"))
                    .child(subtle_label("纱线颜色"))
                    .child(yarn_row)
                    .child(rgb_editor(
                        ctx.clone(),
                        |rc| rc.textile.base_color,
                        |rc, color| rc.textile.base_color = color,
                    ))
                    .child(optional_color(
                        ctx.clone(),
                        "渐变至袜口颜色",
                        |rc| rc.textile.top_color,
                        |rc, color| rc.textile.top_color = color,
                        [0.22, 0.055, 0.085],
                    ))
                    .child(subtle_label("人台肤色"))
                    .child(skin_row),
            )
            .child(
                card()
                    .child(card_title("光学外观"))
                    .child(switch_row(
                        "旦数随纱线联动",
                        move || d_linked.get(),
                        move || {
                            let next = !d_linked.get();
                            d_linked.set(next);
                            if next {
                                c_link.mutate(|rc| rc.sync_denier_from_industrial());
                            }
                        },
                    ))
                    .child(components::stepper_slider(
                        "光学等效旦数",
                        "控制透肤吸收与厚度（手动拖动将切换为覆盖模式）",
                        5.0,
                        180.0,
                        1.0,
                        move || r_d.get().textile.denier,
                        format_denier,
                        move |v| {
                            d_linked.set(false);
                            c_d.mutate(|rc| rc.textile.denier = v);
                        },
                    ))
                    .child(
                        text(move || {
                            if d_linked_hint.get() {
                                "已联动 · 随组分/包覆结构实时更新成纱估算 D".to_owned()
                            } else {
                                "手动覆盖 · 拖动纱线参数不再改写光学旦数".to_owned()
                            }
                        })
                        .text_color(text_muted())
                        .text_size(px(10.0)),
                    )
                    .child(components::compact_pair_row(
                        components::stepper_slider(
                            "油光亮泽",
                            "控制涂层权重与高光锐度",
                            0.0,
                            1.0,
                            0.02,
                            move || r_o.get().textile.oiliness,
                            |v| format!("{:.0}%", v * 100.0),
                            move |v| c_o.mutate(|rc| rc.textile.oiliness = v),
                        ),
                        components::stepper_slider(
                            "微纤维丝光",
                            "控制 Charlie 绒光权重与掠射柔亮",
                            0.0,
                            1.0,
                            0.02,
                            move || r_sh.get().textile.sheen,
                            |v| format!("{:.0}%", v * 100.0),
                            move |v| c_sh.mutate(|rc| rc.textile.sheen = v),
                        ),
                    ))
                    .child(components::compact_pair_row(
                        components::stepper_slider(
                            "透肤敏感度",
                            "拉伸率对透肤指数的幂次敏感度",
                            0.2,
                            3.0,
                            0.05,
                            move || r_d.get().textile.stretch_power,
                            |v| format!("{v:.2}"),
                            move |v| transmission.mutate(|rc| rc.textile.stretch_power = v),
                        ),
                        components::stepper_slider(
                            "纤维起伏",
                            "微结构法线与高度凹凸强度",
                            0.0,
                            2.0,
                            0.05,
                            move || r_m.get().textile.fiber_relief,
                            |v| format!("{v:.2}×"),
                            move |v| relief.mutate(|rc| rc.textile.fiber_relief = v),
                        ),
                    ))
                    .child(components::stepper_slider(
                        "纱线不均度",
                        "沿线圈与周向的自然染色/捻度波动",
                        0.0,
                        1.0,
                        0.02,
                        move || r_m.get().textile.yarn_variation,
                        |v| format!("{:.0}%", v * 100.0),
                        move |v| variation.mutate(|rc| rc.textile.yarn_variation = v),
                    ))
                    .child(subtle_label("写实模式下默认启用单丝方向散射与聚合物光学耦合")),
            )
    };

    // ── Sub-tab 4: Render & OpenPBR 1.39 IR ──
    let ctx_render = ctx.clone();
    let render_body = move || {
        let ctx = ctx_render.clone();
        let preview = ctx.bundle_ui;
        let scattering = ctx.clone();
        let filtering = ctx.clone();
        let mut style_seg = segmented_well().w_full();
        for st in StyleProfile::ALL {
            let c1 = ctx.clone();
            let c2 = ctx.clone();
            style_seg = style_seg.child(seg_item(
                style_label(st),
                move || c1.recipe.get().style.profile == st,
                move || c2.mutate(|rc| rc.style.profile = st),
            ));
        }
        let mut debug_seg = segmented_well().w_full();
        let mut strain_seg = segmented_well().w_full();
        for dv in DebugViewMode::ALL {
            let c1 = ctx.clone();
            let c2 = ctx.clone();
            let button = seg_item(
                debug_label(dv),
                move || c1.recipe.get().style.debug_view == dv,
                move || c2.mutate(|rc| rc.style.debug_view = dv),
            );
            if dv.as_u32() >= 4 && dv.as_u32() <= 7 {
                strain_seg = strain_seg.child(button);
            } else {
                debug_seg = debug_seg.child(button);
            }
        }
        let r_npr_check = ctx.recipe;
        let c_npr = ctx.clone();
        let r_npr = ctx.recipe;
        let c_rim = ctx.clone();
        let r_rim = ctx.recipe;
        let c_dof = ctx.clone();
        let r_dof = ctx.recipe;
        let c_bloom = ctx.clone();
        let r_bloom = ctx.recipe;
        let c_fly = ctx.clone();
        let r_fly = ctx.recipe;
        let c_hdri_load = ctx.clone();
        let c_hdri_clear = ctx.clone();
        let r_hdri = ctx.hdri_name;
        let r_hdri_lbl = ctx.hdri_name;
        let r_hdri_rot = ctx.recipe;
        let c_hdri_rot = ctx.clone();
        let r_hdri_exp = ctx.recipe;
        let c_hdri_exp = ctx.clone();
        let c_fx_on = ctx.clone();
        let c_fx_off = ctx.clone();
        let c_coat_mode = ctx.clone();
        let c_coat_weight = ctx.clone();
        let r_coat = ctx.recipe;
        let c_coat_roughness_mode = ctx.clone();
        let c_coat_roughness = ctx.clone();
        let c_roughness_mode = ctx.clone();
        let c_roughness_value = ctx.clone();
        let r_roughness = ctx.recipe;
        let c_specular_mode = ctx.clone();
        let c_specular_weight = ctx.clone();
        let r_specular = ctx.recipe;
        let r1 = ctx.recipe;
        let r2 = ctx.recipe;
        let r3 = ctx.recipe;
        let r4 = ctx.recipe;
        let r5 = ctx.recipe;
        let r6 = ctx.recipe;
        let r7 = ctx.recipe;

        view()
            .flex_col()
            .gap(px(9.0))
            .child(
                card()
                    .child(card_title("纤维束散射 · 实验预览"))
                    .child(switch_row("分层反射与透射", move || preview.get().enabled,
                        move || scattering.toggle_bundle(false)))
                    .child(when(move || preview.get().enabled, move || {
                        let edit = filtering.clone();
                        switch_row("方向分布过滤", move || preview.get().filter,
                            move || edit.toggle_bundle(true))
                    }))
                    .child(text(move || preview.get().label()).text_size(px(11.0)).text_color(text_muted()))
                    .child(subtle_label("仅影响当前视口。需有效针织坐标，首次构建可能稍慢。")),
            )
            .child(
                card()
                    .child(card_title("渲染风格与调试"))
                    .child(style_seg)
                    .child(when(
                        move || r_npr_check.get().style.profile == StyleProfile::AnimeNpr,
                        move || {
                            let cn = c_npr.clone();
                            let rn = r_npr;
                            components::stepper_slider(
                                "色阶数 (NPR)",
                                "二次元透肤量化色阶",
                                2.0,
                                8.0,
                                1.0,
                                move || rn.get().style.npr_steps,
                                |v| format!("{:.0}", v.round()),
                                move |v| cn.mutate(|rc| rc.style.npr_steps = v.round()),
                            )
                        },
                    ))
                    .child(components::stepper_slider(
                        "轮廓光强度",
                        "掠射边缘逆光强化",
                        0.0,
                        1.0,
                        0.02,
                        move || r_rim.get().style.rim_strength,
                        |v| format!("{:.0}%", v * 100.0),
                        move |v| c_rim.mutate(|rc| rc.style.rim_strength = v),
                    ))
                    .child(subtle_label("调试视图"))
                    .child(debug_seg)
                    .child(subtle_label("织物应变 · 蓝 → 红  0.5× 至 2×  ·  剪切 −1 至 +1"))
                    .child(strain_seg),
            )
            .child(
                card()
                    .child(
                        view()
                            .flex_row()
                            .items_center()
                            .justify_between()
                            .child(card_title("影棚光学与后处理"))
                            .child(
                                view()
                                    .flex_row()
                                    .gap(px(4.0))
                                    .child(action_button("开启电影棚效", || false, move || {
                                        c_fx_on.mutate(|rc| {
                                            rc.style.macro_dof = 0.40;
                                            rc.style.bloom_strength = 0.20;
                                            rc.style.flyaway_fuzz = 0.45;
                                        });
                                    }))
                                    .child(action_button("关闭后处理", || false, move || {
                                        c_fx_off.mutate(|rc| {
                                            rc.style.macro_dof = 0.0;
                                            rc.style.bloom_strength = 0.0;
                                            rc.style.flyaway_fuzz = 0.0;
                                        });
                                    })),
                            ),
                    )
                    .child(components::stepper_slider(
                        "微距浅景深",
                        "仅在微距相机距离下生效（16 采样 Vogel 散景与前景防溢色）",
                        0.0,
                        1.0,
                        0.05,
                        move || r_dof.get().style.macro_dof,
                        |v| format!("{:.0}%", v * 100.0),
                        move |v| c_dof.mutate(|rc| rc.style.macro_dof = v),
                    ))
                    .child(components::compact_pair_row(
                        components::stepper_slider(
                            "高光柔辉",
                            "线性 HDR 软高光溢出（Bloom）",
                            0.0,
                            1.0,
                            0.05,
                            move || r_bloom.get().style.bloom_strength,
                            |v| format!("{:.0}%", v * 100.0),
                            move |v| c_bloom.mutate(|rc| rc.style.bloom_strength = v),
                        ),
                        components::stepper_slider(
                            "轮廓飞毛",
                            "双层外扩壳层微纤维剪影绒丝",
                            0.0,
                            1.0,
                            0.05,
                            move || r_fly.get().style.flyaway_fuzz,
                            |v| format!("{:.0}%", v * 100.0),
                            move |v| c_fly.mutate(|rc| rc.style.flyaway_fuzz = v),
                        ),
                    ))
                    .child(
                        view()
                            .flex_row()
                            .items_center()
                            .justify_between()
                            .child(
                                view()
                                    .flex_row()
                                    .gap(px(4.0))
                                    .child(action_button("加载 HDRI", || false, move || {
                                        c_hdri_load.open_hdri_dialog();
                                    }))
                                    .child(action_button("恢复内置", || false, move || {
                                        c_hdri_clear.clear_local_hdri();
                                    })),
                            )
                            .child(
                                text(move || r_hdri_lbl.get()
                                    .unwrap_or_else(|| "内置程序化影棚 IBL".to_owned()))
                                .text_size(px(10.5))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(text_muted()),
                            ),
                    )
                    .child(when(
                        move || r_hdri.get().is_some(),
                        move || {
                            let r_rot = r_hdri_rot;
                            let c_rot = c_hdri_rot.clone();
                            let r_exp = r_hdri_exp;
                            let c_exp = c_hdri_exp.clone();
                            components::compact_pair_row(
                                components::stepper_slider(
                                    "HDRI 旋转",
                                    "水平旋转外部影棚环境贴图",
                                    0.0,
                                    360.0,
                                    15.0,
                                    move || r_rot.get().style.env_hdri_rotation_deg,
                                    |v| format!("{v:.0}°"),
                                    move |v| c_rot.mutate(|rc| rc.style.env_hdri_rotation_deg = v),
                                ),
                                components::stepper_slider(
                                    "HDRI 曝光",
                                    "外部影棚环境光强度倍率",
                                    0.25,
                                    3.0,
                                    0.05,
                                    move || r_exp.get().style.env_hdri_exposure,
                                    |v| format!("{v:.2}x"),
                                    move |v| c_exp.mutate(|rc| rc.style.env_hdri_exposure = v),
                                ),
                            )
                        },
                    ))
                    .child(subtle_label("HDRI 为本地预览，不随配方导出；支持 8MP、128MiB 以内 RGBE/PFM"))
                    .child(subtle_label("HDR 双层透射、2048px PCSS 软阴影、RGB 次表面散射与 GGX 影棚 IBL 已默认启用")),
            )
            .child(
                card()
                    .child(card_title("基础涂层覆写"))
                    .child(switch_row(
                        "独立基础 PBR 涂层",
                        move || r_coat.get().textile.coat_weight_override.is_some(),
                        move || {
                            c_coat_mode.mutate(|rc| {
                                rc.textile.coat_weight_override =
                                    if rc.textile.coat_weight_override.is_some() {
                                        None
                                    } else {
                                        Some(OpenPbrSurface::from_recipe(rc).coat_weight)
                                    };
                            });
                        },
                    ))
                    .child(subtle_label("关闭时随油光和织法；独立时仅调基础涂层权重"))
                    .child(when(
                        move || r_coat.get().textile.coat_weight_override.is_some(),
                        move || {
                            let edit = c_coat_weight.clone();
                            components::stepper_slider(
                                "基础涂层权重",
                                "",
                                0.0,
                                1.0,
                                0.02,
                                move || r_coat.get().textile.coat_weight_override.unwrap_or_default(),
                                |v| format!("{:.0}%", v * 100.0),
                                move |v| {
                                    edit.mutate(|rc| {
                                        if let Some(weight) = &mut rc.textile.coat_weight_override {
                                            *weight = v;
                                        }
                                    })
                                },
                            )
                        },
                    ))
                    .child(switch_row(
                        "独立涂层粗糙度",
                        move || r_coat.get().textile.coat_roughness_override.is_some(),
                        move || {
                            c_coat_roughness_mode.mutate(|rc| {
                                rc.textile.coat_roughness_override =
                                    if rc.textile.coat_roughness_override.is_some() {
                                        None
                                    } else {
                                        Some(OpenPbrSurface::from_recipe(rc).coat_roughness)
                                    };
                            });
                        },
                    ))
                    .child(when(
                        move || r_coat.get().textile.coat_roughness_override.is_some(),
                        move || {
                            let edit = c_coat_roughness.clone();
                            components::stepper_slider(
                                "涂层粗糙度",
                                "",
                                0.0,
                                1.0,
                                0.02,
                                move || r_coat.get().textile.coat_roughness_override.unwrap_or_default(),
                                |v| format!("{v:.2}"),
                                move |v| {
                                    edit.mutate(|rc| {
                                        if let Some(value) = &mut rc.textile.coat_roughness_override {
                                            *value = v;
                                        }
                                    })
                                },
                            )
                        },
                    )),
            )
            .child(
                card()
                    .child(card_title("主高光粗糙度覆写"))
                    .child(switch_row(
                        "独立主高光粗糙度",
                        move || r_roughness.get().textile.specular_roughness_override.is_some(),
                        move || {
                            c_roughness_mode.mutate(|rc| {
                                rc.textile.specular_roughness_override =
                                    if rc.textile.specular_roughness_override.is_some() {
                                        None
                                    } else {
                                        Some(OpenPbrSurface::from_recipe(rc).specular_roughness)
                                    };
                            });
                        },
                    ))
                    .child(subtle_label("关闭时自动推导；开启后保留织纹和张力的局部调制"))
                    .child(when(
                        move || r_roughness.get().textile.specular_roughness_override.is_some(),
                        move || {
                            let edit = c_roughness_value.clone();
                            components::stepper_slider(
                                "主高光粗糙度",
                                "仅覆盖基础镜面反射粗糙度，不改变涂层、绒光或透肤",
                                0.0,
                                1.0,
                                0.02,
                                move || {
                                    r_roughness.get().textile.specular_roughness_override
                                        .unwrap_or_default()
                                },
                                |v| format!("{v:.2}"),
                                move |v| {
                                    edit.mutate(|rc| {
                                        if let Some(value) = &mut rc.textile.specular_roughness_override {
                                            *value = v;
                                        }
                                    })
                                },
                            )
                        },
                    )),
            )
            .child(
                card()
                    .child(card_title("主镜面反射权重"))
                    .child(switch_row(
                        "独立主镜面反射权重",
                        move || r_specular.get().textile.specular_weight_override.is_some(),
                        move || {
                            c_specular_mode.mutate(|rc| {
                                rc.textile.specular_weight_override =
                                    if rc.textile.specular_weight_override.is_some() {
                                        None
                                    } else {
                                        Some(OpenPbrSurface::from_recipe(rc).specular_weight)
                                    };
                            });
                        },
                    ))
                    .child(subtle_label("不改变透肤或涂层、绒光；NPR 人工高光不受此控制"))
                    .child(when(
                        move || r_specular.get().textile.specular_weight_override.is_some(),
                        move || {
                            let edit = c_specular_weight.clone();
                            components::stepper_slider(
                                "主镜面反射权重",
                                "",
                                0.0,
                                1.0,
                                0.02,
                                move || r_specular.get().textile.specular_weight_override.unwrap_or(1.0),
                                |v| format!("{:.0}%", v * 100.0),
                                move |v| {
                                    edit.mutate(|rc| {
                                        if let Some(weight) = &mut rc.textile.specular_weight_override {
                                            *weight = v;
                                        }
                                    })
                                },
                            )
                        },
                    )),
            )
            .child(
                card()
                    .child(card_title("主高光与微结构"))
                    .child(highlight_control(&ctx, "各向异性", |r| &mut r.textile.anisotropy_override,
                        |r| OpenPbrSurface::from_recipe(r).specular_roughness_anisotropy, false))
                    .child(highlight_control(&ctx, "纤维轴旋转", |r| &mut r.textile.axis_rotation_override, |_| 0.0, true))
                    .child(highlight_control(&ctx, "微法线强度", |r| &mut r.textile.micro_normal_override, |_| 1.0, false))
                    .child(highlight_control(&ctx, "粗糙度变化", |r| &mut r.textile.roughness_variation_override, |_| 1.0, false))
                    .child(subtle_label("关闭恢复自动值。Blender 旋转需开启针织方向并提供有效切线。")),
            )
            .child(
                card()
                    .child(card_title("OpenPBR 1.39 只读 IR"))
                    .child(openpbr_row("Base Roughness", move || {
                        format!(
                            "{:.2}",
                            OpenPbrSurface::from_recipe(&r1.get()).base_diffuse_roughness
                        )
                    }))
                    .child(openpbr_row("Spec Rough / Aniso", move || {
                        let m = OpenPbrSurface::from_recipe(&r2.get());
                        format!("{:.2} / {:.2}", m.specular_roughness, m.specular_roughness_anisotropy)
                    }))
                    .child(openpbr_row("Coat / Darkening", move || {
                        let m = OpenPbrSurface::from_recipe(&r3.get());
                        format!("{:.2} / {:.2}", m.coat_weight, m.coat_darkening)
                    }))
                    .child(openpbr_row("Fuzz / Roughness", move || {
                        let m = OpenPbrSurface::from_recipe(&r4.get());
                        format!("{:.2} / {:.2}", m.fuzz_weight, m.fuzz_roughness)
                    }))
                    .child(openpbr_row("Yarn IOR / Thin-Walled", move || {
                        let m = OpenPbrSurface::from_recipe(&r5.get());
                        format!(
                            "{:.2} / {}",
                            m.specular_ior,
                            if m.geometry_thin_walled { "ON" } else { "OFF" }
                        )
                    }))
                    .child(openpbr_row("Opacity", move || {
                        format!(
                            "{:.0}%",
                            OpenPbrSurface::from_recipe(&r6.get()).geometry_opacity * 100.0
                        )
                    }))
                    .child(openpbr_row("Beer-Lambert k / β", move || {
                        let m = OpenPbrSurface::from_recipe(&r7.get());
                        format!(
                            "{:.3} / {:.2}",
                            m.stocking_ext.absorption_k, m.stocking_ext.fresnel_beta
                        )
                    })),
            )
    };

    let ctx_yarn = ctx.clone();
    let ctx_mech = ctx.clone();

    view()
        .flex_col()
        .gap(px(9.0))
        .child(
            view()
                .flex_row()
                .items_center()
                .gap(px(6.0))
                .child(sub_seg)
                .child(mode_toggle),
        )
        .child(components::metric_kpi_strip(ctx))
        .child(when(move || subtab.get() == MaterialSubTab::Look, look_body))
        .child(when(
            move || subtab.get() == MaterialSubTab::Yarn,
            move || industrial_panel::build_yarn_subtab(ctx_yarn.clone(), active_comp, expert_mode),
        ))
        .child(when(
            move || subtab.get() == MaterialSubTab::Mechanics,
            move || industrial_panel::build_mechanics_subtab(ctx_mech.clone(), expert_mode),
        ))
        .child(when(
            move || subtab.get() == MaterialSubTab::Render,
            render_body,
        ))
}

fn build_external_body_controls(ctx: StudioCtx) -> impl IntoElement {
    let actual = ctx.recipe;
    let draft = ctx.body_input_draft;
    let auto_ctx = ctx.clone();
    let mut axes = view()
        .flex_col()
        .gap(px(4.0))
        .child(
            segmented_well()
                .w_full()
                .child(seg_item(
                    "自动推断",
                    move || draft.get().orientation.is_none(),
                    move || auto_ctx.stage_body_orientation(None),
                )),
        );
    for pair in [
        [BodyInputOrientation::YUpPositiveZ, BodyInputOrientation::YUpNegativeZ],
        [BodyInputOrientation::ZUpPositiveY, BodyInputOrientation::ZUpNegativeY],
    ] {
        let mut row = segmented_well().w_full();
        for orientation in pair {
            let select = ctx.clone();
            row = row.child(seg_item(
                body_axes_label(orientation),
                move || draft.get().orientation == Some(orientation),
                move || select.stage_body_orientation(Some(orientation)),
            ));
        }
        axes = axes.child(row);
    }

    let unit_ctx = ctx.clone();
    let apply_ctx = ctx.clone();
    let cancel_ctx = ctx.clone();
    card()
        .child(card_title("外部人台坐标与单位"))
        .child(
            text(move || format!("配方当前设置：{}", body_input_label(actual.get().body_input)))
                .text_size(px(10.5))
                .text_color(text_secondary()),
        )
        .child(subtle_label("原始坐标朝向（右手系）"))
        .child(axes)
        .child(subtle_label("原始长度单位"))
        .child(when(
            move || draft.get().orientation.is_some(),
            move || {
                let mut units = segmented_well().w_full();
                for unit in [BodyInputUnits::M, BodyInputUnits::Dm, BodyInputUnits::Cm, BodyInputUnits::Mm] {
                    let select = unit_ctx.clone();
                    units = units.child(seg_item(
                        body_unit_label(unit),
                        move || draft.get().units == Some(unit),
                        move || select.stage_body_units(unit),
                    ));
                }
                units
            },
        ))
        .child(when(
            move || draft.get().orientation.is_none(),
            move || subtle_label("单位随 Auto 自动推断"),
        ))
        .child(
            text(move || {
                let recipe = actual.get();
                let current = draft.get();
                if !current.can_apply(&recipe) {
                    "请先选择朝向与单位。尚未改变配方。"
                } else if current != BodyInputDraft::from_recipe(&recipe) {
                    "草稿尚未应用；预览与导出仍用当前配方设置。"
                } else {
                    "与当前配方一致；可重新载入以重试。"
                }
            })
            .text_size(px(10.0))
            .text_color(text_muted()),
        )
        .child(
            view()
                .flex_row()
                .gap(px(6.0))
                .child(when(
                    move || draft.get().can_apply(&actual.get()),
                    move || {
                        let apply = apply_ctx.clone();
                        action_button(
                            "应用并重新载入",
                            move || draft.get() != BodyInputDraft::from_recipe(&actual.get()),
                            move || apply.apply_body_input(),
                        )
                    },
                ))
                .child(when(
                    move || draft.get() != BodyInputDraft::from_recipe(&actual.get()),
                    move || {
                        let cancel = cancel_ctx.clone();
                        action_button("取消草稿", || false, move || cancel.cancel_body_input_draft())
                    },
                )),
        )
        .child(
            text("GLB：设置解释原始 POSITION，不含节点变换。")
                .text_size(px(10.0))
                .text_color(text_muted()),
        )
}

fn build_body_tab(ctx: StudioCtx) -> impl IntoElement {
    let mut panel = view().flex_col().gap(px(10.0));

    // 1. Mannequin Model & Finish
    let mut builtin_seg = segmented_well().w_full();
    for mannequin in BuiltinMannequin::ALL {
        let c1 = ctx.clone();
        let c2 = ctx.clone();
        builtin_seg = builtin_seg.child(seg_item(
            mannequin.label(),
            move || {
                let r = c1.recipe.get();
                !external_selected(&r) && r.pose.mannequin == mannequin
            },
            move || c2.choose_builtin(mannequin),
        ));
    }
    let mut finish_seg = segmented_well().w_full();
    for finish in MannequinFinish::ALL {
        let c1 = ctx.clone();
        let c2 = ctx.clone();
        finish_seg = finish_seg.child(seg_item(
            finish_label(finish),
            move || c1.recipe.get().pose.mannequin_finish == finish,
            move || c2.mutate(|r| r.pose.mannequin_finish = finish),
        ));
    }
    let c_import = ctx.clone();
    let r_custom_check = ctx.recipe;
    let c_reset_body = ctx.clone();
    let r_body_name = ctx.recipe;
    let body_mesh_error = ctx.body_mesh_error;
    let body_mesh_pending = ctx.body_mesh_pending;
    let external_controls = ctx.clone();
    let external_recipe = ctx.recipe;
    let local_files = signal(scan_local_mannequins());
    let c_local = ctx.clone();

    panel = panel.child(
        card()
            .child(card_title("人台模型 (CC0 1.0)"))
            .child(builtin_seg)
            .child(subtle_label("表面材质"))
            .child(finish_seg)
            .child(
                view()
                    .flex_row()
                    .gap(px(6.0))
                    .pt(px(2.0))
                    .child(
                        view()
                            .flex_1()
                            .items_center()
                            .justify_center()
                            .py(px(6.0))
                            .rounded(px(6.0))
                            .bg(bg_hover())
                            .border(px(1.0))
                            .border_color(border_subtle())
                            .cursor_pointer()
                            .on_press(move |_: &PressEvent| c_import.open_body_import_dialog())
                            .child(
                                text("导入外部人台 (OBJ / GLB)…")
                                    .text_size(px(11.0))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(text_primary()),
                            ),
                    )
                    .child(when(
                        move || external_selected(&r_custom_check.get()),
                        move || {
                            let cr = c_reset_body.clone();
                            action_button("恢复默认", || false, move || {
                                let mannequin = cr.recipe.get().pose.mannequin;
                                cr.choose_builtin(mannequin);
                            })
                        },
                    )),
            )
            .child(
                view()
                    .flex_col()
                    .gap(px(4.0))
                    .pt(px(4.0))
                    .child(
                        view()
                            .flex_row()
                            .items_center()
                            .justify_between()
                            .child(subtle_label("本地快速切换 (local_mannequins/)"))
                            .child(action_button("刷新", || false, move || {
                                local_files.set(scan_local_mannequins());
                            })),
                    )
                    .child(dynamic(move || {
                        let paths = local_files.get();
                        if paths.is_empty() {
                            return view()
                                .child(
                                    text("将本地 UE 5.9 (Quinn/MetaHuman) 或 Blender 导出的 OBJ/GLB 放入 local_mannequins/（已 gitignore）即可一键切换。")
                                        .text_size(px(9.8))
                                        .text_color(text_muted()),
                                );
                        }
                        let mut grid = view().flex_row().flex_wrap().gap(px(5.0));
                        for p in paths {
                            let path_str = p.to_string_lossy().to_string();
                            let name = p
                                .file_name()
                                .and_then(|n| n.to_str())
                                .unwrap_or("body")
                                .to_string();
                            let p_match = path_str.clone();
                            let p_set = path_str.clone();
                            let name_status = name.clone();
                            let c_pick = c_local.clone();
                            grid = grid.child(action_button(
                                name,
                                move || c_local.recipe.get().body_mesh_path.as_deref() == Some(p_match.as_str()),
                                move || {
                                    let mut recipe = c_pick.recipe.get();
                                    set_external_path(&mut recipe, p_set.clone());
                                    c_pick.set_loaded_recipe(recipe);
                                    c_pick.export_status.set(format!("已切换本地人台：{name_status}"));
                                },
                            ));
                        }
                        grid
                    })),
            )
            .child(
                text(move || {
                    let rc = r_body_name.get();
                    if external_selected(&rc) && !has_external_path(&rc) {
                        return format!("请重新导入外部人台（配方：{}）", body_input_label(rc.body_input));
                    }
                    if body_mesh_pending.get() {
                        return "正在更新预览网格…".to_string();
                    }
                    if let Some(error) = body_mesh_error.get() {
                        return format!("人台未加载：{error}");
                    }
                    match rc.body_mesh_path.as_deref() {
                        Some(p) => {
                            let name = Path::new(p).file_name().and_then(|n| n.to_str()).unwrap_or(p);
                            format!("所选人台：{name}（{}）", body_input_label(rc.body_input))
                        }
                        None if rc.body_mesh_required || rc.body_input.is_some() => {
                            "请重新导入外部人台".to_string()
                        }
                        None => match rc.pose.mannequin {
                            BuiltinMannequin::Cc0FemaleStandard => {
                                "所选人台：MakeHuman CC0 标准女性下肢".to_string()
                            }
                            BuiltinMannequin::Cc0FemaleGeneric => {
                                "所选人台：MPFB2 CC0 精修关节女性下肢".to_string()
                            }
                            BuiltinMannequin::Cc0FemaleAthletic => {
                                "所选人台：MPFB2 CC0 运动体态女性下肢".to_string()
                            }
                        },
                    }
                })
                .text_size(px(10.0))
                .text_color(text_muted()),
            ),
    );

    panel = panel.child(when(
        move || has_external_path(&external_recipe.get()),
        move || build_external_body_controls(external_controls.clone()),
    ));

    // 2. Animation & Transition
    let c_w1 = ctx.clone();
    let c_w2 = ctx.clone();
    let c_tr = ctx.clone();
    let r_tr = ctx.recipe;
    panel = panel.child(
        card()
            .child(card_title("过渡与动画"))
            .child(switch_row(
                "行走循环动画",
                move || c_w1.recipe.get().pose.animate_walk,
                move || c_w2.mutate(|rc| rc.pose.animate_walk = !rc.pose.animate_walk),
            ))
            .child(studio_slider(
                "动作过渡时长",
                0.0,
                1.2,
                move || r_tr.get().pose.transition_duration,
                |v| format!("{v:.2}s"),
                move |v| c_tr.mutate(|rc| rc.pose.transition_duration = v),
            )),
    );

    // 3. Joint Fine-Tuning with one-click reset
    let r_nonzero = ctx.recipe;
    let c_zero = ctx.clone();
    let c_kb = ctx.clone();
    let r_kb = ctx.recipe;
    let c_hs = ctx.clone();
    let r_hs = ctx.recipe;
    let c_ha = ctx.clone();
    let r_ha = ctx.recipe;
    panel = panel.child(
        card()
            .child(
                view()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .child(card_title("关节微调"))
                    .child(when(
                        move || {
                            let p = r_nonzero.get().pose;
                            p.knee_bend.abs() > 0.005
                                || p.hip_shift.abs() > 0.005
                                || p.heel_arch.abs() > 0.005
                        },
                        move || {
                            let cz = c_zero.clone();
                            action_button("归零", || false, move || {
                                cz.mutate(|rc| {
                                    rc.pose.knee_bend = 0.0;
                                    rc.pose.hip_shift = 0.0;
                                    rc.pose.heel_arch = 0.0;
                                });
                            })
                        },
                    )),
            )
            .child(studio_slider(
                "屈膝幅度",
                0.0,
                1.0,
                move || r_kb.get().pose.knee_bend,
                |v| format!("{:.0}%", v * 100.0),
                move |v| c_kb.mutate(|rc| rc.pose.knee_bend = v),
            ))
            .child(studio_slider(
                "重心偏移",
                -1.0,
                1.0,
                move || r_hs.get().pose.hip_shift,
                |v| format!("{:+.0}%", v * 100.0),
                move |v| c_hs.mutate(|rc| rc.pose.hip_shift = v),
            ))
            .child(studio_slider(
                "高跟足弓",
                0.0,
                1.0,
                move || r_ha.get().pose.heel_arch,
                |v| format!("{:.0}%", v * 100.0),
                move |v| c_ha.mutate(|rc| rc.pose.heel_arch = v),
            )),
    );

    panel.child(ctx.wear.view())
}

fn optics_export_hint(profile: &ExportProfile) -> String {
    if validate_optics_v1_resolution(profile).is_err() {
        format!(
            "当前分辨率 {} 超出 Optics V1 的 256–1024 范围。请手动选择 256、512、1024 或关闭 Optics V1；设置不会自动修改。",
            profile.macro_resolution
        )
    } else if profile.optics_v1 {
        "Optics V1（256–1024）新增线性遮挡贴图；Blender 自动接入，UE 需手动接线。GLB 保留静态透明度。"
            .to_string()
    } else {
        "默认静态透明度。Optics V1 支持 256–1024，启用后可随视角变化遮挡。".to_string()
    }
}

fn build_render_budget_controls(ctx: StudioCtx) -> impl IntoElement {
    let recipe = ctx.recipe;
    let mut modes = segmented_well().w_full();
    for (name, request) in [
        ("关闭", None),
        ("原始", Some(RenderTriangleBudget::Original {})),
        ("4×", Some(RenderTriangleBudget::Fourfold {})),
        ("16×", Some(RenderTriangleBudget::Sixteenfold {})),
    ] {
        let select = ctx.clone();
        modes = modes.child(seg_item(
            name,
            move || recipe.get().export.render_triangle_budget == request,
            move || select.set_render_budget(request),
        ));
    }
    let target = ctx.render_budget_target;
    let error = ctx.render_budget_error;
    let submit = ctx.clone();
    let apply = ctx.clone();

    view()
        .flex_col()
        .gap(px(5.0))
        .child(subtle_label("静态 LOD0 面数预算"))
        .child(modes)
        .child(
            view()
                .flex_row()
                .items_center()
                .gap(px(5.0))
                .child(
                    view()
                        .flex_1()
                        .child(
                            input()
                                .w(px(118.0))
                                .h(px(26.0))
                                .px(px(5.0))
                                .rounded(px(5.0))
                                .bg(bg_well())
                                .border(px(1.0))
                                .border_color(border_subtle())
                                .text_size(px(11.0))
                                .text_color(text_primary())
                                .value(move || target.get())
                                .on_change(move |txt: &str| {
                                    target.set(txt.to_owned());
                                    error.set(None);
                                })
                                .on_submit(move |txt: &str| submit.apply_custom_render_budget(txt)),
                        ),
                )
                .child(action_button(
                    "应用自定义",
                    move || matches!(
                        recipe.get().export.render_triangle_budget,
                        Some(RenderTriangleBudget::Custom { .. })
                    ),
                    move || apply.apply_custom_render_budget(&target.get()),
                )),
        )
        .child(
            text(move || format!(
                "当前已应用：{}",
                export_budget::selection_label(recipe.get().export.render_triangle_budget)
            ))
            .text_size(px(10.5))
            .text_color(text_secondary()),
        )
        .child(when(
            move || error.get().is_some(),
            move || text(move || error.get().unwrap_or_default())
                .text_size(px(10.5))
                .text_color(rgb(0xe3b36f)),
        ))
        .child(
            text("仅导出整套袜体的 LOD0 三角面（不含人台与配饰）。自定义输入 1–131072；是否可达以实际导出网格及回执为准。")
                .text_size(px(10.5))
                .text_color(text_muted()),
        )
        .child(
            text("实时预览、原始拟合、贴图、低阶 LOD 与动态解算不变；线性细分不恢复曲率或保证拟真质量。")
                .text_size(px(10.5))
                .text_color(text_muted()),
        )
}

fn build_export_tab(ctx: StudioCtx) -> impl IntoElement {
    let mut panel = view().flex_col().gap(px(10.0));

    let c_n1 = ctx.clone();
    let c_n2 = ctx.clone();
    let c_n3 = ctx.clone();
    let c_n4 = ctx.clone();
    let c_fit_preview = ctx.clone();
    let c_fit_preview_change = ctx.clone();
    let c_fit_neutral = ctx.clone();
    let c_fit_neutral_change = ctx.clone();
    let mut res_seg = segmented_well().w_full();
    for res in EXPORT_RESOLUTIONS {
        let c1 = ctx.clone();
        let c2 = ctx.clone();
        res_seg = res_seg.child(seg_item(
            format!("{res}"),
            move || c1.recipe.get().export.macro_resolution == res,
            move || c2.mutate(|rc| rc.export.macro_resolution = res),
        ));
    }

    let c_optics_static_label = ctx.clone();
    let c_optics_static_change = ctx.clone();
    let c_optics_dynamic_label = ctx.clone();
    let c_optics_dynamic_change = ctx.clone();
    let optics_hint_recipe = ctx.recipe;
    let optics_hint_color = ctx.recipe;
    let c_sheen_label = ctx.clone();
    let c_sheen_toggle = ctx.clone();

    let c_topology_warn1 = ctx.clone();
    let c_topology_warn2 = ctx.clone();
    let c_topology_strict1 = ctx.clone();
    let c_topology_strict2 = ctx.clone();
    let c_display_label = ctx.clone();
    let c_display_toggle = ctx.clone();
    let c_exp = ctx.clone();
    let exporting = ctx.exporting;
    let status = ctx.export_status;

    panel = panel.child(
        card()
            .child(card_title("工程资产导出"))
            .child(
                text("包含蒙皮 GLB、SubD OBJ、OpenPBR 1.39 (.mtlx)、全套 PBR 贴图及 UE5 / Blender / Unity / Godot 模板。")
                    .text_size(px(10.5))
                    .text_color(text_muted()),
            )
            .child(subtle_label("法线规范"))
            .child(
                segmented_well()
                    .w_full()
                    .child(seg_item(
                        "DirectX (UE5)",
                        move || {
                            c_n1.recipe.get().export.normal_convention == NormalConvention::DirectX
                        },
                        move || {
                            c_n2.mutate(|rc| {
                                rc.export.normal_convention = NormalConvention::DirectX
                            })
                        },
                    ))
                    .child(seg_item(
                        "OpenGL (Blender)",
                        move || {
                            c_n3.recipe.get().export.normal_convention == NormalConvention::OpenGL
                        },
                        move || {
                            c_n4.mutate(|rc| {
                                rc.export.normal_convention = NormalConvention::OpenGL
                            })
                        },
                    )),
            )
            .child(subtle_label("导出贴合基准"))
            .child(
                segmented_well()
                    .w_full()
                    .child(seg_item(
                        "按预览形状",
                        move || {
                            c_fit_preview.recipe.get().export.fit_basis
                                == ExportFitBasis::PreviewShape
                        },
                        move || c_fit_preview_change.mutate(|rc| {
                            rc.export.fit_basis = ExportFitBasis::PreviewShape
                        }),
                    ))
                    .child(seg_item(
                        "匹配原人台",
                        move || {
                            c_fit_neutral.recipe.get().export.fit_basis
                                == ExportFitBasis::TargetNeutral
                        },
                        move || c_fit_neutral_change.mutate(|rc| {
                            rc.export.fit_basis = ExportFitBasis::TargetNeutral
                        }),
                    )),
            )
            .child(text("匹配原人台：导出时关闭解析压痕，预览和设计配方不变。仍需在目标体与姿态中检查穿插。").text_size(px(10.5)).text_color(text_muted()))
            .child(subtle_label("贴图分辨率"))
            .child(res_seg)
            .child(subtle_label("透明度方案"))
            .child(
                segmented_well()
                    .w_full()
                    .child(seg_item(
                        "静态（默认）",
                        move || !c_optics_static_label.recipe.get().export.optics_v1,
                        move || c_optics_static_change.mutate(|rc| rc.export.optics_v1 = false),
                    ))
                    .child(seg_item(
                        "Optics V1",
                        move || c_optics_dynamic_label.recipe.get().export.optics_v1,
                        move || c_optics_dynamic_change.mutate(|rc| rc.export.optics_v1 = true),
                    )),
            )
            .child(
                text(move || optics_export_hint(&optics_hint_recipe.get().export))
                    .text_size(px(10.5))
                    .text_color(move || {
                        if validate_optics_v1_resolution(&optics_hint_color.get().export).is_err() {
                            rgb(0xe3b36f)
                        } else {
                            text_muted()
                        }
                    }),
            )
            .child(switch_row(
                "GLB 绒光按权重",
                move || c_sheen_label.recipe.get().export.gltf_weighted_sheen,
                move || c_sheen_toggle.mutate(|rc| {
                    rc.export.gltf_weighted_sheen = !rc.export.gltf_weighted_sheen;
                }),
            ))
            .child(
                text("关闭沿用旧版 GLB；开启时将纱线丝光权重计入 glTF 绒光颜色。贴图、MaterialX 和 Blender 配套导入脚本不变。")
                    .text_size(px(10.5))
                    .text_color(text_muted()),
            )
            .child(build_render_budget_controls(ctx.clone()))
            .child(subtle_label("版型拓扑校验"))
            .child(
                segmented_well()
                    .w_full()
                    .child(seg_item(
                        "保留选定几何 / 提示",
                        move || !c_topology_warn1.recipe.get().export.require_style_topology,
                        move || c_topology_warn2.mutate(|rc| rc.export.require_style_topology = false),
                    ))
                    .child(seg_item(
                        "严格（不符拒绝）",
                        move || c_topology_strict1.recipe.get().export.require_style_topology,
                        move || c_topology_strict2.mutate(|rc| rc.export.require_style_topology = true),
                    )),
            )
            .child(switch_row(
                "附导出展示姿势与镜头",
                move || c_display_label.recipe.get().export.display_scene,
                move || c_display_toggle.mutate(|rc| {
                    rc.export.display_scene = !rc.export.display_scene;
                }),
            ))
            .child(text("另存静态姿势与当前镜头，不改变工程 GLB。人台不随包导出，布光仅作记录，不含动态解算。")
                .text_size(px(10.5))
                .text_color(text_muted()))
            .child(
                view()
                    .h(px(36.0))
                    .w_full()
                    .rounded(px(7.0))
                    .bg(move || {
                        if exporting.get() {
                            rgb(0x4d457c)
                        } else {
                            bg_accent()
                        }
                    })
                    .items_center()
                    .justify_center()
                    .cursor_pointer()
                    .on_press(move |_: &PressEvent| {
                        if c_exp.exporting.get() {
                            return;
                        }
                        let recipe = c_exp.recipe.get();
                        let requested_budget = recipe.export.render_triangle_budget;
                        let st = c_exp.export_status;
                        if validate_optics_v1_resolution(&recipe.export).is_err() {
                            st.set(format!("导出失败：{}", optics_export_hint(&recipe.export)));
                            return;
                        }
                        let camera = {
                            let guard = c_exp.shared.lock().unwrap_or_else(|e| e.into_inner());
                            DisplayCamera {
                                eye_m: guard.camera.eye_position().to_array(),
                                target_m: guard.camera.target.to_array(),
                            }
                        };
                        let flag = c_exp.exporting;
                        spawn(async move {
                            match file_dialog()
                                .title("选择导出文件夹")
                                .button_label("导出")
                                .open_folder()
                                .await
                            {
                                Ok(Some(folder)) => {
                                    flag.set(true);
                                    st.set("正在导出 GLB + PBR 资产包…".to_string());
                                    let res = blocking(move || {
                                        export_package_with_camera(&recipe, &folder, camera)
                                    }).await;
                                    flag.set(false);
                                    match res {
                                        Ok(Ok(report)) => {
                                            let mut message = format!(
                                                "导出成功：{} 个文件（LOD0 {} tris）",
                                                report.files.len(),
                                                report.lod0_tris
                                            );
                                            match export_budget::checked_receipt_summary(
                                                requested_budget,
                                                report.lod0_tris,
                                                report.render_triangle_budget,
                                            ) {
                                                Ok(Some(summary)) => {
                                                    message.push('\n');
                                                    message.push_str(&summary);
                                                }
                                                Ok(None) => {}
                                                Err(err) => {
                                                    st.set(format!(
                                                        "资产已写出，但面数预算回执校验失败：{err}；请勿将其视为预算验收。"
                                                    ));
                                                    return;
                                                }
                                            }
                                            if let Some(warning) = report.topology_warnings.first() {
                                                message.push_str(&format!(
                                                    "\n版型拓扑提示：{}（{} 项，完整记录见 manifest.json）",
                                                    warning,
                                                    report.topology_warnings.len()
                                                ));
                                            }
                                            if let Some(warning) = report.tangent_warnings.first() {
                                                message.push_str(&format!(
                                                    "\nGLB 切线提示：{}（{} 项，完整记录见 manifest.json）",
                                                    warning,
                                                    report.tangent_warnings.len()
                                                ));
                                            }
                                            st.set(message);
                                        }
                                        Ok(Err(err)) => st.set(format!("导出失败：{err}")),
                                        Err(err) => st.set(format!("任务失败：{err:?}")),
                                    }
                                }
                                Ok(None) => {}
                                Err(err) => st.set(format!("对话框错误：{err}")),
                            }
                        });
                    })
                    .child(
                        text(move || {
                            if exporting.get() {
                                "正在导出…"
                            } else {
                                "导出 GLB + PBR 资产包…"
                            }
                        })
                        .text_size(px(12.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(white()),
                    ),
            )
            .child(
                text(move || status.get())
                    .text_size(px(10.5))
                    .text_color(text_secondary()),
            ),
    );

    // 2. Recipe Load / Save
    let c_open = ctx.clone();
    let c_save = ctx.clone();
    panel = panel.child(
        card()
            .child(card_title("配方文件 (.rsk.json)"))
            .child(
                view()
                    .flex_row()
                    .gap(px(6.0))
                    .child(
                        view()
                            .flex_1()
                            .items_center()
                            .justify_center()
                            .py(px(6.0))
                            .rounded(px(6.0))
                            .bg(bg_hover())
                            .border(px(1.0))
                            .border_color(border_subtle())
                            .cursor_pointer()
                            .on_press(move |_: &PressEvent| c_open.open_recipe_dialog())
                            .child(
                                text("打开配方…")
                                    .text_size(px(11.0))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(text_primary()),
                            ),
                    )
                    .child(
                        view()
                            .flex_1()
                            .items_center()
                            .justify_center()
                            .py(px(6.0))
                            .rounded(px(6.0))
                            .bg(bg_hover())
                            .border(px(1.0))
                            .border_color(border_subtle())
                            .cursor_pointer()
                            .on_press(move |_: &PressEvent| c_save.save_recipe_dialog())
                            .child(
                                text("保存配方…")
                                    .text_size(px(11.0))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(text_primary()),
                            ),
                    ),
            ),
    );

    // 3. Mesh Budget Summary
    let detail = ctx.stats_detail;
    panel = panel.child(
        card()
            .child(
                view()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .child(card_title("模型面数预算"))
                    .child(
                        text("OpenPBR 1.39")
                            .text_size(px(10.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(bg_accent()),
                    ),
            )
            .child(
                text(move || detail.get())
                    .text_size(px(10.5))
                    .text_color(text_secondary()),
            ),
    );

    panel
}

// ── Root Studio Component ─────────────────────────────────────────────────────

#[component]
pub fn StudioApp() -> impl IntoElement {
    let mut initial = create_design(
        Some("sheer_20d_black"),
        PresetCutDefaults::BundledCc0,
    )
    .expect("built-in startup preset");
    initial.style.macro_dof = 0.35;
    initial.style.bloom_strength = 0.16;
    initial.style.flyaway_fuzz = 0.35;
    let ctx = StudioCtx::new(initial);
    let shared = ctx.shared.clone();
    let waker = ctx.waker.clone();

    let active_camera: Signal<Option<usize>> = signal(Some(1));
    let reinf_open = signal(false);
    let openpbr_open = signal(false);
    let mat_slot_hardware = signal(false);

    let dragging = signal(false);
    let last_pos = signal((0.0f32, 0.0f32));
    let turntable_on = signal(false);
    let turntable_gen = signal(0u64);

    // Refresh HUD stats once first frame draws.
    let ctx_stats_tick = ctx.clone();
    spawn(async move {
        timer(Duration::from_millis(250)).await;
        ctx_stats_tick.sync_stats();
    });

    // Build keyboard handler clones.
    let kb_ctx = ctx.clone();
    let kb_shared = shared.clone();
    let kb_waker = waker.clone();

    // Build header camera controls.
    let mut cam_seg = segmented_well();
    for (idx, vp) in CAMERA_VIEWPOINTS.iter().copied().enumerate() {
        let s = shared.clone();
        let w = waker.clone();
        cam_seg = cam_seg.child(compact_seg_item(
            vp.label,
            move || active_camera.get() == Some(idx),
            move || {
                active_camera.set(Some(idx));
                apply_viewpoint(&s, &w, vp);
            },
        ));
    }

    let detail_shared = shared.clone();
    let detail_waker = waker.clone();
    cam_seg = cam_seg.child(compact_seg_item(
        "纱线",
        move || active_camera.get() == Some(CAMERA_VIEWPOINTS.len()),
        move || {
            active_camera.set(Some(CAMERA_VIEWPOINTS.len()));
            let mut guard = detail_shared.lock().unwrap_or_else(|e| e.into_inner());
            let start = guard.recipe.silhouette.s_start;
            let end = guard.recipe.silhouette.s_end;
            guard.camera.set_yarn_closeup(start, end);
            guard.camera_revision = guard.camera_revision.wrapping_add(1);
            drop(guard);
            detail_waker.wake();
        },
    ));

    // Build bottom dock pose & lighting segmented bars.
    let mut pose_seg = segmented_well();
    for preset in PosePreset::ALL {
        let c1 = ctx.clone();
        let c2 = ctx.clone();
        pose_seg = pose_seg.child(compact_seg_item(
            pose_label(preset),
            move || !c1.recipe.get().pose.animate_walk && c1.recipe.get().pose.preset == preset,
            move || {
                c2.mutate(|r| {
                    r.pose.animate_walk = false;
                    r.pose.preset = preset;
                });
            },
        ));
    }
    let mut light_seg = segmented_well();
    for preset in LightingPreset::ALL {
        let c1 = ctx.clone();
        let c2 = ctx.clone();
        light_seg = light_seg.child(compact_seg_item(
            lighting_label(preset),
            move || c1.recipe.get().style.lighting == preset,
            move || c2.mutate(|rc| rc.style.lighting = preset),
        ));
    }

    // Build pinned right inspector tab bar.
    let mut tab_bar = segmented_well().w_full();
    for tab in InspectorTab::ALL {
        let tab_sig = ctx.active_tab;
        tab_bar = tab_bar.child(seg_item(
            tab.label(),
            move || tab_sig.get() == tab,
            move || tab_sig.set(tab),
        ));
    }

    // Viewport interaction clones.
    let vp_shared_move = shared.clone();
    let vp_shared_wheel = shared.clone();
    let vp_waker_move = waker.clone();
    let vp_waker_wheel = waker.clone();
    let gpu_shared = shared.clone();
    let gpu_waker = waker.clone();
    let gpu_bundle = ctx.bundle.clone();

    let ctx_hdr_import = ctx.clone();
    let r_hdr_body = ctx.recipe;
    let r_hdr_body_error = ctx.body_mesh_error;
    let r_hdr_body_pending = ctx.body_mesh_pending;
    let ctx_hdr_export = ctx.clone();
    let stats_hdr = ctx.stats_compact;

    let s_reset = shared.clone();
    let w_reset = waker.clone();
    let s_spin = shared.clone();
    let w_spin = waker.clone();

    let c_walk1 = ctx.clone();
    let c_walk2 = ctx.clone();

    let ctx_tab_style = ctx.clone();
    let ctx_tab_mat = ctx.clone();
    let ctx_tab_acc = ctx.clone();
    let ctx_tab_body = ctx.clone();
    let ctx_tab_exp = ctx.clone();
    let active_tab_sig = ctx.active_tab;

    view()
        .flex_1()
        .flex_row()
        .bg(bg_canvas())
        .on_key_down(move |e: &KeyEvent| {
            if e.repeat || e.modifiers.holds_shortcut() {
                return;
            }
            match e.key.as_ref() {
                "r" | "R" => {
                    kb_shared
                        .lock()
                        .unwrap_or_else(|err| err.into_inner())
                        .reset_camera();
                    active_camera.set(Some(1));
                    kb_waker.wake();
                }
                "1" => kb_ctx.mutate(|rc| rc.style.profile = StyleProfile::PhotorealPbr),
                "2" => kb_ctx.mutate(|rc| rc.style.profile = StyleProfile::StylizedPbr),
                "3" => kb_ctx.mutate(|rc| rc.style.profile = StyleProfile::AnimeNpr),
                "w" | "W" => kb_ctx.mutate(|rc| {
                    rc.style.debug_view = if rc.style.debug_view == DebugViewMode::QuadWireframe {
                        DebugViewMode::Shaded
                    } else {
                        DebugViewMode::QuadWireframe
                    };
                }),
                "p" | "P" => kb_ctx.mutate(|rc| {
                    let idx = PosePreset::ALL
                        .iter()
                        .position(|p| *p == rc.pose.preset)
                        .unwrap_or(0);
                    rc.pose.animate_walk = false;
                    rc.pose.preset = PosePreset::ALL[(idx + 1) % PosePreset::ALL.len()];
                }),
                " " => kb_ctx.mutate(|rc| {
                    rc.pose.animate_walk = !rc.pose.animate_walk;
                }),
                _ => {}
            }
        })
        // ── Left: Maximized 3D Stage ──────────────────────────────────────────
        .child(
            view()
                .flex_1()
                .flex_col()
                // Single Clean Top Header
                .child(
                    view()
                        .h(px(46.0))
                        .px(px(12.0))
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .gap(px(8.0))
                        .bg(bg_panel())
                        .border_b(px(1.0))
                        .border_color(border_subtle())
                        // Left: Brand & Active Body Badge
                        .child(
                            view()
                                .flex_row()
                                .items_center()
                                .gap(px(8.0))
                                .child(
                                    text("ReachinStockings")
                                        .text_size(px(13.5))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(text_primary()),
                                )
                                .child(
                                    view()
                                        .px(px(7.0))
                                        .py(px(2.5))
                                        .rounded(px(5.0))
                                        .bg(bg_well())
                                        .border(px(1.0))
                                        .border_color(border_subtle())
                                        .child(
                                            text(move || {
                                                let rc = r_hdr_body.get();
                                                if external_selected(&rc) && !has_external_path(&rc) {
                                                    return "人台未加载".to_string();
                                                }
                                                if r_hdr_body_pending.get() {
                                                    return "网格更新中…".to_string();
                                                }
                                                if r_hdr_body_error.get().is_some() {
                                                    return "人台未加载".to_string();
                                                }
                                                match rc.body_mesh_path.as_deref() {
                                                    Some(p) => Path::new(p)
                                                        .file_name()
                                                        .and_then(|n| n.to_str())
                                                        .unwrap_or("自定义人台")
                                                        .to_string(),
                                                    None => rc.pose.mannequin.short_label().to_string(),
                                                }
                                            })
                                            .text_size(px(10.5))
                                            .text_color(text_secondary()),
                                        ),
                                )
                                .child(action_button("导入人台…", || false, move || {
                                    ctx_hdr_import.open_body_import_dialog();
                                })),
                        )
                        // Center: Camera Viewpoints + Reset + Turntable
                        .child(
                            view()
                                .flex_row()
                                .items_center()
                                .gap(px(5.0))
                                .child(cam_seg)
                                .child(action_button("重置", || false, move || {
                                    s_reset
                                        .lock()
                                        .unwrap_or_else(|e| e.into_inner())
                                        .reset_camera();
                                    active_camera.set(Some(1));
                                    w_reset.wake();
                                }))
                                .child(action_button(
                                    "旋转",
                                    move || turntable_on.get(),
                                    move || {
                                        let next = !turntable_on.get();
                                        let next_gen = turntable_gen.get().wrapping_add(1);
                                        turntable_gen.set(next_gen);
                                        turntable_on.set(next);
                                        if next {
                                            let s = s_spin.clone();
                                            let w = w_spin.clone();
                                            spawn(async move {
                                                loop {
                                                    timer(Duration::from_millis(33)).await;
                                                    if !turntable_on.get()
                                                        || turntable_gen.get() != next_gen
                                                    {
                                                        break;
                                                    }
                                                    {
                                                        let mut guard = s
                                                            .lock()
                                                            .unwrap_or_else(|e| e.into_inner());
                                                        guard.camera.yaw += 0.014;
                                                        guard.camera_revision =
                                                            guard.camera_revision.wrapping_add(1);
                                                    }
                                                    w.wake();
                                                }
                                            });
                                        }
                                    },
                                )),
                        )
                        // Right: Compact Mesh Stats + Quick Export Jump
                        .child(
                            view()
                                .flex_row()
                                .items_center()
                                .gap(px(8.0))
                                .child(
                                    text(move || stats_hdr.get())
                                        .text_size(px(10.5))
                                        .text_color(text_muted()),
                                )
                                .child(
                                    view()
                                        .px(px(10.0))
                                        .py(px(4.5))
                                        .rounded(px(6.0))
                                        .bg(bg_accent())
                                        .cursor_pointer()
                                        .on_press(move |_: &PressEvent| {
                                            ctx_hdr_export.active_tab.set(InspectorTab::Export);
                                        })
                                        .child(
                                            text("导出…")
                                                .text_size(px(11.0))
                                                .font_weight(FontWeight::SEMIBOLD)
                                                .text_color(white()),
                                        ),
                                ),
                        ),
                )
                // Main Interactive GPU Viewport
                .child(
                    view()
                        .flex_1()
                        .flex_col()
                        .w_full()
                        .h_full()
                        .cursor_pointer()
                        .on_press_down(move |e: &PressEvent| {
                            dragging.set(true);
                            last_pos.set((e.position.x.0, e.position.y.0));
                        })
                        .on_mouse_move(move |e: &MouseEvent| {
                            if dragging.get() || e.pressed_button.is_some() {
                                let (lx, ly) = last_pos.get();
                                let nx = e.position.x.0;
                                let ny = e.position.y.0;
                                let dx = nx - lx;
                                let dy = ny - ly;
                                last_pos.set((nx, ny));
                                if dx.abs() < 120.0 && dy.abs() < 120.0 {
                                    let mut guard = vp_shared_move
                                        .lock()
                                        .unwrap_or_else(|e| e.into_inner());
                                    if e.modifiers.shift {
                                        guard.camera.target.y =
                                            (guard.camera.target.y + dy * 0.0022).clamp(0.10, 0.95);
                                        guard.camera_revision =
                                            guard.camera_revision.wrapping_add(1);
                                    } else {
                                        guard.orbit(dx, dy);
                                    }
                                    drop(guard);
                                    active_camera.set(None);
                                    vp_waker_move.wake();
                                }
                            }
                        })
                        .on_mouse_up(move |_: &MouseEvent| dragging.set(false))
                        .on_mouse_leave(move |_: &MouseEvent| dragging.set(false))
                        .on_wheel(move |e: &WheelEvent| {
                            let dy = match e.delta {
                                WheelDelta::Points(p) => p.y.0,
                                WheelDelta::Lines(p) => p.y * 18.0,
                            };
                            vp_shared_wheel
                                .lock()
                                .unwrap_or_else(|e| e.into_inner())
                                .zoom(dy);
                            vp_waker_wheel.wake();
                        })
                        .child({
                            let stats_ctx = ctx.clone();
                            gpu_view()
                                .flex_1()
                                .w_full()
                                .h_full()
                                .on_native_event(move |ev: &NativeEvent| {
                                    if ev.name.as_ref() == "stats" {
                                        // The event may precede a newer body selection.
                                        // Read the current guarded state, not its stale payload.
                                        stats_ctx.sync_stats();
                                    }
                                })
                                .renderer(move || {
                                    NshStockingAdapter::new(gpu_shared.clone(), gpu_waker.clone(), gpu_bundle.clone())
                                })
                        }),
                )
                // Bottom Stage Dock: Pose & Lighting right under the 3D viewport
                .child(
                    view()
                        .h(px(44.0))
                        .px(px(12.0))
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .gap(px(10.0))
                        .bg(bg_panel())
                        .border_t(px(1.0))
                        .border_color(border_subtle())
                        .child(
                            view()
                                .flex_row()
                                .items_center()
                                .gap(px(6.0))
                                .child(subtle_label("姿势"))
                                .child(pose_seg)
                                .child(action_button(
                                    "行走",
                                    move || c_walk1.recipe.get().pose.animate_walk,
                                    move || {
                                        c_walk2.mutate(|rc| {
                                            rc.pose.animate_walk = !rc.pose.animate_walk
                                        })
                                    },
                                )),
                        )
                        .child(
                            view()
                                .flex_row()
                                .items_center()
                                .gap(px(6.0))
                                .child(subtle_label("灯光"))
                                .child(light_seg),
                        ),
                )
                // Minimal Shortcut Hint Footer
                .child(
                    view()
                        .h(px(22.0))
                        .px(px(12.0))
                        .flex_row()
                        .items_center()
                        .bg(bg_canvas())
                        .border_t(px(1.0))
                        .border_color(border_subtle())
                        .child(
                            text("拖动旋转 · Shift+拖动平移 · 滚轮缩放 · R 重置视角 · P 切换姿势 · Space 行走 · 1/2/3 风格 · W 线框")
                                .text_size(px(10.0))
                                .text_color(text_muted()),
                        ),
                ),
        )
        // ── Right: Pinned 5-Tab Inspector ─────────────────────────────────────
        .child(
            view()
                .w(px(404.0))
                .flex_col()
                .bg(bg_panel())
                .border_l(px(1.0))
                .border_color(border_subtle())
                // Pinned Tab Bar
                .child(
                    view()
                        .px(px(11.0))
                        .py(px(8.0))
                        .border_b(px(1.0))
                        .border_color(border_subtle())
                        .child(tab_bar),
                )
                // Active Tab Scroll Area
                .child(
                    scroll().flex_1().child(
                        view()
                            .flex_col()
                            .p(px(11.0))
                            .child(when(
                                move || active_tab_sig.get() == InspectorTab::Style,
                                move || build_style_tab(ctx_tab_style.clone(), reinf_open),
                            ))
                            .child(when(
                                move || active_tab_sig.get() == InspectorTab::Material,
                                move || build_material_tab(ctx_tab_mat.clone(), openpbr_open),
                            ))
                            .child(when(
                                move || active_tab_sig.get() == InspectorTab::Accessories,
                                move || build_accessories_tab(ctx_tab_acc.clone(), mat_slot_hardware),
                            ))
                            .child(when(
                                move || active_tab_sig.get() == InspectorTab::Body,
                                move || build_body_tab(ctx_tab_body.clone()),
                            ))
                            .child(when(
                                move || active_tab_sig.get() == InspectorTab::Export,
                                move || build_export_tab(ctx_tab_exp.clone()),
                            )),
                    ),
                ),
        )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn optics_export_hint_requires_explicit_resolution_choice() {
        let mut profile = ExportProfile::default();
        assert!(EXPORT_RESOLUTIONS.contains(&256));
        assert!(optics_export_hint(&profile).contains("默认静态透明度"));
        profile.macro_resolution = 4096;
        profile.optics_v1 = true;
        let unchanged = profile.clone();
        let hint = optics_export_hint(&profile);
        assert!(hint.contains("4096") && hint.contains("手动选择"));
        assert_eq!(profile, unchanged);
        profile.macro_resolution = 512;
        assert!(optics_export_hint(&profile).contains("Blender"));
        profile.macro_resolution = 2048;
        profile.optics_v1 = false;
        assert!(validate_optics_v1_resolution(&profile).is_ok());
    }

    #[test]
    fn editor_preserves_all_srgb_channel_values() {
        for byte in 0..=255u8 {
            assert_eq!(srgb_byte(linear_channel(byte as f32)), byte);
        }
    }
}
