//! Pure-Rust, zero-NSH Studio domain controller.
//!
//! Owns all viewport coordination, recipe/preset mutations, industrial draft state,
//! accessory editing, body/HDRI/export workflows, wear replay, and chart/KPI DTOs.
//! UI shells (legacy Rust NSH views and future TSX bridge) delegate all domain logic here.

pub mod accessories;
pub mod body_export;
pub mod charts;
pub mod industrial;
pub mod wear;

use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use reachin_core::{
    CutType, DebugViewMode, GarmentCutTemplate, LightingPreset, OpenPbrSurface, PRESETS,
    PosePreset, PresetCutDefaults, Recipe, StyleProfile, create_design, create_design_for_body,
    render_budget::RenderTriangleBudget,
};
use reachin_export::validate_optics_v1_resolution;
use reachin_gpu::renderer::BundleStatus;
use reachin_gpu::{SharedViewportState, ViewportState};
use serde::{Deserialize, Serialize};

use crate::body_input::BodyInputDraft;
use crate::export_budget;
use crate::industrial::Draft;

use self::accessories::AccessoryUiMeta;
use self::body_export::{BodyUiMeta, EXPORT_RESOLUTIONS, optics_export_hint};
use self::charts::{IndustrialUiMeta, MetricKpiSnapshot, OpenPbrSnapshot};
use self::wear::{WearController, WearSnapshot};

pub const DEFAULT_TOP_COLOR: [f32; 3] = [0.22, 0.055, 0.085];
pub const DEFAULT_PATTERN_COLOR: [f32; 3] = [0.12, 0.10, 0.11];
pub const DEFAULT_EXPORT_STATUS: &str = "就绪：选择文件夹后一键导出工程资产。";
pub const YARN_CLOSEUP_CAMERA_INDEX: usize = CAMERA_VIEWPOINTS.len();
const MESH_PENDING_COMPACT: &str = "网格更新中…";
const MESH_PENDING_DETAIL: &str = "等待当前网格生成";

type WakeCallback = Box<dyn Fn() + Send + Sync>;

/// UI-framework-agnostic viewport wake callback replacing NSH-specific `GpuWaker`.
#[derive(Clone, Default)]
pub struct ViewportWaker(Arc<Mutex<Option<WakeCallback>>>);

impl ViewportWaker {
    pub fn set(&self, wake: impl Fn() + Send + Sync + 'static) {
        *self.0.lock().unwrap_or_else(|e| e.into_inner()) = Some(Box::new(wake));
    }

