use std::{
    cell::RefCell,
    path::{Path, PathBuf},
    rc::Rc,
    time::Duration,
};

use nsh_core::{element::input, prelude::*};
use nsh_gpu::GpuViewExt;
use reachin_core::{
    AccessoryItem, AccessoryKind, AccessoryKit, BodyInputOrientation, BodyInputUnits,
    BuiltinMannequin, CutType, DebugViewMode, ExportFitBasis, ExternalBodyInput,
    GarmentCutTemplate, LightingPreset, MannequinFinish, NormalConvention, PRESETS, PatternType,
    PosePreset, Recipe, StyleProfile, WeaveType, render_budget::RenderTriangleBudget,
};
#[cfg(test)]
use reachin_core::{ExportProfile, PresetCutDefaults, create_design};
use reachin_export::{export_package_with_camera, validate_optics_v1_resolution};
use reachin_gpu::SharedViewportState;

use crate::accessories_ui::build_accessories_tab;
use crate::body_input::{BodyInputDraft, external_selected, has_external_path};
use crate::controller::{
    BundlePreview, CAMERA_VIEWPOINTS, OpenPbrOverrideField, StudioController, ViewportWaker,
    YARN_CLOSEUP_CAMERA_INDEX,
    body_export::{EXPORT_RESOLUTIONS, ExportFailure, optics_export_hint},
    charts::{OpenPbrSnapshot, color_close, linear_channel, srgb_byte},
    range_fraction,
};
use crate::export_budget;
use crate::industrial::Draft;
use crate::viewport::NshStockingAdapter;

mod body_tab;
mod components;
mod ctx;
mod export_tab;
mod industrial_panel;
mod labels;
mod material_tab;
mod style_tab;
mod wear;
mod widgets;

#[allow(unused_imports)]
use self::body_tab::build_body_tab;
pub(super) use self::ctx::StudioCtx;
use self::export_tab::build_export_tab;
pub(super) use self::labels::{InspectorTab, lighting_label, pose_label};
use self::material_tab::build_material_tab;
use self::style_tab::build_style_tab;
pub(super) use self::widgets::*;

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

// ── Root Studio Component ─────────────────────────────────────────────────────

#[component]
pub fn StudioApp() -> impl IntoElement {
    let ctx = StudioCtx::new_default();
    let active_camera = ctx.active_camera;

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

    // Build keyboard handler clone.
    let kb_ctx = ctx.clone();

    // Build header camera controls.
    let mut cam_seg = segmented_well();
    for (idx, vp) in CAMERA_VIEWPOINTS.iter().copied().enumerate() {
        let c = ctx.clone();
        cam_seg = cam_seg.child(compact_seg_item(
            vp.label,
            move || active_camera.get() == Some(idx),
            move || c.exec(|ctrl| ctrl.set_camera_viewpoint(idx)),
        ));
    }

    let c_detail = ctx.clone();
    cam_seg = cam_seg.child(compact_seg_item(
        "纱线",
        move || active_camera.get() == Some(YARN_CLOSEUP_CAMERA_INDEX),
        move || c_detail.exec(|ctrl| ctrl.set_camera_viewpoint(YARN_CLOSEUP_CAMERA_INDEX)),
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
    let vp_ctx_move = ctx.clone();
    let vp_ctx_wheel = ctx.clone();
    let gpu_shared = ctx.shared.clone();
    let gpu_waker = ctx.waker.clone();
    let gpu_bundle = ctx.ctrl.borrow().bundle();

    let ctx_hdr_import = ctx.clone();
    let r_hdr_body = ctx.recipe;
    let r_hdr_body_error = ctx.body_mesh_error;
    let r_hdr_body_pending = ctx.body_mesh_pending;
    let ctx_hdr_export = ctx.clone();
    let stats_hdr = ctx.stats_compact;

    let c_reset = ctx.clone();
    let c_spin = ctx.clone();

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
                "r" | "R" => kb_ctx.exec(|ctrl| ctrl.reset_camera()),
                "1" => kb_ctx.exec(|ctrl| ctrl.set_style_profile(StyleProfile::PhotorealPbr)),
                "2" => kb_ctx.exec(|ctrl| ctrl.set_style_profile(StyleProfile::StylizedPbr)),
                "3" => kb_ctx.exec(|ctrl| ctrl.set_style_profile(StyleProfile::AnimeNpr)),
                "w" | "W" => kb_ctx.exec(|ctrl| ctrl.toggle_wireframe()),
                "p" | "P" => kb_ctx.exec(|ctrl| ctrl.cycle_pose_preset()),
                " " => kb_ctx.exec(|ctrl| ctrl.toggle_walk()),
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
                                    c_reset.exec(|ctrl| ctrl.reset_camera());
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
                                            let c = c_spin.clone();
                                            spawn(async move {
                                                loop {
                                                    timer(Duration::from_millis(33)).await;
                                                    if !turntable_on.get()
                                                        || turntable_gen.get() != next_gen
                                                    {
                                                        break;
                                                    }
                                                    c.ctrl.borrow_mut().step_turntable(0.014);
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
                                vp_ctx_move.drag_camera(dx, dy, e.modifiers.shift);
                            }
                        })
                        .on_mouse_up(move |_: &MouseEvent| dragging.set(false))
                        .on_mouse_leave(move |_: &MouseEvent| dragging.set(false))
                        .on_wheel(move |e: &WheelEvent| {
                            let dy = match e.delta {
                                WheelDelta::Points(p) => p.y.0,
                                WheelDelta::Lines(p) => p.y * 18.0,
                            };
                            vp_ctx_wheel.ctrl.borrow_mut().zoom(dy);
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
