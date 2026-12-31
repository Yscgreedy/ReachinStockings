#[allow(unused_imports)]
use super::*;
#[allow(unused_imports)]
use super::{labels::*, widgets::*};

#[derive(Clone)]
pub(crate) struct StudioCtx {
    pub(crate) ctrl: Rc<RefCell<StudioController>>,
    pub(super) wear: wear::Panel,
    pub(crate) bundle_ui: Signal<BundlePreview>,
    pub(crate) shared: SharedViewportState,
    pub(crate) waker: ViewportWaker,
    pub(crate) recipe: Signal<Recipe>,
    pub(crate) active_preset: Signal<Option<String>>,
    pub(crate) active_tab: Signal<InspectorTab>,
    pub(crate) active_camera: Signal<Option<usize>>,
    pub(crate) keep_accessories_on_preset: Signal<bool>,
    pub(crate) selected_accessory: Signal<Option<String>>,
    pub(crate) stats_compact: Signal<String>,
    pub(crate) stats_detail: Signal<String>,
    pub(crate) body_mesh_error: Signal<Option<String>>,
    pub(crate) body_mesh_pending: Signal<bool>,
    pub(crate) hdri_name: Signal<Option<String>>,
    pub(crate) body_input_draft: Signal<BodyInputDraft>,
    pub(crate) industrial_draft: Signal<Draft>,
    pub(crate) denier_linked: Signal<bool>,
    pub(crate) export_status: Signal<String>,
    pub(crate) exporting: Signal<bool>,
    pub(crate) render_budget_target: Signal<String>,
    pub(crate) render_budget_error: Signal<Option<String>>,
    pub(crate) local_mannequins: Signal<Vec<PathBuf>>,
}

pub(crate) fn sync_sig<T: Clone + PartialEq + 'static>(sig: Signal<T>, next: &T) {
    if &sig.get() != next {
        sig.set(next.clone());
    }
}

impl StudioCtx {
    pub(crate) fn from_controller(controller: StudioController) -> Self {
        let shared = controller.shared();
        let waker = controller.waker();
        let bundle_ui = signal(controller.bundle_ui);
        let recipe = signal(controller.recipe.clone());
        let active_preset = signal(controller.active_preset.clone());
        let active_camera = signal(controller.active_camera);
        let keep_accessories_on_preset = signal(controller.keep_accessories_on_preset);
        let selected_accessory = signal(controller.selected_accessory.clone());
        let stats_compact = signal(controller.stats_compact.clone());
        let stats_detail = signal(controller.stats_detail.clone());
        let body_mesh_error = signal(controller.body_mesh_error.clone());
        let body_mesh_pending = signal(controller.body_mesh_pending);
        let hdri_name = signal(controller.hdri_name.clone());
        let body_input_draft = signal(controller.body_input_draft);
        let industrial_draft = signal(controller.industrial_draft.clone());
        let denier_linked = signal(controller.denier_linked);
        let export_status = signal(controller.export_status.clone());
        let exporting = signal(controller.exporting);
        let render_budget_target = signal(controller.render_budget_target.clone());
        let render_budget_error = signal(controller.render_budget_error.clone());
        let local_mannequins = signal(controller.local_mannequins.clone());

        let ctrl = Rc::new(RefCell::new(controller));
        let wear = wear::Panel::new(ctrl.clone());

        Self {
            ctrl,
            wear,
            bundle_ui,
            shared,
            waker,
            recipe,
            active_preset,
            active_tab: signal(InspectorTab::Style),
            active_camera,
            keep_accessories_on_preset,
            selected_accessory,
            stats_compact,
            stats_detail,
            body_mesh_error,
            body_mesh_pending,
            hdri_name,
            body_input_draft,
            industrial_draft,
            denier_linked,
            export_status,
            exporting,
            render_budget_target,
            render_budget_error,
            local_mannequins,
        }
    }

    #[cfg(test)]
    pub(crate) fn new(initial: Recipe) -> Self {
        Self::from_controller(StudioController::new(initial))
    }

    pub(crate) fn new_default() -> Self {
        Self::from_controller(StudioController::new_default())
    }