    pub fn wake(&self) {
        if let Some(cb) = self.0.lock().unwrap_or_else(|e| e.into_inner()).as_ref() {
            cb();
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BundlePreview {
    pub enabled: bool,
    pub filter: bool,
    pub status: Option<BundleStatus>,
}

impl BundlePreview {
    pub fn from_env() -> Self {
        Self {
            enabled: std::env::var("REACHIN_BUNDLE_SCATTERING").as_deref() == Ok("1"),
            filter: std::env::var("REACHIN_BUNDLE_FILTER").as_deref() == Ok("1"),
            status: None,
        }
    }

    // A toggle may race a cold table build. Never publish stale settings,
    // and notify the UI even if a quick off/on ends at the previous mode.
    pub(crate) fn publish(&mut self, request: Self, status: BundleStatus) -> Option<bool> {
        if (self.enabled, self.filter) != (request.enabled, request.filter) {
            return None;
        }
        let changed = self.status != Some(status);
        self.status = Some(status);
        Some(changed)
    }

    pub fn label(self) -> &'static str {
        if !self.enabled {
            return "原有着色路径";
        }
        match self.status {
            None => "等待视口刷新",
            Some(BundleStatus::RequiresShadedPbr) => "需切换至写实 PBR 和正常着色",
            Some(BundleStatus::MissingChart) => "缺少有效织物参考域，已回退",
            Some(BundleStatus::UnsupportedYarn) => "无法构建包覆纱可见性表，已回退",
            Some(BundleStatus::Ready) => "纤维束表已加载",
            Some(BundleStatus::Filtered) => "纤维束表与方向过滤已加载",
            Some(BundleStatus::FilterUnavailable) => "纤维束表已加载，当前织法或方向分布不启用过滤",
            Some(BundleStatus::Off) => "原有着色路径",
        }
    }

    #[allow(dead_code)]
    pub fn snapshot(self) -> BundleUiSnapshot {
        BundleUiSnapshot {
            enabled: self.enabled,
            filter: self.filter,
            status: self.status.map(|s| format!("{s:?}")),
            label: self.label().to_owned(),
        }
    }
}

pub type SharedBundlePreview = Arc<Mutex<BundlePreview>>;

/// Make recipe changes and invalidation of the old material status atomic
/// with respect to render publication. Always lock viewport before preview.
pub fn edit_viewport_recipe(
    state: &SharedViewportState,
    preview: &SharedBundlePreview,
    edit: impl FnOnce(&mut ViewportState),
) -> Recipe {
    let mut state = state.lock().unwrap_or_else(|e| e.into_inner());
    let revision = state.recipe_revision;
    edit(&mut state);
    if state.recipe_revision != revision {
        preview.lock().unwrap_or_else(|e| e.into_inner()).status = None;
    }
    state.recipe.clone()
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct CameraViewpoint {
    pub label: &'static str,
    pub yaw: f32,
    pub pitch: f32,
    pub distance: f32,
    pub target: [f32; 3],
}

pub const CAMERA_VIEWPOINTS: [CameraViewpoint; 5] = [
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

/// The existing Body-tab posing controls, expressed as checked native values.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PoseAdjustmentField {
    KneeBend,
    HipShift,
    HeelArch,
    TransitionDuration,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReinforcedZone {
    Toe,
    Heel,
    Gusset,
}

#[allow(dead_code)]
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct StyleUiMeta {
    pub has_legacy_decoration: bool,
    pub has_welt: bool,
    pub coverage_bounds: [f32; 2],
    pub coverage_start_edit_bounds: [f32; 2],
    pub coverage_end_edit_bounds: [f32; 2],
    pub coverage_start_fraction: f32,
    pub coverage_end_fraction: f32,
    pub presets: Vec<String>,
}

impl StyleUiMeta {
    pub fn from_recipe(recipe: &Recipe) -> Self {
        let sil = &recipe.silhouette;
        let coverage_bounds = sil.coverage_bounds();
        let coverage_start_edit_bounds = sil.coverage_start_edit_bounds();
        let coverage_end_edit_bounds = sil.coverage_end_edit_bounds();
        Self {
            has_legacy_decoration: recipe.has_legacy_decoration(),
            has_welt: sil.has_welt(),
            coverage_bounds,
            coverage_start_edit_bounds,
            coverage_end_edit_bounds,
            coverage_start_fraction: range_fraction(
                coverage_start_edit_bounds,
                coverage_bounds[0],
            ),
            coverage_end_fraction: range_fraction(coverage_end_edit_bounds, coverage_bounds[1]),
            presets: PRESETS.iter().map(|p| p.id.to_owned()).collect(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum OpenPbrOverrideField {
    CoatWeight,
    CoatRoughness,
    SpecularRoughness,
    SpecularWeight,
    Anisotropy,
    AxisRotation,
    MicroNormal,
    RoughnessVariation,
}

#[allow(dead_code)]
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct BundleUiSnapshot {
    pub enabled: bool,
    pub filter: bool,
    pub status: Option<String>,
    pub label: String,
}

#[allow(dead_code)]
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LocalMannequinEntry {
    pub name: String,
    pub path: String,
}

#[allow(dead_code)]
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExportUiMeta {
    pub frozen_recipe_copy: bool,
    pub render_budget_label: String,
    pub is_custom_render_budget: bool,
    pub resolutions: [u32; 5],
}

impl ExportUiMeta {
    pub fn from_controller(ctrl: &StudioController) -> Self {
        let budget = ctrl.recipe.export.render_triangle_budget;
        Self {
            frozen_recipe_copy: ctrl.frozen_recipe_copy,
            render_budget_label: export_budget::selection_label(budget),
            is_custom_render_budget: matches!(budget, Some(RenderTriangleBudget::Custom { .. })),
            resolutions: EXPORT_RESOLUTIONS,
        }
    }
}

/// A point-in-time read model, not a versioned change stream.
#[allow(dead_code)]
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct StudioSnapshot {
    pub recipe: Recipe,
    pub active_preset: Option<String>,
    pub active_camera: Option<usize>,
    pub keep_accessories_on_preset: bool,
    pub selected_accessory: Option<String>,
    pub denier_linked: bool,
    pub bundle: BundleUiSnapshot,
    pub stats_compact: String,
    pub stats_detail: String,
    pub body_mesh_pending: bool,
    pub body_mesh_error: Option<String>,
    pub hdri_name: Option<String>,
    pub body_input_draft: BodyInputDraft,
    pub body_input_can_apply: bool,
    pub body_input_dirty: bool,
    pub industrial_draft: Draft,
    pub industrial_ui: IndustrialUiMeta,
    pub export_status: String,
    pub exporting: bool,
    pub render_budget_target: String,
    pub render_budget_error: Option<String>,
    pub optics_export_hint: String,
    pub optics_resolution_valid: bool,
    pub kpi: MetricKpiSnapshot,
    pub openpbr: OpenPbrSnapshot,
    pub style_ui: StyleUiMeta,
    pub accessories_ui: Vec<AccessoryUiMeta>,
    pub body_ui: BodyUiMeta,
    pub export_ui: ExportUiMeta,
    pub local_mannequins: Vec<LocalMannequinEntry>,
    pub wear: WearSnapshot,
}

pub fn format_compact_tris(tris: usize) -> String {
    if tris >= 1000 {
        format!("{:.1}k", tris as f32 / 1000.0)
    } else {
        tris.to_string()
    }
}

pub fn range_value([min, max]: [f32; 2], fraction: f32) -> f32 {
    min + (max - min) * fraction.clamp(0.0, 1.0)
}

pub fn range_fraction([min, max]: [f32; 2], value: f32) -> f32 {
    if min == max {
        0.0
    } else {
        ((value - min) / (max - min)).clamp(0.0, 1.0)
    }
}

pub struct StudioController {
    pub shared: SharedViewportState,
    pub waker: ViewportWaker,
    pub bundle: SharedBundlePreview,
    pub bundle_ui: BundlePreview,
    pub wear: WearController,
    pub recipe: Recipe,
    pub active_preset: Option<String>,
    pub active_camera: Option<usize>,
    pub keep_accessories_on_preset: bool,
    pub selected_accessory: Option<String>,
    pub stats_compact: String,
    pub stats_detail: String,
    pub body_mesh_error: Option<String>,
    pub body_mesh_pending: bool,
    pub hdri_name: Option<String>,
    pub body_input_draft: BodyInputDraft,
    pub industrial_draft: Draft,
    pub denier_linked: bool,
    pub frozen_recipe_copy: bool,
    pub frozen_sources: Vec<body_export::FrozenSource>,
    pub export_status: String,
    pub exporting: bool,
    pub render_budget_target: String,
    pub render_budget_error: Option<String>,
    pub last_top_color: [f32; 3],
    pub last_pattern_color: [f32; 3],
    pub local_mannequins: Vec<PathBuf>,
}

impl StudioController {
    pub fn new(initial: Recipe) -> Self {
        let shared: SharedViewportState = Arc::new(Mutex::new(ViewportState::new(initial.clone())));
        let waker = ViewportWaker::default();
        let bundle = BundlePreview::from_env();
        let body_input_draft = BodyInputDraft::from_recipe(&initial);
        let industrial_draft = Draft::new(&initial.industrial);
        let render_budget_target =
            export_budget::custom_target_text(initial.export.render_triangle_budget);
        let last_top_color = initial.textile.top_color.unwrap_or(DEFAULT_TOP_COLOR);
        let last_pattern_color = initial
            .textile
            .pattern_color
            .unwrap_or(DEFAULT_PATTERN_COLOR);

        Self {
            shared,
            waker,
            bundle: Arc::new(Mutex::new(bundle)),
            bundle_ui: bundle,
            wear: WearController::new(),
            recipe: initial,
            active_preset: Some("sheer_20d_black".to_owned()),
            active_camera: Some(1),
            keep_accessories_on_preset: true,
            selected_accessory: None,
            stats_compact: MESH_PENDING_COMPACT.to_owned(),
            stats_detail: MESH_PENDING_DETAIL.to_owned(),
            body_mesh_error: None,
            body_mesh_pending: true,
            hdri_name: None,
            body_input_draft,
            industrial_draft,
            denier_linked: true,
            frozen_recipe_copy: false,
            frozen_sources: Vec::new(),
            export_status: DEFAULT_EXPORT_STATUS.to_owned(),
            exporting: false,
            render_budget_target,
            render_budget_error: None,
            last_top_color,
            last_pattern_color,
            local_mannequins: Vec::new(),
        }
    }

    /// Build the default Studio startup session (`sheer_20d_black` + cinematic post-fx defaults).
    pub fn new_default() -> Self {
        let mut initial = create_design(Some("sheer_20d_black"), PresetCutDefaults::BundledCc0)
            .expect("built-in startup preset");
        initial.style.macro_dof = 0.35;
        initial.style.bloom_strength = 0.16;
        initial.style.flyaway_fuzz = 0.35;
        Self::new(initial)
    }

    pub fn shared(&self) -> SharedViewportState {
        self.shared.clone()
    }

    pub fn waker(&self) -> ViewportWaker {
        self.waker.clone()
    }

    pub fn bundle(&self) -> SharedBundlePreview {
        self.bundle.clone()
    }

    #[allow(dead_code)]
    pub fn recipe(&self) -> &Recipe {
        &self.recipe
    }

    pub fn wear(&self) -> &WearController {
        &self.wear
    }

    pub fn wear_mut(&mut self) -> &mut WearController {
        &mut self.wear
    }

    #[allow(dead_code)]
    pub fn snapshot(&self) -> StudioSnapshot {
        let local_mannequins = self
            .local_mannequins
            .iter()
            .map(|p| LocalMannequinEntry {
                name: p
                    .file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or("body")
                    .to_owned(),
                path: p.to_string_lossy().to_string(),
            })
            .collect();
        StudioSnapshot {
            recipe: self.recipe.clone(),
            active_preset: self.active_preset.clone(),
            active_camera: self.active_camera,
            keep_accessories_on_preset: self.keep_accessories_on_preset,
            selected_accessory: self.selected_accessory.clone(),
            denier_linked: self.denier_linked,
            bundle: self.bundle_ui.snapshot(),
            stats_compact: self.stats_compact.clone(),
            stats_detail: self.stats_detail.clone(),
            body_mesh_pending: self.body_mesh_pending,
            body_mesh_error: self.body_mesh_error.clone(),
            hdri_name: self.hdri_name.clone(),
            body_input_draft: self.body_input_draft,
            body_input_can_apply: self.body_input_draft.can_apply(&self.recipe),
            body_input_dirty: self.body_input_draft != BodyInputDraft::from_recipe(&self.recipe),
            industrial_draft: self.industrial_draft.clone(),
            industrial_ui: IndustrialUiMeta::from_draft(&self.industrial_draft),
            export_status: self.export_status.clone(),
            exporting: self.exporting,
            render_budget_target: self.render_budget_target.clone(),
            render_budget_error: self.render_budget_error.clone(),
            optics_export_hint: optics_export_hint(&self.recipe.export),
            optics_resolution_valid: validate_optics_v1_resolution(&self.recipe.export).is_ok(),
            kpi: MetricKpiSnapshot::from_recipe(&self.recipe),
            openpbr: OpenPbrSnapshot::from_recipe(&self.recipe),
            style_ui: StyleUiMeta::from_recipe(&self.recipe),
            accessories_ui: AccessoryUiMeta::from_items(&self.recipe.accessories),
            body_ui: BodyUiMeta::from_controller(self),
            export_ui: ExportUiMeta::from_controller(self),
            local_mannequins,
            wear: self.wear.snapshot(),
        }
    }

    pub fn toggle_bundle(&mut self, filter: bool) {
        let mut next = self.bundle_ui;
        if filter {
            next.filter = !next.filter;
        } else {
            next.enabled = !next.enabled;
        }
        next.status = None;
        *self.bundle.lock().unwrap_or_else(|e| e.into_inner()) = next;
        self.bundle_ui = next;
        self.waker.wake();
    }

    /// Pull live guarded stats and bundle status (always locks viewport before bundle).
    /// Returns `true` when any UI-visible stat or bundle field changed.
    pub fn sync_stats(&mut self) -> bool {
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
        let (next_compact, next_detail) = if body_mesh_pending {
            (MESH_PENDING_COMPACT.to_owned(), MESH_PENDING_DETAIL.to_owned())
        } else if body_mesh_error.is_some() {
            (
                "人台未加载".to_owned(),
                "人台加载失败，请检查人台面板".to_owned(),
            )
        } else {
            let acc_suffix = if s.accessory_tris > 0 {
                format!(" + 配饰 {}", format_compact_tris(s.accessory_tris))
            } else {
                String::new()
            };
            (
                format!("LOD0 {}{}", format_compact_tris(s.lod0_tris), acc_suffix),
                format!(
                    "LOD0: {} tris ({} quads)  ·  配饰: {} tris  ·  LOD1: {}  ·  LOD2: {}",
                    s.lod0_tris, s.lod0_quads, s.accessory_tris, s.lod1_tris, s.lod2_tris
                ),
            )
        };

        let changed = self.bundle_ui != preview
            || self.body_mesh_pending != body_mesh_pending
            || self.body_mesh_error != body_mesh_error
            || self.stats_compact != next_compact
            || self.stats_detail != next_detail;

        self.bundle_ui = preview;
        self.body_mesh_pending = body_mesh_pending;
        self.body_mesh_error = body_mesh_error;
        self.stats_compact = next_compact;
        self.stats_detail = next_detail;
        changed
    }

    pub fn mutate(&mut self, f: impl FnMut(&mut Recipe)) -> &Recipe {
        let next =
            edit_viewport_recipe(&self.shared, &self.bundle, |state| state.update_recipe(f));
        self.recipe = next;
        self.sync_stats();
        self.active_preset = None;
        self.waker.wake();
        &self.recipe
    }

    pub fn set_loaded_recipe(&mut self, recipe: Recipe) -> &Recipe {
        let next =
            edit_viewport_recipe(&self.shared, &self.bundle, |state| state.set_recipe(recipe));
        self.recipe = next;
        self.sync_stats();
        self.active_preset = None;
        self.body_input_draft = BodyInputDraft::from_recipe(&self.recipe);
        self.industrial_draft = Draft::new(&self.recipe.industrial);
        self.render_budget_target =
            export_budget::custom_target_text(self.recipe.export.render_triangle_budget);
        self.render_budget_error = None;
        if let Some(c) = self.recipe.textile.top_color {
            self.last_top_color = c;
        }
        if let Some(c) = self.recipe.textile.pattern_color {
            self.last_pattern_color = c;
        }
        self.waker.wake();
        &self.recipe
    }

    pub fn apply_preset(&mut self, id: &str) -> bool {
        let current = self.recipe.clone();
        let Some(mut r) = create_design_for_body(id, &current) else {
            return false;
        };
        if self.keep_accessories_on_preset {
            r.accessories = current.accessories;
        } else {
            self.select_accessory(None);
        }
        self.denier_linked = true;
        self.set_loaded_recipe(r);
        self.active_preset = Some(id.to_owned());
        true
    }

    // ── Style & Material Helpers ──────────────────────────────────────────────

    pub fn set_cut_type(&mut self, cut: CutType) {
        self.mutate(|r| {
            r.silhouette.cut_type = cut;
            r.silhouette.s_end = r.default_s_end_for_cut(cut);
        });
    }

    /// Built-in studio lighting selects the native IBL cache key.
    pub fn set_lighting(&mut self, lighting: LightingPreset) {
        self.mutate(|r| r.style.lighting = lighting);
    }

    pub fn set_coverage_start_fraction(&mut self, fraction: f32) {
        self.mutate(|rc| {
            let sil = &mut rc.silhouette;
            sil.set_coverage_start(range_value(sil.coverage_start_edit_bounds(), fraction));
        });
    }

    pub fn set_coverage_end_fraction(&mut self, fraction: f32) {
        self.mutate(|rc| {
            let sil = &mut rc.silhouette;
            sil.set_coverage_end(range_value(sil.coverage_end_edit_bounds(), fraction));
        });
    }

    pub fn clear_legacy_decoration(&mut self) {
        self.mutate(Recipe::clear_legacy_decoration);
    }

    pub fn set_thigh_squish(&mut self, squish: f32) {
        self.mutate(|rc| rc.silhouette.thigh_squish = squish);
    }

    pub fn set_welt_height(&mut self, height: f32) {
        self.mutate(|rc| rc.silhouette.welt_height = height);
    }

    pub fn set_open_toe(&mut self, open_toe: bool) {
        self.mutate(|rc| rc.silhouette.open_toe = open_toe);
    }

    pub fn set_reinforced_zone(&mut self, zone: ReinforcedZone, enabled: bool) {
        self.mutate(|rc| match zone {
            ReinforcedZone::Toe => rc.textile.reinforced_toe = enabled,
            ReinforcedZone::Heel => rc.textile.reinforced_heel = enabled,
            ReinforcedZone::Gusset => rc.textile.reinforced_gusset = enabled,
        });
    }

    pub fn toggle_top_color(&mut self) {
        let saved = self.last_top_color;
        let mut next_saved = saved;
        self.mutate(|rc| {
            if let Some(color) = rc.textile.top_color {
                next_saved = color;
                rc.textile.top_color = None;
            } else {
                rc.textile.top_color = Some(saved);
            }
        });
        self.last_top_color = next_saved;
    }

    pub fn set_top_color(&mut self, color: [f32; 3]) {
        self.last_top_color = color;
        self.mutate(|rc| rc.textile.top_color = Some(color));
    }

    pub fn toggle_pattern_color(&mut self) {
        let saved = self.last_pattern_color;
        let mut next_saved = saved;
        self.mutate(|rc| {
            if let Some(color) = rc.textile.pattern_color {
                next_saved = color;
                rc.textile.pattern_color = None;
            } else {
                rc.textile.pattern_color = Some(saved);
            }
        });
        self.last_pattern_color = next_saved;
    }

    pub fn set_pattern_color(&mut self, color: [f32; 3]) {
        self.last_pattern_color = color;
        self.mutate(|rc| rc.textile.pattern_color = Some(color));
    }

    pub fn set_movie_post_fx(&mut self, enabled: bool) {
        self.mutate(|rc| {
            if enabled {
                rc.style.macro_dof = 0.40;
                rc.style.bloom_strength = 0.20;
                rc.style.flyaway_fuzz = 0.45;
            } else {
                rc.style.macro_dof = 0.0;
                rc.style.bloom_strength = 0.0;
                rc.style.flyaway_fuzz = 0.0;
            }
        });
    }

    pub fn toggle_openpbr_override(&mut self, field: OpenPbrOverrideField) {
        self.mutate(|rc| {
            let initial = match field {
                OpenPbrOverrideField::CoatWeight => OpenPbrSurface::from_recipe(rc).coat_weight,
                OpenPbrOverrideField::CoatRoughness => {
                    OpenPbrSurface::from_recipe(rc).coat_roughness
                }
                OpenPbrOverrideField::SpecularRoughness => {
                    OpenPbrSurface::from_recipe(rc).specular_roughness
                }
                OpenPbrOverrideField::SpecularWeight => {
                    OpenPbrSurface::from_recipe(rc).specular_weight
                }
                OpenPbrOverrideField::Anisotropy => {
                    OpenPbrSurface::from_recipe(rc).specular_roughness_anisotropy
                }
                OpenPbrOverrideField::AxisRotation => 0.0,
                OpenPbrOverrideField::MicroNormal => 1.0,
                OpenPbrOverrideField::RoughnessVariation => 1.0,
            };
            let slot = openpbr_override_slot(rc, field);
            *slot = slot.is_none().then_some(initial);
        });
    }

    /// Read the authored override without defaulting or mutating the recipe.
    pub fn openpbr_override_value(&self, field: OpenPbrOverrideField) -> Option<f32> {
        let tex = &self.recipe.textile;
        match field {
            OpenPbrOverrideField::CoatWeight => tex.coat_weight_override,
            OpenPbrOverrideField::CoatRoughness => tex.coat_roughness_override,
            OpenPbrOverrideField::SpecularRoughness => tex.specular_roughness_override,
            OpenPbrOverrideField::SpecularWeight => tex.specular_weight_override,
            OpenPbrOverrideField::Anisotropy => tex.anisotropy_override,
            OpenPbrOverrideField::AxisRotation => tex.axis_rotation_override,
            OpenPbrOverrideField::MicroNormal => tex.micro_normal_override,
            OpenPbrOverrideField::RoughnessVariation => tex.roughness_variation_override,
        }
    }

    pub fn set_openpbr_override(&mut self, field: OpenPbrOverrideField, value: f32) {
        self.mutate(|rc| {
            if let Some(slot) = openpbr_override_slot(rc, field) {
                *slot = value;
            }
        });
    }

    // ── Camera, Keyboard & VBD Dynamics ───────────────────────────────────────

    pub fn set_camera_viewpoint(&mut self, idx: usize) {
        if let Some(&vp) = CAMERA_VIEWPOINTS.get(idx) {
            {
                let mut guard = self.shared.lock().unwrap_or_else(|e| e.into_inner());
                guard.camera.yaw = vp.yaw;
                guard.camera.pitch = vp.pitch;
                guard.camera.distance = vp.distance;
                guard.camera.target.x = vp.target[0];
                guard.camera.target.y = vp.target[1];
                guard.camera.target.z = vp.target[2];
                guard.camera_revision = guard.camera_revision.wrapping_add(1);
            }
            self.active_camera = Some(idx);
            self.waker.wake();
        } else if idx == YARN_CLOSEUP_CAMERA_INDEX {
            {
                let mut guard = self.shared.lock().unwrap_or_else(|e| e.into_inner());
                let start = guard.recipe.silhouette.s_start;
                let end = guard.recipe.silhouette.s_end;
                guard.camera.set_yarn_closeup(start, end);
                guard.camera_revision = guard.camera_revision.wrapping_add(1);
            }
            self.active_camera = Some(YARN_CLOSEUP_CAMERA_INDEX);
            self.waker.wake();
        }
    }

    pub fn reset_camera(&mut self) {
        self.shared
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .reset_camera();
        self.active_camera = Some(1);
        self.waker.wake();
    }

    pub fn orbit(&mut self, dx: f32, dy: f32) -> bool {
        if dx.abs() >= 120.0 || dy.abs() >= 120.0 {
            return false;
        }
        {
            let mut guard = self.shared.lock().unwrap_or_else(|e| e.into_inner());
            guard.orbit(dx, dy);
        }
        self.active_camera = None;
        self.waker.wake();
        true
    }

    pub fn pan_vertical(&mut self, dx: f32, dy: f32) -> bool {
        if dx.abs() >= 120.0 || dy.abs() >= 120.0 {
            return false;
        }
        {
            let mut guard = self.shared.lock().unwrap_or_else(|e| e.into_inner());
            guard.camera.target.y = (guard.camera.target.y + dy * 0.0022).clamp(0.10, 0.95);
            guard.camera_revision = guard.camera_revision.wrapping_add(1);
        }
        self.active_camera = None;
        self.waker.wake();
        true
    }

    pub fn zoom(&mut self, dy: f32) {
        self.shared
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .zoom(dy);
        self.waker.wake();
    }

    pub fn step_turntable(&mut self, delta_yaw: f32) {
        {
            let mut guard = self.shared.lock().unwrap_or_else(|e| e.into_inner());
            guard.camera.yaw += delta_yaw;
            guard.camera_revision = guard.camera_revision.wrapping_add(1);
        }
        self.waker.wake();
    }

    pub fn set_style_profile(&mut self, profile: StyleProfile) {
        self.mutate(|rc| rc.style.profile = profile);
    }

    pub fn toggle_wireframe(&mut self) {
        self.mutate(|rc| {
            rc.style.debug_view = if rc.style.debug_view == DebugViewMode::QuadWireframe {
                DebugViewMode::Shaded
            } else {
                DebugViewMode::QuadWireframe
            };
        });
    }

    /// Static preset selection always exits walk mode; authored fine-tuning is retained.
    pub fn set_pose_preset(&mut self, preset: PosePreset) {
        self.mutate(|rc| {
            rc.pose.animate_walk = false;
            rc.pose.preset = preset;
        });
    }

    pub fn cycle_pose_preset(&mut self) {
        self.mutate(|rc| {
            let idx = PosePreset::ALL
                .iter()
                .position(|p| *p == rc.pose.preset)
                .unwrap_or(0);
            rc.pose.animate_walk = false;
            rc.pose.preset = PosePreset::ALL[(idx + 1) % PosePreset::ALL.len()];
        });
    }

    pub fn set_walk(&mut self, enabled: bool) {
        self.mutate(|rc| rc.pose.animate_walk = enabled);
    }

    /// Check the existing UI's bounds before mutating the native recipe.
    pub fn set_pose_adjustment(&mut self, field: PoseAdjustmentField, value: f64) -> Result<(), String> {
        let (min, max) = match field {
            PoseAdjustmentField::HipShift => (-1.0, 1.0),
            PoseAdjustmentField::TransitionDuration => (0.0, 1.2),
            _ => (0.0, 1.0),
        };
        if !value.is_finite() || !(min..=max).contains(&value) {
            return Err(format!("pose adjustment must be finite in [{min},{max}]"));
        }
        let value = value as f32;
        self.mutate(|rc| match field {
            PoseAdjustmentField::KneeBend => rc.pose.knee_bend = value,
            PoseAdjustmentField::HipShift => rc.pose.hip_shift = value,
            PoseAdjustmentField::HeelArch => rc.pose.heel_arch = value,
            PoseAdjustmentField::TransitionDuration => rc.pose.transition_duration = value,
        });
        Ok(())
    }

    pub fn toggle_walk(&mut self) {
        self.mutate(|rc| {
            rc.pose.animate_walk = !rc.pose.animate_walk;
        });
    }

    pub fn play_dynamic_sequence(&mut self) {
        self.shared
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .play_dynamic_sequence();
        self.waker.wake();
    }

    pub fn toggle_dynamic_pause(&mut self) {
        self.shared
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .toggle_dynamic_pause();
        self.waker.wake();
    }

    pub fn reset_dynamic_simulation(&mut self) {
        self.shared
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .reset_dynamic_simulation();
        self.waker.wake();
    }
}

fn openpbr_override_slot(rc: &mut Recipe, field: OpenPbrOverrideField) -> &mut Option<f32> {
    match field {
        OpenPbrOverrideField::CoatWeight => &mut rc.textile.coat_weight_override,
        OpenPbrOverrideField::CoatRoughness => &mut rc.textile.coat_roughness_override,
        OpenPbrOverrideField::SpecularRoughness => &mut rc.textile.specular_roughness_override,
        OpenPbrOverrideField::SpecularWeight => &mut rc.textile.specular_weight_override,
        OpenPbrOverrideField::Anisotropy => &mut rc.textile.anisotropy_override,
        OpenPbrOverrideField::AxisRotation => &mut rc.textile.axis_rotation_override,
        OpenPbrOverrideField::MicroNormal => &mut rc.textile.micro_normal_override,
        OpenPbrOverrideField::RoughnessVariation => &mut rc.textile.roughness_variation_override,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    #[test]
    fn default_controller_initializes_expected_startup_state_and_serializable_snapshot() {
        let ctrl = StudioController::new_default();
        assert_eq!(ctrl.active_preset.as_deref(), Some("sheer_20d_black"));
        assert_eq!(ctrl.active_camera, Some(1));
        assert!(ctrl.keep_accessories_on_preset);
        assert!(ctrl.denier_linked);
        assert!((ctrl.recipe().style.macro_dof - 0.35).abs() < 1e-6);
        assert!((ctrl.recipe.style.bloom_strength - 0.16).abs() < 1e-6);
        assert!((ctrl.recipe.style.flyaway_fuzz - 0.35).abs() < 1e-6);

        let snap = ctrl.snapshot();
        let json = serde_json::to_string(&snap).expect("serialize studio snapshot");
        assert!(json.contains("\"sheer_20d_black\""));
    }

    #[test]
    fn initial_pending_mesh_stats_match_first_sync() {
        let mut ctrl = StudioController::new_default();
        let initial = ctrl.snapshot();
        assert!(initial.body_mesh_pending);
        assert!(initial.body_mesh_error.is_none());
        assert_eq!(initial.stats_compact, "网格更新中…");
        assert_eq!(initial.stats_detail, "等待当前网格生成");

        // No viewport publication occurred. A first sync cannot change labels
        // simply because a mount fallback or event ran after initial snapshot.
        assert!(!ctrl.sync_stats());
        let synced = ctrl.snapshot();
        assert!(synced.body_mesh_pending);
        assert_eq!(synced.stats_compact, initial.stats_compact);
        assert_eq!(synced.stats_detail, initial.stats_detail);
    }

    #[test]
    fn viewport_waker_camera_and_shortcuts_update_guarded_state() {
        let mut ctrl = StudioController::new_default();
        let wakes = Arc::new(AtomicUsize::new(0));
        {
            let wakes = wakes.clone();
            ctrl.waker().set(move || {
                wakes.fetch_add(1, Ordering::Relaxed);
            });
        }

        ctrl.set_camera_viewpoint(0);
        assert_eq!(ctrl.active_camera, Some(0));
        assert_eq!(ctrl.shared.lock().unwrap().camera.yaw, 0.0);

        ctrl.set_camera_viewpoint(YARN_CLOSEUP_CAMERA_INDEX);
        assert_eq!(ctrl.active_camera, Some(YARN_CLOSEUP_CAMERA_INDEX));

        assert!(!ctrl.orbit(150.0, 0.0));
        assert!(ctrl.orbit(10.0, -5.0));
        assert_eq!(ctrl.active_camera, None);

        assert!(ctrl.pan_vertical(0.0, 20.0));
        ctrl.zoom(12.0);
        ctrl.step_turntable(0.014);

        ctrl.reset_camera();
        assert_eq!(ctrl.active_camera, Some(1));

        ctrl.toggle_wireframe();
        assert_eq!(ctrl.recipe.style.debug_view, DebugViewMode::QuadWireframe);
        ctrl.toggle_wireframe();
        assert_eq!(ctrl.recipe.style.debug_view, DebugViewMode::Shaded);

        ctrl.toggle_walk();
        assert!(ctrl.recipe.pose.animate_walk);
        ctrl.cycle_pose_preset();
        assert!(!ctrl.recipe.pose.animate_walk);
        assert!(wakes.load(Ordering::Relaxed) >= 8);
    }

    #[test]
    fn optional_colors_remember_last_color_across_toggles() {
        let mut ctrl = StudioController::new_default();
        assert!(ctrl.recipe.textile.top_color.is_none());
        ctrl.toggle_top_color();
        assert_eq!(ctrl.recipe.textile.top_color, Some(DEFAULT_TOP_COLOR));
        ctrl.set_top_color([0.4, 0.2, 0.1]);
        ctrl.toggle_top_color();
        assert!(ctrl.recipe.textile.top_color.is_none());
        ctrl.toggle_top_color();
        assert_eq!(ctrl.recipe.textile.top_color, Some([0.4, 0.2, 0.1]));

        ctrl.toggle_pattern_color();
        assert_eq!(
            ctrl.recipe.textile.pattern_color,
            Some(DEFAULT_PATTERN_COLOR)
        );
        ctrl.set_pattern_color([0.1, 0.5, 0.7]);
        ctrl.toggle_pattern_color();
        assert!(ctrl.recipe.textile.pattern_color.is_none());
        ctrl.toggle_pattern_color();
        assert_eq!(ctrl.recipe.textile.pattern_color, Some([0.1, 0.5, 0.7]));
    }

    #[test]
    fn openpbr_overrides_seed_from_surface_and_clear_on_second_toggle() {
        let mut ctrl = StudioController::new_default();
        let expected_coat = OpenPbrSurface::from_recipe(&ctrl.recipe).coat_weight;
        ctrl.toggle_openpbr_override(OpenPbrOverrideField::CoatWeight);
        assert_eq!(ctrl.recipe.textile.coat_weight_override, Some(expected_coat));
        ctrl.set_openpbr_override(OpenPbrOverrideField::CoatWeight, 0.75);
        assert_eq!(ctrl.recipe.textile.coat_weight_override, Some(0.75));
        ctrl.toggle_openpbr_override(OpenPbrOverrideField::CoatWeight);
        assert!(ctrl.recipe.textile.coat_weight_override.is_none());

        ctrl.toggle_openpbr_override(OpenPbrOverrideField::AxisRotation);
        assert_eq!(ctrl.recipe.textile.axis_rotation_override, Some(0.0));
        ctrl.toggle_openpbr_override(OpenPbrOverrideField::MicroNormal);
        assert_eq!(ctrl.recipe.textile.micro_normal_override, Some(1.0));
        ctrl.toggle_openpbr_override(OpenPbrOverrideField::RoughnessVariation);
        assert_eq!(ctrl.recipe.textile.roughness_variation_override, Some(1.0));
    }
}
