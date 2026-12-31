//! Pure-Rust body mannequin, HDRI, recipe persistence, render budget, and export
//! controller methods on `StudioController` (zero NSH dependencies).

use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use reachin_core::{
    BodyInputOrientation, BodyInputUnits, BuiltinMannequin, ExportFitBasis, ExportProfile,
    ExternalBodyInput, MannequinFinish, NormalConvention, Recipe,
    product_library::{FROZEN_SNAPSHOT_LIMIT, FrozenRecipeSnapshot, snapshot_sha256},
    render_budget::RenderTriangleBudget,
};
use reachin_export::{
    DisplayCamera, ExportReport, export_package_with_camera, validate_optics_v1_resolution,
};
use serde::{Deserialize, Serialize};

use crate::body_input::{
    BodyInputDraft, external_selected, has_external_path, scan_local_mannequins, select_builtin,
    set_external_path,
};
use crate::export_budget;

use super::StudioController;

pub fn body_axes_label(orientation: BodyInputOrientation) -> &'static str {
    match orientation {
        BodyInputOrientation::YUpPositiveZ => "Y 上 / +Z 前",
        BodyInputOrientation::YUpNegativeZ => "Y 上 / −Z 前",
        BodyInputOrientation::ZUpPositiveY => "Z 上 / +Y 前",
        BodyInputOrientation::ZUpNegativeY => "Z 上 / −Y 前",
    }
}

pub fn body_unit_label(units: BodyInputUnits) -> &'static str {
    match units {
        BodyInputUnits::M => "m",
        BodyInputUnits::Dm => "dm",
        BodyInputUnits::Cm => "cm",
        BodyInputUnits::Mm => "mm",
    }
}

pub fn body_input_label(input: Option<ExternalBodyInput>) -> String {
    match input {
        Some(input) => format!(
            "{} · {}",
            body_axes_label(input.orientation),
            body_unit_label(input.units)
        ),
        None => "自动推断".to_string(),
    }
}

#[allow(dead_code)]
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct BodyUiMeta {
    pub external_selected: bool,
    pub has_external_path: bool,
    pub body_input_label: String,
    pub mannequin_status_label: String,
    pub has_nonzero_joints: bool,
}