    pub(crate) fn sync_signals(&self) {
        let c = self.ctrl.borrow();
        sync_sig(self.bundle_ui, &c.bundle_ui);
        sync_sig(self.recipe, &c.recipe);
        sync_sig(self.active_preset, &c.active_preset);
        sync_sig(self.active_camera, &c.active_camera);
        sync_sig(self.keep_accessories_on_preset, &c.keep_accessories_on_preset);
        sync_sig(self.selected_accessory, &c.selected_accessory);
        sync_sig(self.stats_compact, &c.stats_compact);
        sync_sig(self.stats_detail, &c.stats_detail);
        sync_sig(self.body_mesh_error, &c.body_mesh_error);
        sync_sig(self.body_mesh_pending, &c.body_mesh_pending);
        sync_sig(self.hdri_name, &c.hdri_name);
        sync_sig(self.body_input_draft, &c.body_input_draft);
        sync_sig(self.industrial_draft, &c.industrial_draft);
        sync_sig(self.denier_linked, &c.denier_linked);
        sync_sig(self.export_status, &c.export_status);
        sync_sig(self.exporting, &c.exporting);
        sync_sig(self.render_budget_target, &c.render_budget_target);
        sync_sig(self.render_budget_error, &c.render_budget_error);
        sync_sig(self.local_mannequins, &c.local_mannequins);
    }

    pub(crate) fn exec<R>(&self, f: impl FnOnce(&mut StudioController) -> R) -> R {
        let rev_before = self
            .shared
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .recipe_revision;
        let out = {
            let mut guard = self.ctrl.borrow_mut();
            f(&mut guard)
        };
        self.sync_signals();
        let rev_after = self
            .shared
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .recipe_revision;
        if rev_after != rev_before {
            self.schedule_stats_refresh();
        }
        out
    }

    pub(crate) fn drag_camera(&self, dx: f32, dy: f32, pan: bool) {
        let active_camera = {
            let mut ctrl = self.ctrl.borrow_mut();
            if pan {
                ctrl.pan_vertical(dx, dy);
            } else {
                ctrl.orbit(dx, dy);
            }
            ctrl.active_camera
        };
        sync_sig(self.active_camera, &active_camera);
    }

    pub(crate) fn refresh_local_mannequins(&self) {
        let paths = self.ctrl.borrow_mut().refresh_local_mannequins().to_vec();
        self.local_mannequins.set(paths);
    }

    pub(crate) fn schedule_stats_refresh(&self) {
        let this = self.clone();
        spawn(async move {
            timer(Duration::from_millis(80)).await;
            this.sync_stats();
        });
    }

    pub(crate) fn toggle_bundle(&self, filter: bool) {
        self.exec(|c| c.toggle_bundle(filter));
    }

    pub(crate) fn sync_stats(&self) {
        self.exec(|c| {
            c.sync_stats();
        });
    }

    pub(crate) fn mutate(&self, f: impl FnMut(&mut Recipe)) {
        self.exec(|c| {
            c.mutate(f);
        });
    }

    pub(crate) fn set_render_budget(&self, budget: Option<RenderTriangleBudget>) {
        self.exec(|c| {
            c.set_render_budget(budget);
        });
    }

    pub(crate) fn set_render_budget_target(&self, target: String) {
        self.exec(|c| c.set_render_budget_target(target));
    }

    pub(crate) fn apply_custom_render_budget(&self, target: &str) {
        self.exec(|c| {
            let _ = c.apply_custom_render_budget(target);
        });
    }

    pub(crate) fn select_accessory(&self, id: Option<String>) {
        self.exec(|c| c.select_accessory(id));
    }

    pub(crate) fn set_keep_accessories_on_preset(&self, keep: bool) {
        self.exec(|c| c.set_keep_accessories_on_preset(keep));
    }

    pub(crate) fn apply_accessory_kit(&self, id: &str) {
        self.exec(|c| {
            c.apply_accessory_kit(id);
        });
    }

    pub(crate) fn clear_accessories(&self) {
        self.exec(|c| c.clear_accessories());
    }

    pub(crate) fn add_accessory(&self, kind: AccessoryKind, name: &str) {
        self.exec(|c| {
            c.add_accessory(kind, name);
        });
    }

    pub(crate) fn duplicate_accessory(&self, id: &str) {
        self.exec(|c| {
            c.duplicate_accessory(id);
        });
    }

    pub(crate) fn delete_accessory(&self, id: &str) {
        self.exec(|c| {
            c.delete_accessory(id);
        });
    }

    pub(crate) fn update_accessory(&self, id: &str, f: impl FnMut(&mut AccessoryItem)) {
        self.exec(|c| c.update_accessory(id, f));
    }

    pub(crate) fn stage_industrial_draft(&self, draft: Draft) {
        self.exec(|c| c.stage_industrial_draft(draft));
    }

    pub(crate) fn commit_industrial_draft(&self, draft: Draft) {
        self.exec(|c| {
            let _ = c.commit_industrial_draft(draft);
        });
    }

