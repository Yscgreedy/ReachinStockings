//! Native OS file and folder dialogs bridged directly through `nsh_core::prelude::file_dialog`.
//!
//! All 8 Studio dialogs preserve the exact localized titles, button labels, filters,
//! HDRI supersession tokens, frozen-product read-only copy rules (#426), and
//! `ExportFailure::Package` vs `ExportFailure::Task` semantics established in `StudioController`.

use nsh_core::JsonValue;
use nsh_core::prelude::{FileFilter, blocking, file_dialog};
use reachin_core::AccessoryKit;
use reachin_export::export_package_with_camera;

use crate::controller::body_export::ExportFailure;

use super::session_store::SessionHandle;

fn snapshot_value(handle: &SessionHandle) -> Result<JsonValue, String> {
    let ctrl = handle.controller.lock().unwrap_or_else(|e| e.into_inner());
    serde_json::to_value(ctrl.snapshot()).map_err(|e| e.to_string())
}

pub(super) async fn open_body_import(handle: SessionHandle) -> Result<JsonValue, String> {
    match file_dialog()
        .title("导入外部人台模型")
        .button_label("导入")
        .filter(FileFilter::new("3D Mesh", ["obj", "glb"]))
        .open_file()
        .await
    {
        Ok(Some(path)) => {
            let path_str = path.to_string_lossy().to_string();
            {
                let mut ctrl = handle.controller.lock().unwrap_or_else(|e| e.into_inner());
                ctrl.import_external_body(&path);
            }
            Ok(serde_json::json!({
                "cancelled": false,
                "path": path_str,
                "snapshot": snapshot_value(&handle)?,
            }))
        }
        Ok(None) => Ok(serde_json::json!({
            "cancelled": true,
            "snapshot": snapshot_value(&handle)?,
        })),
        Err(err) => {
            {
                let mut ctrl = handle.controller.lock().unwrap_or_else(|e| e.into_inner());
                ctrl.set_export_status(format!("选择文件失败：{err}"));
            }
            Err(err)
        }
    }
}

pub(super) async fn open_hdri(handle: SessionHandle) -> Result<JsonValue, String> {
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
            let selection = {
                let mut ctrl = handle.controller.lock().unwrap_or_else(|e| e.into_inner());
                ctrl.begin_hdri_load()
            };
            let decoded = blocking(move || reachin_gpu::ibl::ExternalHdri::load(&path)).await;
            let result = match decoded {
                Ok(res) => res,
                Err(_) => Err("读取 HDRI 失败".to_owned()),
            };
            let accepted = {
                let mut ctrl = handle.controller.lock().unwrap_or_else(|e| e.into_inner());
                ctrl.finish_hdri_load(selection, &name, result)
            };
            Ok(serde_json::json!({
                "cancelled": false,
                "accepted": accepted,
                "snapshot": snapshot_value(&handle)?,
            }))
        }
        Ok(None) => Ok(serde_json::json!({
            "cancelled": true,
            "snapshot": snapshot_value(&handle)?,
        })),
        Err(err) => {
            {
                let mut ctrl = handle.controller.lock().unwrap_or_else(|e| e.into_inner());
                ctrl.set_export_status("选择 HDRI 失败".to_owned());
            }
            Err(err)
        }
    }
}

pub(super) async fn open_recipe(handle: SessionHandle) -> Result<JsonValue, String> {
    match file_dialog()
        .title("打开配方文件")
        .button_label("打开")
        .filter(FileFilter::new("Reachin Recipe", ["json"]))
        .open_file()
        .await
    {
        Ok(Some(path)) => {
            let read_res =
                blocking(move || std::fs::read_to_string(&path).map(|text| (path, text))).await;
            let outcome = match read_res {
                Ok(Ok((path, content))) => {
                    let name = path
                        .file_name()
                        .and_then(|n| n.to_str())
                        .unwrap_or("recipe")
                        .to_owned();
                    let mut ctrl = handle.controller.lock().unwrap_or_else(|e| e.into_inner());
                    ctrl.load_recipe_json(&name, &content)
                }
                Ok(Err(err)) => {
                    let msg = format!("读取失败：{err}");
                    let mut ctrl = handle.controller.lock().unwrap_or_else(|e| e.into_inner());
                    ctrl.set_export_status(msg.clone());
                    Err(msg)
                }
                Err(err) => {
                    let msg = format!("任务失败：{err:?}");
                    let mut ctrl = handle.controller.lock().unwrap_or_else(|e| e.into_inner());
                    ctrl.set_export_status(msg.clone());
                    Err(msg)
                }
            };
            Ok(serde_json::json!({
                "cancelled": false,
                "ok": outcome.is_ok(),
                "error": outcome.err(),
                "snapshot": snapshot_value(&handle)?,
            }))
        }
        Ok(None) => Ok(serde_json::json!({
            "cancelled": true,
            "snapshot": snapshot_value(&handle)?,
        })),
        Err(err) => {
            {
                let mut ctrl = handle.controller.lock().unwrap_or_else(|e| e.into_inner());
                ctrl.set_export_status(format!("打开对话框失败：{err}"));
            }
            Err(err)
        }
    }
}