impl BodyUiMeta {
    pub fn from_controller(ctrl: &StudioController) -> Self {
        let rc = &ctrl.recipe;
        let ext_selected = external_selected(rc);
        let ext_path = has_external_path(rc);
        let input_label = body_input_label(rc.body_input);
        let mannequin_status_label = if ext_selected && !ext_path {
            format!("请重新导入外部人台（配方：{input_label}）")
        } else if ctrl.body_mesh_pending {
            "正在更新预览网格…".to_string()
        } else if let Some(ref error) = ctrl.body_mesh_error {
            format!("人台未加载：{error}")
        } else {
            match rc.body_mesh_path.as_deref() {
                Some(p) => {
                    let name = Path::new(p).file_name().and_then(|n| n.to_str()).unwrap_or(p);
                    format!("所选人台：{name}（{input_label}）")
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
        };
        let p = &rc.pose;
        let has_nonzero_joints =
            p.knee_bend.abs() > 0.005 || p.hip_shift.abs() > 0.005 || p.heel_arch.abs() > 0.005;
        Self {
            external_selected: ext_selected,
            has_external_path: ext_path,
            body_input_label: input_label,
            mannequin_status_label,
            has_nonzero_joints,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FrozenSource {
    canonical_path: PathBuf,
    sha256: String,
    len: usize,
}

pub struct LoadedFrozenProduct {
    snapshot: FrozenRecipeSnapshot,
    source: FrozenSource,
}

/// Read only the bounded, exact local file selected by the operator.
pub fn read_frozen_product(path: &Path) -> Result<LoadedFrozenProduct, String> {
    if !std::fs::metadata(path).map_err(|e| e.to_string())?.is_file() {
        return Err("expected a regular snapshot file".into());
    }
    let file = std::fs::File::open(path).map_err(|e| e.to_string())?;
    if !file.metadata().map_err(|e| e.to_string())?.is_file() {
        return Err("expected a regular snapshot file".into());
    }
    let mut text = String::new();
    file.take((FROZEN_SNAPSHOT_LIMIT + 1) as u64)
        .read_to_string(&mut text)
        .map_err(|e| e.to_string())?;
    let snapshot = FrozenRecipeSnapshot::checked(&text)?;
    let source = FrozenSource {
        canonical_path: std::fs::canonicalize(path).map_err(|e| e.to_string())?,
        sha256: snapshot.snapshot_sha256.clone(),
        len: text.len(),
    };
    Ok(LoadedFrozenProduct { snapshot, source })
}

/// Save a legacy design as before, but a frozen-source editing session may
/// create only a new file (including when the selected path is a source alias).
pub fn write_recipe_file(
    path: &Path,
    recipe: &Recipe,
    fresh_only: bool,
    protected: &[FrozenSource],
) -> Result<(), String> {
    let json = recipe.to_json_pretty().map_err(|e| e.to_string())?;
    if fresh_only {
        let mut file = std::fs::File::create_new(path)
            .map_err(|e| format!("冻结产品的编辑副本必须保存到新文件：{e}"))?;
        file.write_all(json.as_bytes()).map_err(|e| e.to_string())
    } else {
        // Even after a normal Recipe is reopened, never knowingly overwrite a
        // previously imported snapshot (including an unchanged hard-link alias).
        if !protected.is_empty() {
            match std::fs::metadata(path) {
                Ok(meta) => {
                    let canonical = std::fs::canonicalize(path).map_err(|e| e.to_string())?;
                    let protected_path = protected.iter().any(|s| s.canonical_path == canonical);
                    let mut protected_bytes = false;
                    if meta.is_file() && protected.iter().any(|s| s.len as u64 == meta.len()) {
                        let mut bytes = Vec::new();
                        std::fs::File::open(path)
                            .map_err(|e| e.to_string())?
                            .take((FROZEN_SNAPSHOT_LIMIT + 1) as u64)
                            .read_to_end(&mut bytes)
                            .map_err(|e| e.to_string())?;
                        let digest = snapshot_sha256(&bytes);
                        protected_bytes = protected.iter().any(|s| s.sha256 == digest);
                    }
                    if protected_path || protected_bytes {
                        return Err("不能覆盖已导入的冻结产品；请选择新的配方文件。".into());
                    }
                }
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                Err(e) => return Err(e.to_string()),
            }
        }
        std::fs::write(path, json).map_err(|e| e.to_string())
    }
}

pub const EXPORT_RESOLUTIONS: [u32; 5] = [256, 512, 1024, 2048, 4096];

pub fn optics_export_hint(profile: &ExportProfile) -> String {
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

#[derive(Clone, Debug)]
pub struct ExportJobRequest {
    pub recipe: Recipe,
    pub requested_budget: Option<RenderTriangleBudget>,
    pub camera: DisplayCamera,
}

pub enum ExportFailure {
    Package(String),
    Task(String),
}

pub fn format_export_report(
    requested_budget: Option<RenderTriangleBudget>,
    report: &ExportReport,
) -> Result<String, String> {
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
            return Err(format!(
                "资产已写出，但面数预算回执校验失败：{err}；请勿将其视为预算验收。"
            ));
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
    Ok(message)
}

impl StudioController {
    // ── Body & Mannequin Selection ────────────────────────────────────────────

    pub fn choose_builtin(&mut self, mannequin: BuiltinMannequin) {
        let mut recipe = self.recipe.clone();
        select_builtin(&mut recipe, mannequin);
        self.set_loaded_recipe(recipe);
        self.export_status = format!("已选择 {} 内置人台", mannequin.short_label());
    }

    pub fn stage_body_orientation(&mut self, orientation: Option<BodyInputOrientation>) {
        if has_external_path(&self.recipe) {
            self.body_input_draft = self.body_input_draft.choose_orientation(orientation);
        }
    }

    pub fn stage_body_units(&mut self, units: BodyInputUnits) {
        if has_external_path(&self.recipe) {
            self.body_input_draft = self.body_input_draft.choose_units(units);
        }
    }

    pub fn apply_body_input(&mut self) -> Result<(), String> {
        let mut recipe = self.recipe.clone();
        match self.body_input_draft.apply(&mut recipe) {
            Ok(()) => {
                self.set_loaded_recipe(recipe);
                self.export_status = "坐标与单位已写入配方，载入结果见人台面板".to_owned();
                Ok(())
            }
            Err(error) => {
                self.export_status = error.to_owned();
                Err(error.to_owned())
            }
        }
    }

    pub fn cancel_body_input_draft(&mut self) {
        self.body_input_draft = BodyInputDraft::from_recipe(&self.recipe);
    }

    pub fn import_external_body(&mut self, path: &Path) {
        let path_str = path.to_string_lossy().to_string();
        let name = path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("body")
            .to_owned();
        let mut recipe = self.recipe.clone();
        let explicit = recipe.body_input.is_some();
        set_external_path(&mut recipe, path_str);
        self.set_loaded_recipe(recipe);
        let note = if explicit {
            "（保留配方指定的坐标与单位）"
        } else {
            ""
        };
        self.export_status = format!("已选外部人台：{name}{note}");
    }

    pub fn select_local_mannequin(&mut self, path: &Path) {
        let path_str = path.to_string_lossy().to_string();
        let name = path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("body")
            .to_owned();
        let mut recipe = self.recipe.clone();
        set_external_path(&mut recipe, path_str);
        self.set_loaded_recipe(recipe);
        self.export_status = format!("已切换本地人台：{name}");
    }

    pub fn refresh_local_mannequins(&mut self) -> &[PathBuf] {
        self.local_mannequins = scan_local_mannequins();
        &self.local_mannequins
    }

    pub fn zero_pose_joints(&mut self) {
        self.mutate(|rc| {
            rc.pose.knee_bend = 0.0;
            rc.pose.hip_shift = 0.0;
            rc.pose.heel_arch = 0.0;
        });
    }

    pub fn set_mannequin_finish(&mut self, finish: MannequinFinish) {
        self.mutate(move |rc| rc.pose.mannequin_finish = finish);
    }

    pub fn set_transition_duration(&mut self, seconds: f32) {
        self.mutate(move |rc| rc.pose.transition_duration = seconds);
    }

    pub fn set_knee_bend(&mut self, value: f32) {
        self.mutate(move |rc| rc.pose.knee_bend = value);
    }

    pub fn set_hip_shift(&mut self, value: f32) {
        self.mutate(move |rc| rc.pose.hip_shift = value);
    }

    pub fn set_heel_arch(&mut self, value: f32) {
        self.mutate(move |rc| rc.pose.heel_arch = value);
    }

    // ── Local HDRI Environment Selection (with Supersession Token) ────────────

    pub fn begin_hdri_load(&mut self) -> u64 {
        let selection = self
            .shared
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .begin_hdri_selection();
        self.hdri_name = None;
        self.export_status = "正在读取 HDRI（临时显示内置影棚）".to_owned();
        self.waker.wake();
        selection
    }

    pub fn finish_hdri_load(
        &mut self,
        selection: u64,
        display_name: &str,
        result: Result<reachin_gpu::ibl::ExternalHdri, String>,
    ) -> bool {
        let (image, error) = match result {
            Ok(image) => (Some(image), None),
            Err(err) => (None, Some(err)),
        };
        let accepted = self
            .shared
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .finish_hdri_selection(selection, image);
        if !accepted {
            return false; // Newer selection or clear superseded this read.
        }
        if let Some(err) = error {
            self.hdri_name = None;
            self.export_status = format!("HDRI 加载失败，已恢复内置影棚：{err}");
        } else {
            self.hdri_name = Some(display_name.to_owned());
            self.export_status = format!("已读取 HDRI，启用本地预览：{display_name}");
        }
        self.waker.wake();
        true
    }

    pub fn clear_local_hdri(&mut self) {
        self.shared
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clear_hdri_selection();
        self.hdri_name = None;
        self.export_status = "已恢复内置影棚 IBL".to_owned();
        self.waker.wake();
    }

    // ── Recipe JSON Load / Save ───────────────────────────────────────────────

    pub fn load_recipe_json(&mut self, display_name: &str, content: &str) -> Result<(), String> {
        match Recipe::from_json(content) {
            Ok(r) => {
                // Preserve a saved optical override independently of the previous design.
                self.denier_linked = r
                    .industrial
                    .estimated_denier()
                    .is_some_and(|d| (d - r.textile.denier).abs() < 1e-4);
                self.set_loaded_recipe(r);
                self.frozen_recipe_copy = false;
                self.export_status = format!("已加载配方：{display_name}");
                Ok(())
            }
            Err(err) => {
                let msg = format!("配方格式错误：{err}");
                self.export_status = msg.clone();
                Err(msg)
            }
        }
    }

    /// Commit only an already validated snapshot as the editable legacy recipe.
    /// No library mutation or continued reference to the original happens.
    pub fn load_frozen_product(&mut self, loaded: LoadedFrozenProduct) {
        let LoadedFrozenProduct { snapshot, source } = loaded;
        let r = snapshot.recipe;
        self.denier_linked = r
            .industrial
            .estimated_denier()
            .is_some_and(|d| (d - r.textile.denier).abs() < 1e-4);
        self.set_loaded_recipe(r);
        self.frozen_recipe_copy = true;
        if !self.frozen_sources.contains(&source) {
            self.frozen_sources.push(source);
        }
        self.export_status = format!(
            "冻结产品 {}@{} · 材料 {}@{}（SHA-256 {}）已载入为编辑副本；声明来源：{}；许可：{}；仅保存新配方文件。",
            snapshot.instance.id, snapshot.instance.revision,
            snapshot.material.id, snapshot.material.revision, snapshot.snapshot_sha256,
            snapshot.provenance.source.chars().take(80).collect::<String>(),
            snapshot.provenance.license.chars().take(80).collect::<String>(),
        );
    }

    #[allow(dead_code)]
    pub fn load_frozen_product_from_path(&mut self, path: &Path) -> Result<(), String> {
        match read_frozen_product(path) {
            Ok(snapshot) => {
                self.load_frozen_product(snapshot);
                Ok(())
            }
            Err(err) => {
                let msg = format!("冻结产品导入失败：{err}");
                self.export_status = msg.clone();
                Err(msg)
            }
        }
    }

    #[allow(dead_code)]
    pub fn load_recipe_from_path(&mut self, path: &Path) -> Result<(), String> {
        let name = path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("recipe")
            .to_owned();
        let content = std::fs::read_to_string(path).map_err(|err| {
            let msg = format!("读取失败：{err}");
            self.export_status = msg.clone();
            msg
        })?;
        self.load_recipe_json(&name, &content)
    }

    #[allow(dead_code)]
    pub fn save_recipe_to_path(&mut self, path: &Path) -> Result<(), String> {
        write_recipe_file(
            path,
            &self.recipe,
            self.frozen_recipe_copy,
            &self.frozen_sources,
        )
        .map_err(|e| {
            let msg = format!("保存失败：{e}");
            self.export_status = msg.clone();
            msg
        })?;
        let name = path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("recipe");
        self.export_status = format!("已保存配方：{name}");
        Ok(())
    }

    // ── Export Profile Settings & Export-Only Render Triangle Budget ──────────

    pub fn set_normal_convention(&mut self, convention: NormalConvention) {
        self.mutate(move |rc| rc.export.normal_convention = convention);
    }

    pub fn set_fit_basis(&mut self, basis: ExportFitBasis) {
        self.mutate(move |rc| rc.export.fit_basis = basis);
    }

    pub fn set_macro_resolution(&mut self, resolution: u32) {
        self.mutate(move |rc| rc.export.macro_resolution = resolution);
    }

    pub fn set_optics_v1(&mut self, enabled: bool) {
        self.mutate(move |rc| rc.export.optics_v1 = enabled);
    }

    pub fn set_gltf_weighted_sheen(&mut self, enabled: bool) {
        self.mutate(move |rc| rc.export.gltf_weighted_sheen = enabled);
    }

    pub fn set_require_style_topology(&mut self, strict: bool) {
        self.mutate(move |rc| rc.export.require_style_topology = strict);
    }

    pub fn set_display_scene(&mut self, enabled: bool) {
        self.mutate(move |rc| rc.export.display_scene = enabled);
    }

    pub fn set_render_budget_target(&mut self, target: String) {
        self.render_budget_target = target;
        self.render_budget_error = None;
    }

    pub fn set_render_budget(&mut self, budget: Option<RenderTriangleBudget>) -> bool {
        if self.exporting {
            self.render_budget_error =
                Some("正在导出；请在当前资产包完成后修改预算。".to_owned());
            return false;
        }
        let next = {
            let mut guard = self.shared.lock().unwrap_or_else(|e| e.into_inner());
            guard
                .set_export_render_triangle_budget(budget)
                .then(|| guard.recipe.clone())
        };
        if let Some(next) = next {
            self.recipe = next;
        }
        if matches!(budget, Some(RenderTriangleBudget::Custom { .. })) {
            self.render_budget_target = export_budget::custom_target_text(budget);
        }
        self.render_budget_error = None;
        true
    }

    pub fn apply_custom_render_budget(&mut self, target: &str) -> Result<(), String> {
        match export_budget::parse_custom_target(target) {
            Ok(budget) => {
                if self.set_render_budget(Some(budget)) {
                    Ok(())
                } else {
                    Err(self
                        .render_budget_error
                        .clone()
                        .unwrap_or_else(|| "无法修改面数预算".to_owned()))
                }
            }
            Err(err) => {
                self.render_budget_error = Some(err.clone());
                Err(err)
            }
        }
    }

    pub fn set_export_status(&mut self, status: String) {
        self.export_status = status;
    }

    pub fn prepare_export(&mut self) -> Result<ExportJobRequest, String> {
        if self.exporting {
            return Err("正在导出中".to_owned());
        }
        if validate_optics_v1_resolution(&self.recipe.export).is_err() {
            let msg = format!("导出失败：{}", optics_export_hint(&self.recipe.export));
            self.export_status = msg.clone();
            return Err(msg);
        }
        let camera = {
            let guard = self.shared.lock().unwrap_or_else(|e| e.into_inner());
            DisplayCamera {
                eye_m: guard.camera.eye_position().to_array(),
                target_m: guard.camera.target.to_array(),
            }
        };
        Ok(ExportJobRequest {
            recipe: self.recipe.clone(),
            requested_budget: self.recipe.export.render_triangle_budget,
            camera,
        })
    }

    pub fn begin_export(&mut self) {
        self.exporting = true;
        self.export_status = "正在导出 GLB + PBR 资产包…".to_owned();
    }

    /// Complete the export and return whether the package and budget receipt were accepted.
    pub fn finish_export(
        &mut self,
        requested_budget: Option<RenderTriangleBudget>,
        result: Result<ExportReport, ExportFailure>,
    ) -> bool {
        self.exporting = false;
        let outcome = match result {
            Ok(report) => format_export_report(requested_budget, &report),
            Err(ExportFailure::Package(err)) => Err(format!("导出失败：{err}")),
            Err(ExportFailure::Task(err)) => Err(format!("任务失败：{err}")),
        };
        let accepted = outcome.is_ok();
        self.export_status = match outcome {
            Ok(message) | Err(message) => message,
        };
        accepted
    }

    /// Spawn a framework-agnostic background thread to run an export package job.
    #[allow(dead_code)]
    pub fn start_export_in_thread(
        controller: Arc<Mutex<StudioController>>,
        folder: PathBuf,
        on_done: impl FnOnce() + Send + 'static,
    ) -> Result<(), String> {
        let req = {
            let mut guard = controller.lock().unwrap_or_else(|e| e.into_inner());
            let req = guard.prepare_export()?;
            guard.begin_export();
            req
        };
        std::thread::spawn(move || {
            let res = export_package_with_camera(&req.recipe, &folder, req.camera)
                .map_err(|err| ExportFailure::Package(err.to_string()));
            {
                let mut guard = controller.lock().unwrap_or_else(|e| e.into_inner());
                guard.finish_export(req.requested_budget, res);
            }
            on_done();
        });
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use reachin_core::ExternalBodyInput;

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
    fn export_task_and_package_failures_keep_distinct_messages() {
        let mut ctrl = StudioController::new_default();
        ctrl.begin_export();
        assert!(!ctrl.finish_export(None, Err(ExportFailure::Task("cancelled".to_owned()))));
        assert!(!ctrl.exporting);
        assert_eq!(ctrl.export_status, "任务失败：cancelled");
        ctrl.begin_export();
        assert!(
            !ctrl.finish_export(None, Err(ExportFailure::Package("invalid mesh".to_owned())))
        );
        assert!(!ctrl.exporting);
        assert_eq!(ctrl.export_status, "导出失败：invalid mesh");
    }

    #[test]
    fn written_package_is_rejected_when_its_requested_budget_receipt_is_missing() {
        let mut ctrl = StudioController::new_default();
        let report = ExportReport {
            out_dir: PathBuf::from("fixture"),
            files: vec![PathBuf::from("fixture/stocking.glb")],
            lod0_tris: 100,
            lod0_quads: 0,
            lod1_tris: 50,
            lod2_tris: 25,
            accessory_lod0_tris: 0,
            render_triangle_budget: None,
            topology_warnings: Vec::new(),
            tangent_warnings: Vec::new(),
        };
        ctrl.begin_export();
        assert!(ctrl.finish_export(None, Ok(report.clone())));
        assert!(!ctrl.exporting);
        assert!(ctrl.export_status.starts_with("导出成功"));

        ctrl.begin_export();
        assert!(!ctrl.finish_export(Some(RenderTriangleBudget::Fourfold {}), Ok(report)));
        assert!(!ctrl.exporting);
        assert!(
            ctrl.export_status
                .starts_with("资产已写出，但面数预算回执校验失败")
        );
    }

    #[test]
    fn render_budget_does_not_bump_revision_and_blocks_during_export() {
        let mut ctrl = StudioController::new_default();
        let rev0 = ctrl.shared.lock().unwrap().recipe_revision;
        assert!(ctrl.set_render_budget(Some(RenderTriangleBudget::Fourfold {})));
        assert_eq!(ctrl.shared.lock().unwrap().recipe_revision, rev0);
        assert_eq!(
            ctrl.recipe.export.render_triangle_budget,
            Some(RenderTriangleBudget::Fourfold {})
        );

        assert!(ctrl.apply_custom_render_budget("30000").is_ok());
        assert_eq!(ctrl.render_budget_target, "30000");
        assert!(ctrl.apply_custom_render_budget("0").is_err());
        assert!(ctrl.render_budget_error.is_some());

        // Block budget edits while export is active
        ctrl.begin_export();
        assert!(!ctrl.set_render_budget(None));
        assert!(ctrl.render_budget_error.is_some());
        assert!(ctrl.prepare_export().is_err());
    }

    #[test]
    fn body_input_staging_apply_cancel_and_external_import_preserve_input() {
        let mut ctrl = StudioController::new_default();
        // Staging without external body is a no-op
        ctrl.stage_body_orientation(Some(BodyInputOrientation::ZUpPositiveY));
        assert_eq!(ctrl.body_input_draft, BodyInputDraft::default());

        // Import external body, then stage orientation & units without mutating live recipe
        ctrl.import_external_body(Path::new("quinn.glb"));
        assert_eq!(ctrl.recipe.body_mesh_path.as_deref(), Some("quinn.glb"));
        ctrl.stage_body_orientation(Some(BodyInputOrientation::ZUpPositiveY));
        ctrl.stage_body_units(BodyInputUnits::Mm);
        assert!(ctrl.recipe.body_input.is_none());
        ctrl.apply_body_input().unwrap();
        let expected = Some(ExternalBodyInput {
            orientation: BodyInputOrientation::ZUpPositiveY,
            units: BodyInputUnits::Mm,
        });
        assert_eq!(ctrl.recipe.body_input, expected);

        // Re-importing another external body preserves existing explicit body_input
        ctrl.import_external_body(Path::new("other.obj"));
        assert_eq!(ctrl.recipe.body_input, expected);
        assert!(ctrl.export_status.contains("保留配方指定的坐标与单位"));

        // Cancel restores draft to live recipe
        ctrl.stage_body_orientation(None);
        assert_eq!(ctrl.body_input_draft.orientation, None);
        ctrl.cancel_body_input_draft();
        assert_eq!(
            ctrl.body_input_draft.orientation,
            Some(BodyInputOrientation::ZUpPositiveY)
        );

        // Choosing builtin clears all external-body intent and staged input.
        ctrl.mutate(|r| r.body_mesh_required = true);
        assert!(ctrl.recipe.body_mesh_required);
        ctrl.choose_builtin(BuiltinMannequin::Cc0FemaleAthletic);
        assert!(ctrl.recipe.body_mesh_path.is_none());
        assert!(!ctrl.recipe.body_mesh_required);
        assert!(ctrl.recipe.body_input.is_none());
        assert_eq!(ctrl.recipe.pose.mannequin, BuiltinMannequin::Cc0FemaleAthletic);
        assert_eq!(ctrl.body_input_draft, BodyInputDraft::default());
        assert!(ctrl.snapshot().body_mesh_pending);
    }

    #[test]
    fn hdri_supersession_discards_stale_completion() {
        let mut ctrl = StudioController::new_default();
        let token1 = ctrl.begin_hdri_load();
        let token2 = ctrl.begin_hdri_load();
        assert_ne!(token1, token2);
        // Stale error for token1 must be ignored
        let accepted_stale = ctrl.finish_hdri_load(token1, "old.hdr", Err("stale".into()));
        assert!(!accepted_stale);
        // Clearing supersedes token2 as well
        ctrl.clear_local_hdri();
        let accepted_after_clear =
            ctrl.finish_hdri_load(token2, "new.hdr", Err("after clear".into()));
        assert!(!accepted_after_clear);
        assert_eq!(ctrl.export_status, "已恢复内置影棚 IBL");
    }

    #[test]
    fn recipe_json_load_restores_denier_linked_policy() {
        let mut ctrl = StudioController::new_default();
        let mut manual = ctrl.recipe.clone();
        manual.textile.denier = 99.0;
        let json = manual.to_json_pretty().unwrap();
        ctrl.load_recipe_json("manual.rsk.json", &json).unwrap();
        assert!(!ctrl.denier_linked);
        assert_eq!(ctrl.recipe.textile.denier, 99.0);

        let mut linked = ctrl.recipe.clone();
        linked.sync_denier_from_industrial();
        let json2 = linked.to_json_pretty().unwrap();
        ctrl.load_recipe_json("linked.rsk.json", &json2).unwrap();
        assert!(ctrl.denier_linked);

        // Save and reload via filesystem path
        let path = std::env::temp_dir().join(format!("reachin_recipe_{}.json", std::process::id()));
        ctrl.save_recipe_to_path(&path).unwrap();
        let saved = ctrl.recipe.clone();
        ctrl.set_manual_denier(120.0);
        assert!(!ctrl.denier_linked);
        ctrl.load_recipe_from_path(&path).unwrap();
        assert_eq!(ctrl.recipe, saved);
        assert!(ctrl.denier_linked);
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn frozen_product_import_roundtrip_and_fresh_copy_guard() {
        use reachin_core::{
            product::ProductDocument,
            product_library::{ProductLibrary, Provenance},
        };
        use serde_json::Value;
        use std::fs;
        let dir = std::env::temp_dir().join(format!("reachin_frozen_copy_{}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        let source = include_str!("../../../../validation/asset-v1/black.rsk.json");
        let mut recipe: Value = serde_json::from_str(source).unwrap();
        let first = ProductDocument::migrate_json("studio-frozen", source).unwrap();
        // A distinct material and product revision, from a legitimate legacy copy.
        recipe["industrial"]["components"][1]["linear_density"] = 16.0.into();
        recipe["textile"]["denier"] = 30.0.into();
        let second = ProductDocument::migrate_json("studio-frozen", &recipe.to_string()).unwrap();
        fn revision_two(v: &mut Value) {
            match v {
                Value::Object(map) => {
                    if map.contains_key("revision") {
                        map.insert("revision".into(), 2.into());
                    }
                    for item in map.values_mut() {
                        revision_two(item);
                    }
                }
                Value::Array(rows) => rows.iter_mut().for_each(revision_two),
                _ => {}
            }
        }
        let mut v = serde_json::to_value(second).unwrap();
        revision_two(&mut v);
        let second = ProductDocument::from_json(&v.to_string()).unwrap();
        let origin = Provenance { source: "test fixture".into(), license: "unknown".into() };
        let mut lib = ProductLibrary::default();
        lib.insert(first.clone(), origin.clone()).unwrap();
        lib.insert(second.clone(), origin.clone()).unwrap();
        let first_path = dir.join("rev1.json");
        let second_path = dir.join("rev2.json");
        let snapshot1 = lib.freeze(&first.instance.key).unwrap();
        let snapshot2 = lib.freeze(&second.instance.key).unwrap();
        fs::write(&first_path, &snapshot1).unwrap();
        fs::write(&second_path, &snapshot2).unwrap();
        let mut ctrl = StudioController::new_default();
        for (path, doc) in [(&first_path, &first), (&second_path, &second)] {
            let checked = read_frozen_product(path).unwrap().snapshot;
            let expected = doc.to_recipe_json().unwrap();
            assert_eq!(checked.receipt()["recipe_json"], expected);
            assert_eq!(checked.instance, doc.instance.key);
            assert_eq!(checked.material, doc.material.key);
            ctrl.load_frozen_product_from_path(path).unwrap();
            assert_eq!(ctrl.recipe, Recipe::from_json(&expected).unwrap());
            assert_eq!(ctrl.shared.lock().unwrap().recipe, ctrl.recipe);
            assert!(ctrl.frozen_recipe_copy);
        }
        let before = ctrl.recipe.clone();
        let revision = ctrl.shared.lock().unwrap().recipe_revision;
        let invalid = dir.join("invalid.json");
        for malformed in [format!("{snapshot2}\n"), lib.to_json().unwrap(), " ".repeat(FROZEN_SNAPSHOT_LIMIT+1)] {
            fs::write(&invalid, malformed).unwrap();
            assert!(ctrl.load_frozen_product_from_path(&invalid).is_err());
            assert_eq!(ctrl.recipe, before);
            assert_eq!(ctrl.shared.lock().unwrap().recipe_revision, revision);
            assert!(ctrl.frozen_recipe_copy);
        }
        let cotton = ProductDocument::from_json(include_str!(
            "../../../../validation/product-v1/plain-cotton.json"
        )).unwrap();
        let cot_key = cotton.instance.key.clone();
        lib.insert(cotton, origin).unwrap();
        fs::write(&invalid, lib.freeze(&cot_key).unwrap()).unwrap();
        assert!(ctrl.load_frozen_product_from_path(&invalid).is_err());
        assert_eq!(ctrl.recipe, before);
        assert_eq!(ctrl.shared.lock().unwrap().recipe_revision, revision);
        ctrl.set_manual_denier(42.0);
        let edited = ctrl.recipe.clone();
        assert!(ctrl.save_recipe_to_path(&first_path).is_err());
        assert!(ctrl.save_recipe_to_path(&second_path).is_err());
        let alias = dir.join("hardlink.json");
        fs::hard_link(&second_path,&alias).unwrap();
        assert!(ctrl.save_recipe_to_path(&alias).is_err());
        assert_eq!(fs::read_to_string(&first_path).unwrap(), snapshot1);
        assert_eq!(fs::read_to_string(&second_path).unwrap(), snapshot2);
        let copy = dir.join("editable.rsk.json");
        ctrl.save_recipe_to_path(&copy).unwrap();
        assert!(ctrl.save_recipe_to_path(&copy).is_err());
        assert_eq!(fs::read_to_string(&copy).unwrap(), edited.to_json_pretty().unwrap());
        ctrl.load_recipe_from_path(&copy).unwrap();
        assert_eq!(ctrl.recipe, edited);
        assert!(!ctrl.frozen_recipe_copy);
        ctrl.save_recipe_to_path(&copy).unwrap(); // unchanged legacy overwrite semantics
        assert!(ctrl.save_recipe_to_path(&first_path).is_err());
        assert!(ctrl.save_recipe_to_path(&second_path).is_err());
        assert!(ctrl.save_recipe_to_path(&alias).is_err());
        assert_eq!(fs::read_to_string(&second_path).unwrap(), snapshot2);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn prepare_export_rejects_invalid_optics_v1_resolution() {
        let mut ctrl = StudioController::new_default();
        ctrl.mutate(|rc| {
            rc.export.optics_v1 = true;
            rc.export.macro_resolution = 4096;
        });
        assert!(ctrl.prepare_export().is_err());
        assert!(ctrl.export_status.contains("导出失败"));
    }
}