    pub(crate) fn commit_staged_industrial_draft(&self) {
        self.exec(|c| {
            let _ = c.commit_staged_industrial_draft();
        });
    }

    pub(crate) fn apply_industrial_sample(&self) {
        self.exec(|c| c.apply_industrial_sample());
    }

    pub(crate) fn reset_industrial_weave_default(&self) {
        self.exec(|c| c.reset_industrial_weave_default());
    }

    pub(crate) fn sync_wales_from_machine(&self) {
        self.exec(|c| {
            c.sync_wales_from_machine();
        });
    }

    pub(crate) fn toggle_static_contact(&self) {
        self.exec(|c| c.toggle_static_contact());
    }

    pub(crate) fn play_dynamic_sequence(&self) {
        self.exec(|c| c.play_dynamic_sequence());
    }

    pub(crate) fn toggle_dynamic_pause(&self) {
        self.exec(|c| c.toggle_dynamic_pause());
    }

    pub(crate) fn reset_dynamic_simulation(&self) {
        self.exec(|c| c.reset_dynamic_simulation());
    }

    pub(crate) fn apply_preset(&self, id: &str) {
        self.exec(|c| {
            c.apply_preset(id);
        });
    }

    pub(crate) fn open_accessory_kit_dialog(&self) {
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
                        Ok(Ok((path, content))) => {
                            let name = path
                                .file_name()
                                .and_then(|n| n.to_str())
                                .unwrap_or("kit")
                                .to_owned();
                            let _ = c.exec(|ctrl| ctrl.load_accessory_kit_json(&name, &content));
                        }
                        Ok(Err(err)) => c.exec(|ctrl| ctrl.set_export_status(format!("读取失败：{err}"))),
                        Err(err) => c.exec(|ctrl| ctrl.set_export_status(format!("任务失败：{err:?}"))),
                    }
                }
                Ok(None) => {}
                Err(err) => c.exec(|ctrl| ctrl.set_export_status(format!("打开对话框失败：{err}"))),
            }
        });
    }

    pub(crate) fn save_accessory_kit_dialog(&self) {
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
                            c.exec(|ctrl| ctrl.set_export_status(format!("已保存配饰方案：{name}")));
                        }
                        Ok(Err(err)) => c.exec(|ctrl| ctrl.set_export_status(format!("保存失败：{err}"))),
                        Err(err) => c.exec(|ctrl| ctrl.set_export_status(format!("任务失败：{err:?}"))),
                    }
                }
                Ok(None) => {}
                Err(err) => c.exec(|ctrl| ctrl.set_export_status(format!("保存对话框失败：{err}"))),
            }
        });
    }

    pub(crate) fn choose_builtin(&self, mannequin: BuiltinMannequin) {
        self.exec(|c| c.choose_builtin(mannequin));
    }

    pub(crate) fn stage_body_orientation(&self, orientation: Option<BodyInputOrientation>) {
        self.exec(|c| c.stage_body_orientation(orientation));
    }

    pub(crate) fn stage_body_units(&self, units: BodyInputUnits) {
        self.exec(|c| c.stage_body_units(units));
    }

    pub(crate) fn apply_body_input(&self) {
        self.exec(|c| {
            let _ = c.apply_body_input();
        });
    }

    pub(crate) fn cancel_body_input_draft(&self) {
        self.exec(|c| c.cancel_body_input_draft());
    }

    pub(crate) fn open_body_import_dialog(&self) {
        let c = self.clone();
        spawn(async move {
            match file_dialog()
                .title("导入外部人台模型")
                .button_label("导入")
                .filter(FileFilter::new("3D Mesh", ["obj", "glb"]))
                .open_file()
                .await
            {
                Ok(Some(path)) => c.exec(|ctrl| ctrl.import_external_body(&path)),
                Ok(None) => {}
                Err(err) => c.exec(|ctrl| ctrl.set_export_status(format!("选择文件失败：{err}"))),
            }
        });
    }

    pub(crate) fn open_hdri_dialog(&self) {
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
                    let selection = c.exec(|ctrl| ctrl.begin_hdri_load());
                    let decoded = blocking(move || reachin_gpu::ibl::ExternalHdri::load(&path)).await;
                    let result = match decoded {
                        Ok(res) => res,
                        Err(_) => Err("读取 HDRI 失败".to_owned()),
                    };
                    c.exec(|ctrl| {
                        ctrl.finish_hdri_load(selection, &name, result);
                    });
                }
                Ok(None) => {}
                Err(_) => c.exec(|ctrl| ctrl.set_export_status("选择 HDRI 失败".to_owned())),
            }
        });
    }

    pub(crate) fn clear_local_hdri(&self) {
        self.exec(|c| c.clear_local_hdri());
    }

    pub(crate) fn open_recipe_dialog(&self) {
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
                        Ok(Ok((path, content))) => {
                            let name = path
                                .file_name()
                                .and_then(|n| n.to_str())
                                .unwrap_or("recipe")
                                .to_owned();
                            let _ = c.exec(|ctrl| ctrl.load_recipe_json(&name, &content));
                        }
                        Ok(Err(err)) => c.exec(|ctrl| ctrl.set_export_status(format!("读取失败：{err}"))),
                        Err(err) => c.exec(|ctrl| ctrl.set_export_status(format!("任务失败：{err:?}"))),
                    }
                }
                Ok(None) => {}
                Err(err) => c.exec(|ctrl| ctrl.set_export_status(format!("打开对话框失败：{err}"))),
            }
        });
    }

    pub(crate) fn open_frozen_product_dialog(&self) {
        let c = self.clone();
        spawn(async move {
            match file_dialog()
                .title("导入冻结产品（创建配方编辑副本）")
                .button_label("导入")
                .filter(FileFilter::new("Frozen Product Library", ["json"]))
                .open_file()
                .await
            {
                Ok(Some(path)) => {
                    let read = blocking(move || crate::controller::body_export::read_frozen_product(&path)).await;
                    match read {
                        Ok(Ok(snapshot)) => c.exec(|ctrl| ctrl.load_frozen_product(snapshot)),
                        Ok(Err(err)) => c.exec(|ctrl| ctrl.set_export_status(format!("冻结产品导入失败：{err}"))),
                        Err(err) => c.exec(|ctrl| ctrl.set_export_status(format!("任务失败：{err:?}"))),
                    }
                }
                Ok(None) => {}
                Err(err) => c.exec(|ctrl| ctrl.set_export_status(format!("打开对话框失败：{err}"))),
            }
        });
    }

    pub(crate) fn save_recipe_dialog(&self) {
        let c = self.clone();
        let (recipe, source_frozen) = c.exec(|ctrl| (ctrl.recipe.clone(), ctrl.frozen_recipe_copy));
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
                    let (current_frozen, protected) = c.exec(|ctrl| (ctrl.frozen_recipe_copy, ctrl.frozen_sources.clone()));
                    let fresh_only = source_frozen || current_frozen;
                    let write_res = blocking(move || {
                        crate::controller::body_export::write_recipe_file(&path, &recipe, fresh_only, &protected)?;
                        Ok::<_, String>(path)
                    })
                    .await;
                    match write_res {
                        Ok(Ok(path)) => {
                            let name = path
                                .file_name()
                                .and_then(|n| n.to_str())
                                .unwrap_or("recipe");
                            c.exec(|ctrl| ctrl.set_export_status(format!("已保存配方：{name}")));
                        }
                        Ok(Err(err)) => c.exec(|ctrl| ctrl.set_export_status(format!("保存失败：{err}"))),
                        Err(err) => c.exec(|ctrl| ctrl.set_export_status(format!("任务失败：{err:?}"))),
                    }
                }
                Ok(None) => {}
                Err(err) => c.exec(|ctrl| ctrl.set_export_status(format!("保存对话框失败：{err}"))),
            }
        });
    }

    pub(crate) fn open_export_dialog(&self) {
        let Ok(req) = self.exec(|c| c.prepare_export()) else {
            return;
        };
        let c = self.clone();
        spawn(async move {
            match file_dialog()
                .title("选择导出文件夹")
                .button_label("导出")
                .open_folder()
                .await
            {
                Ok(Some(folder)) => {
                    c.exec(|ctrl| ctrl.begin_export());
                    let recipe = req.recipe;
                    let camera = req.camera;
                    let res = blocking(move || export_package_with_camera(&recipe, &folder, camera))
                        .await;
                    let formatted = match res {
                        Ok(Ok(report)) => Ok(report),
                        Ok(Err(err)) => Err(ExportFailure::Package(err.to_string())),
                        Err(err) => Err(ExportFailure::Task(format!("{err:?}"))),
                    };
                    c.exec(|ctrl| ctrl.finish_export(req.requested_budget, formatted));
                }
                Ok(None) => {}
                Err(err) => c.exec(|ctrl| ctrl.set_export_status(format!("对话框错误：{err}"))),
            }
        });
    }
}