pub(super) async fn open_frozen_product(handle: SessionHandle) -> Result<JsonValue, String> {
    match file_dialog()
        .title("导入冻结产品（创建配方编辑副本）")
        .button_label("导入")
        .filter(FileFilter::new("Frozen Product Library", ["json"]))
        .open_file()
        .await
    {
        Ok(Some(path)) => {
            let read_res =
                blocking(move || crate::controller::body_export::read_frozen_product(&path)).await;
            let outcome = match read_res {
                Ok(Ok(loaded)) => {
                    let mut ctrl = handle.controller.lock().unwrap_or_else(|e| e.into_inner());
                    ctrl.load_frozen_product(loaded);
                    Ok(())
                }
                Ok(Err(err)) => {
                    let msg = format!("冻结产品导入失败：{err}");
                    let mut ctrl = handle.controller.lock().unwrap_or_else(|e| e.into_inner());
                    ctrl.set_export_status(msg.clone());
                    Err(msg)
                }
                Err(err) => {
                    let msg = format!("任务失败：{err:?}");
                    let mut ctrl = handle.controller.lock().unwrap_or_else(|e| e.into_inner());
                    ctrl.set_export_status(msg.clone());
                    Err(msg)
                }
            };
            Ok(serde_json::json!({
                "cancelled": false,
                "ok": outcome.is_ok(),
                "error": outcome.err(),
                "snapshot": snapshot_value(&handle)?,
            }))
        }
        Ok(None) => Ok(serde_json::json!({
            "cancelled": true,
            "snapshot": snapshot_value(&handle)?,
        })),
        Err(err) => {
            {
                let mut ctrl = handle.controller.lock().unwrap_or_else(|e| e.into_inner());
                ctrl.set_export_status(format!("打开对话框失败：{err}"));
            }
            Err(err)
        }
    }
}

pub(super) async fn save_recipe(handle: SessionHandle) -> Result<JsonValue, String> {
    let (recipe, source_frozen) = {
        let ctrl = handle.controller.lock().unwrap_or_else(|e| e.into_inner());
        (ctrl.recipe().clone(), ctrl.frozen_recipe_copy)
    };
    match file_dialog()
        .title("保存配方文件")
        .button_label("保存")
        .file_name("design.rsk.json")
        .filter(FileFilter::new("Reachin Recipe", ["json"]))
        .save_file()
        .await
    {
        Ok(Some(path)) => {
            let (current_frozen, protected) = {
                let ctrl = handle.controller.lock().unwrap_or_else(|e| e.into_inner());
                (ctrl.frozen_recipe_copy, ctrl.frozen_sources.clone())
            };
            let fresh_only = source_frozen || current_frozen;
            let write_res = blocking(move || {
                crate::controller::body_export::write_recipe_file(&path, &recipe, fresh_only, &protected)?;
                Ok::<_, String>(path)
            })
            .await;
            let outcome = match write_res {
                Ok(Ok(path)) => {
                    let name = path
                        .file_name()
                        .and_then(|n| n.to_str())
                        .unwrap_or("recipe");
                    let mut ctrl = handle.controller.lock().unwrap_or_else(|e| e.into_inner());
                    ctrl.set_export_status(format!("已保存配方：{name}"));
                    Ok(())
                }
                Ok(Err(err)) => {
                    let msg = format!("保存失败：{err}");
                    let mut ctrl = handle.controller.lock().unwrap_or_else(|e| e.into_inner());
                    ctrl.set_export_status(msg.clone());
                    Err(msg)
                }
                Err(err) => {
                    let msg = format!("任务失败：{err:?}");
                    let mut ctrl = handle.controller.lock().unwrap_or_else(|e| e.into_inner());
                    ctrl.set_export_status(msg.clone());
                    Err(msg)
                }
            };
            Ok(serde_json::json!({
                "cancelled": false,
                "ok": outcome.is_ok(),
                "error": outcome.err(),
                "snapshot": snapshot_value(&handle)?,
            }))
        }
        Ok(None) => Ok(serde_json::json!({
            "cancelled": true,
            "snapshot": snapshot_value(&handle)?,
        })),
        Err(err) => {
            {
                let mut ctrl = handle.controller.lock().unwrap_or_else(|e| e.into_inner());
                ctrl.set_export_status(format!("保存对话框失败：{err}"));
            }
            Err(err)
        }
    }
}

pub(super) async fn open_accessory_kit(handle: SessionHandle) -> Result<JsonValue, String> {
    match file_dialog()
        .title("加载配饰方案")
        .button_label("加载")
        .filter(FileFilter::new("Reachin Accessories", ["json"]))
        .open_file()
        .await
    {
        Ok(Some(path)) => {
            let read_res =
                blocking(move || std::fs::read_to_string(&path).map(|text| (path, text))).await;
            let outcome = match read_res {
                Ok(Ok((path, content))) => {
                    let name = path
                        .file_name()
                        .and_then(|n| n.to_str())
                        .unwrap_or("kit")
                        .to_owned();
                    let mut ctrl = handle.controller.lock().unwrap_or_else(|e| e.into_inner());
                    ctrl.load_accessory_kit_json(&name, &content)
                }
                Ok(Err(err)) => {
                    let msg = format!("读取失败：{err}");
                    let mut ctrl = handle.controller.lock().unwrap_or_else(|e| e.into_inner());
                    ctrl.set_export_status(msg.clone());
                    Err(msg)
                }
                Err(err) => {
                    let msg = format!("任务失败：{err:?}");
                    let mut ctrl = handle.controller.lock().unwrap_or_else(|e| e.into_inner());
                    ctrl.set_export_status(msg.clone());
                    Err(msg)
                }
            };
            Ok(serde_json::json!({
                "cancelled": false,
                "ok": outcome.is_ok(),
                "error": outcome.err(),
                "snapshot": snapshot_value(&handle)?,
            }))
        }
        Ok(None) => Ok(serde_json::json!({
            "cancelled": true,
            "snapshot": snapshot_value(&handle)?,
        })),
        Err(err) => {
            {
                let mut ctrl = handle.controller.lock().unwrap_or_else(|e| e.into_inner());
                ctrl.set_export_status(format!("打开对话框失败：{err}"));
            }
            Err(err)
        }
    }
}

pub(super) async fn save_accessory_kit(handle: SessionHandle) -> Result<JsonValue, String> {
    let kit = {
        let ctrl = handle.controller.lock().unwrap_or_else(|e| e.into_inner());
        AccessoryKit::new("Custom Accessory Kit", ctrl.recipe().accessories.clone())
    };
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
            let outcome = match write_res {
                Ok(Ok(path)) => {
                    let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("kit");
                    let mut ctrl = handle.controller.lock().unwrap_or_else(|e| e.into_inner());
                    ctrl.set_export_status(format!("已保存配饰方案：{name}"));
                    Ok(())
                }
                Ok(Err(err)) => {
                    let msg = format!("保存失败：{err}");
                    let mut ctrl = handle.controller.lock().unwrap_or_else(|e| e.into_inner());
                    ctrl.set_export_status(msg.clone());
                    Err(msg)
                }
                Err(err) => {
                    let msg = format!("任务失败：{err:?}");
                    let mut ctrl = handle.controller.lock().unwrap_or_else(|e| e.into_inner());
                    ctrl.set_export_status(msg.clone());
                    Err(msg)
                }
            };
            Ok(serde_json::json!({
                "cancelled": false,
                "ok": outcome.is_ok(),
                "error": outcome.err(),
                "snapshot": snapshot_value(&handle)?,
            }))
        }
        Ok(None) => Ok(serde_json::json!({
            "cancelled": true,
            "snapshot": snapshot_value(&handle)?,
        })),
        Err(err) => {
            {
                let mut ctrl = handle.controller.lock().unwrap_or_else(|e| e.into_inner());
                ctrl.set_export_status(format!("保存对话框失败：{err}"));
            }
            Err(err)
        }
    }
}

pub(super) async fn open_export_folder(handle: SessionHandle) -> Result<JsonValue, String> {
    let req = {
        let mut ctrl = handle.controller.lock().unwrap_or_else(|e| e.into_inner());
        ctrl.prepare_export()?
    };
    match file_dialog()
        .title("选择导出文件夹")
        .button_label("导出")
        .open_folder()
        .await
    {
        Ok(Some(folder)) => {
            {
                let mut ctrl = handle.controller.lock().unwrap_or_else(|e| e.into_inner());
                ctrl.begin_export();
            }
            let recipe = req.recipe;
            let camera = req.camera;
            let res =
                blocking(move || export_package_with_camera(&recipe, &folder, camera)).await;
            let formatted = match res {
                Ok(Ok(report)) => Ok(report),
                Ok(Err(err)) => Err(ExportFailure::Package(err.to_string())),
                Err(err) => Err(ExportFailure::Task(format!("{err:?}"))),
            };
            let ok = {
                let mut ctrl = handle.controller.lock().unwrap_or_else(|e| e.into_inner());
                ctrl.finish_export(req.requested_budget, formatted)
            };
            Ok(serde_json::json!({
                "cancelled": false,
                "ok": ok,
                "snapshot": snapshot_value(&handle)?,
            }))
        }
        Ok(None) => Ok(serde_json::json!({
            "cancelled": true,
            "snapshot": snapshot_value(&handle)?,
        })),
        Err(err) => {
            {
                let mut ctrl = handle.controller.lock().unwrap_or_else(|e| e.into_inner());
                ctrl.set_export_status(format!("对话框错误：{err}"));
            }
            Err(err)
        }
    }
}
