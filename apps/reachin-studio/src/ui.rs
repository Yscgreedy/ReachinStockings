use std::{
    path::Path,
    rc::Rc,
    sync::{Arc, Mutex},
    time::Duration,
};

use nsh_core::prelude::*;
use nsh_gpu::GpuViewExt;
use reachin_core::{
    CutType, DebugViewMode, LightingPreset, MannequinFinish, NormalConvention, OpenPbrSurface,
    PRESETS, PatternType, PosePreset, Recipe, StyleProfile, WeaveType, find_preset,
};
use reachin_export::export_package;
use reachin_gpu::{SharedViewportState, ViewportState};

use crate::viewport::{NshStockingAdapter, WakerHandle};

fn bg_app() -> Rgba {
    rgb(0x16181d)
}
fn bg_panel() -> Rgba {
    rgb(0x1e2128)
}
fn bg_card() -> Rgba {
    rgb(0x262a33)
}
fn bg_accent() -> Rgba {
    rgb(0x7c6cf0)
}
fn text_primary() -> Rgba {
    rgb(0xeef0f6)
}
fn text_muted() -> Rgba {
    rgb(0x9aa2b2)
}
fn border_subtle() -> Rgba {
    rgb(0x323743)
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
        label: "Front",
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
        label: "Side",
        yaw: std::f32::consts::FRAC_PI_2,
        pitch: 0.10,
        distance: 1.52,
        target: [0.0, 0.50, 0.02],
    },
    CameraViewpoint {
        label: "Back",
        yaw: std::f32::consts::PI,
        pitch: 0.10,
        distance: 1.52,
        target: [0.0, 0.50, 0.02],
    },
    CameraViewpoint {
        label: "Close-Up",
        yaw: 0.28,
        pitch: 0.06,
        distance: 0.78,
        target: [0.0, 0.58, 0.02],
    },
];

const SKIN_TONES: [(&str, u32, [f32; 3]); 4] = [
    ("Fair", 0xf5d7c6, [0.92, 0.72, 0.58]),
    ("Natural", 0xe8c0a8, [0.89, 0.72, 0.62]),
    ("Warm", 0xc98e68, [0.58, 0.30, 0.16]),
    ("Deep", 0x6b402a, [0.16, 0.065, 0.032]),
];

const EXPORT_RESOLUTIONS: [u32; 3] = [512, 1024, 2048];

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

#[derive(Clone)]
struct StudioCtx {
    shared: SharedViewportState,
    waker: WakerHandle,
    recipe: Signal<Recipe>,
    active_preset: Signal<Option<&'static str>>,
    stats_text: Signal<String>,
    export_status: Signal<String>,
    exporting: Signal<bool>,
}

impl StudioCtx {
    fn sync_stats(&self) {
        let s = self.shared.lock().unwrap_or_else(|e| e.into_inner()).stats;
        if s.lod0_tris > 0 {
            self.stats_text.set(format!(
                "LOD0: {} tris ({} quads)  |  LOD1: {}  |  LOD2: {}",
                s.lod0_tris, s.lod0_quads, s.lod1_tris, s.lod2_tris
            ));
        }
    }

    fn schedule_stats_refresh(&self) {
        self.sync_stats();
        let this = self.clone();
        spawn(async move {
            timer(Duration::from_millis(80)).await;
            this.sync_stats();
        });
    }

    fn mutate(&self, f: impl FnMut(&mut Recipe)) {
        let next = {
            let mut guard = self.shared.lock().unwrap_or_else(|e| e.into_inner());
            guard.update_recipe(f);
            guard.recipe.clone()
        };
        self.active_preset.set(None);
        self.recipe.set(next);
        self.waker.wake();
        self.schedule_stats_refresh();
    }

    fn set_loaded_recipe(&self, recipe: Recipe) {
        let next = {
            let mut guard = self.shared.lock().unwrap_or_else(|e| e.into_inner());
            guard.set_recipe(recipe);
            guard.recipe.clone()
        };
        self.active_preset.set(None);
        self.recipe.set(next);
        self.waker.wake();
        self.schedule_stats_refresh();
    }

    fn apply_preset(&self, id: &'static str) {
        if let Some(r) = find_preset(id) {
            {
                let mut guard = self.shared.lock().unwrap_or_else(|e| e.into_inner());
                guard.set_recipe(r.clone());
            }
            self.active_preset.set(Some(id));
            self.recipe.set(r);
            self.waker.wake();
            self.schedule_stats_refresh();
        }
    }
}

fn section_title(label: &'static str) -> impl IntoElement {
    text(label)
        .text_size(px(11.0))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(text_muted())
}

fn openpbr_row(label: &'static str, value: impl Fn() -> String + 'static) -> impl IntoElement {
    view()
        .flex_row()
        .items_center()
        .justify_between()
        .py(px(1.5))
        .child(text(label).text_size(px(11.0)).text_color(text_muted()))
        .child(
            text(value)
                .text_size(px(11.0))
                .font_weight(FontWeight::MEDIUM)
                .text_color(text_primary()),
        )
}

fn pill_button(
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
        .py(px(5.0))
        .rounded(px(6.0))
        .border(px(1.0))
        .border_color(move || if a1() { bg_accent() } else { border_subtle() })
        .bg(move || if a2() { bg_accent() } else { bg_card() })
        .cursor_pointer()
        .on_press(move |_: &PressEvent| on_click())
        .child(
            text(label)
                .text_size(px(11.5))
                .text_color(move || if a3() { rgb(0xffffff) } else { text_primary() }),
        )
}

fn toggle_row(
    label: &'static str,
    checked: impl Fn() -> bool + 'static,
    on_toggle: impl Fn() + 'static,
) -> impl IntoElement {
    let checked = Rc::new(checked);
    let c1 = checked.clone();
    let c2 = checked.clone();
    let c3 = checked.clone();
    let c4 = checked;
    view()
        .flex_row()
        .items_center()
        .justify_between()
        .py(px(3.0))
        .child(text(label).text_size(px(12.0)).text_color(text_primary()))
        .child(
            view()
                .px(px(10.0))
                .py(px(3.0))
                .rounded(px(5.0))
                .border(px(1.0))
                .border_color(move || if c1() { bg_accent() } else { border_subtle() })
                .bg(move || if c2() { bg_accent() } else { bg_card() })
                .cursor_pointer()
                .on_press(move |_: &PressEvent| on_toggle())
                .child(
                    text(move || if c3() { "ON" } else { "OFF" })
                        .text_size(px(10.5))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(move || if c4() { rgb(0xffffff) } else { text_muted() }),
                ),
        )
}

fn studio_slider(
    label: &'static str,
    min: f32,
    max: f32,
    get_val: impl Fn() -> f32 + 'static,
    format_val: impl Fn(f32) -> String + 'static,
    set_val: impl Fn(f32) + 'static,
) -> impl IntoElement {
    let track_w = signal(260.0f32);
    let dragging = signal(false);
    let get_val = Rc::new(get_val);
    let g1 = get_val.clone();
    let g2 = get_val;
    let set_val = Rc::new(set_val);
    let s1 = set_val.clone();
    let s2 = set_val;

    view()
        .flex_col()
        .gap(px(4.0))
        .child(
            view()
                .flex_row()
                .items_center()
                .justify_between()
                .child(text(label).text_size(px(11.5)).text_color(text_primary()))
                .child(
                    text(move || format_val(g1()))
                        .text_size(px(11.0))
                        .text_color(text_muted()),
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
                .on_mouse_up(move |_: &MouseEvent| dragging.set(false))
                .on_mouse_leave(move |_: &MouseEvent| dragging.set(false))
                .child(
                    view()
                        .h(px(6.0))
                        .rounded(px(3.0))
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
                        .bg(rgb(0xf4f5fa))
                        .border(px(2.0))
                        .border_color(bg_accent()),
                )
                .child(view().flex_1().h(px(6.0)).rounded(px(3.0)).bg(bg_card())),
        )
}

fn color_swatch(hex: u32, linear: [f32; 3], ctx: StudioCtx) -> impl IntoElement {
    view()
        .w(px(24.0))
        .h(px(24.0))
        .rounded(px(12.0))
        .border(px(1.5))
        .border_color(border_subtle())
        .bg(rgb(hex))
        .cursor_pointer()
        .on_press(move |_: &PressEvent| {
            ctx.mutate(|r| r.textile.base_color = linear);
        })
}

fn skin_swatch(label: &'static str, hex: u32, linear: [f32; 3], ctx: StudioCtx) -> impl IntoElement {
    let r = ctx.recipe;
    let is_active = move || {
        let sc = r.get().textile.skin_color;
        (sc[0] - linear[0]).abs() < 0.02
            && (sc[1] - linear[1]).abs() < 0.02
            && (sc[2] - linear[2]).abs() < 0.02
    };
    view()
        .flex_col()
        .items_center()
        .gap(px(2.0))
        .cursor_pointer()
        .on_press(move |_: &PressEvent| {
            ctx.mutate(|rc| rc.textile.skin_color = linear);
        })
        .child(
            view()
                .w(px(22.0))
                .h(px(22.0))
                .rounded(px(11.0))
                .border(px(2.0))
                .border_color(move || if is_active() { bg_accent() } else { border_subtle() })
                .bg(rgb(hex)),
        )
        .child(text(label).text_size(px(9.5)).text_color(text_muted()))
}

/// Root NSH desktop studio component.
#[component]
pub fn StudioApp() -> impl IntoElement {
    let initial = find_preset("sheer_20d_black").unwrap_or_default();
    let shared: SharedViewportState = Arc::new(Mutex::new(ViewportState::new(initial.clone())));
    let waker = WakerHandle::default();

    let initial_stats = {
        let s = shared.lock().unwrap_or_else(|e| e.into_inner()).stats;
        format!(
            "LOD0: {} tris ({} quads)  |  LOD1: {}  |  LOD2: {}",
            s.lod0_tris, s.lod0_quads, s.lod1_tris, s.lod2_tris
        )
    };

    let ctx = StudioCtx {
        shared: shared.clone(),
        waker: waker.clone(),
        recipe: signal(initial),
        active_preset: signal(Some("sheer_20d_black")),
        stats_text: signal(initial_stats),
        export_status: signal("Ready to export GLB + PBR maps.".to_string()),
        exporting: signal(false),
    };

    // Camera pointer drag state.
    let dragging = signal(false);
    let last_pos = signal((0.0f32, 0.0f32));

    // Turntable spin state (async loop runs only while enabled; 0 CPU/GPU cost when off).
    let turntable_on = signal(false);
    let turntable_gen = signal(0u64);

    let vp_shared_down = shared.clone();
    let vp_shared_move = shared.clone();
    let vp_shared_wheel = shared.clone();
    let vp_waker_move = waker.clone();
    let vp_waker_wheel = waker.clone();

    let gpu_shared = shared.clone();
    let gpu_waker = waker.clone();

    let kb_ctx = ctx.clone();
    let kb_shared = shared.clone();
    let kb_waker = waker.clone();

    // Refresh HUD stats once first frame draws.
    let ctx_stats_tick = ctx.clone();
    spawn(async move {
        timer(Duration::from_millis(250)).await;
        ctx_stats_tick.sync_stats();
    });

    view()
        .flex_1()
        .flex_row()
        .bg(bg_app())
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
                    rc.pose.preset = PosePreset::ALL[(idx + 1) % PosePreset::ALL.len()];
                }),
                _ => {}
            }
        })
        .child(
            // Left: 3D wgpu Viewport
            view()
                .flex_1()
                .flex_col()
                .child(
                    // Floating Top Toolbar
                    view()
                        .h(px(44.0))
                        .px(px(14.0))
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .bg(bg_panel())
                        .border_b(px(1.0))
                        .border_color(border_subtle())
                        .child(
                            view()
                                .flex_row()
                                .items_center()
                                .gap(px(10.0))
                                .child(
                                    text("ReachinStockings Studio")
                                        .text_size(px(13.5))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(text_primary()),
                                )
                                .child({
                                    let r = ctx.recipe;
                                    text(move || {
                                        let binding = r.get();
                                        match binding.body_mesh_path.as_deref() {
                                            Some(p) => {
                                                let name = Path::new(p)
                                                    .file_name()
                                                    .and_then(|n| n.to_str())
                                                    .unwrap_or(p);
                                                format!("Body: {name}")
                                            }
                                            None => "UE5 / MetaHuman Profile".to_string(),
                                        }
                                    })
                                    .text_size(px(11.0))
                                    .text_color(text_muted())
                                })
                                .child({
                                    let c_import = ctx.clone();
                                    let c_reset_check = ctx.clone();
                                    let c_reset = ctx.clone();
                                    view()
                                        .flex_row()
                                        .items_center()
                                        .gap(px(5.0))
                                        .child(pill_button(
                                            "Import Body OBJ/GLB…",
                                            || false,
                                            move || {
                                                let c = c_import.clone();
                                                spawn(async move {
                                                    match file_dialog()
                                                        .title("Import Body Mesh")
                                                        .button_label("Import")
                                                        .filter(FileFilter::new(
                                                            "3D Mesh",
                                                            ["obj", "glb"],
                                                        ))
                                                        .open_file()
                                                        .await
                                                    {
                                                        Ok(Some(path)) => {
                                                            let path_str =
                                                                path.to_string_lossy().to_string();
                                                            let name = path
                                                                .file_name()
                                                                .and_then(|n| n.to_str())
                                                                .unwrap_or("body")
                                                                .to_string();
                                                            c.mutate(|rc| {
                                                                rc.body_mesh_path =
                                                                    Some(path_str.clone());
                                                            });
                                                            c.export_status.set(format!(
                                                                "Loaded body mesh: {name}"
                                                            ));
                                                        }
                                                        Ok(None) => {}
                                                        Err(err) => {
                                                            c.export_status.set(format!(
                                                                "Dialog error: {err}"
                                                            ));
                                                        }
                                                    }
                                                });
                                            },
                                        ))
                                        .child(pill_button(
                                            "Reset Body",
                                            move || {
                                                c_reset_check
                                                    .recipe
                                                    .get()
                                                    .body_mesh_path
                                                    .is_some()
                                            },
                                            move || {
                                                if c_reset.recipe.get().body_mesh_path.is_some() {
                                                    c_reset.mutate(|rc| {
                                                        rc.body_mesh_path = None;
                                                    });
                                                    c_reset.export_status.set(
                                                        "Reset to reference mannequin".to_string(),
                                                    );
                                                }
                                            },
                                        ))
                                }),
                        )
                        .child({
                            let st = ctx.stats_text;
                            text(move || st.get())
                                .text_size(px(11.0))
                                .text_color(text_muted())
                        }),
                )
                .child(
                    // Camera Viewpoint Bar
                    view()
                        .h(px(36.0))
                        .px(px(14.0))
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .gap(px(8.0))
                        .bg(bg_app())
                        .border_b(px(1.0))
                        .border_color(border_subtle())
                        .child(
                            view()
                                .flex_row()
                                .items_center()
                                .gap(px(6.0))
                                .child(section_title("CAMERA"))
                                .child({
                                    let mut row = view().flex_row().items_center().gap(px(5.0));
                                    for vp in CAMERA_VIEWPOINTS {
                                        let s = shared.clone();
                                        let w = waker.clone();
                                        row = row.child(pill_button(
                                            vp.label,
                                            || false,
                                            move || apply_viewpoint(&s, &w, vp),
                                        ));
                                    }
                                    let s_reset = shared.clone();
                                    let w_reset = waker.clone();
                                    row = row.child(pill_button("Reset", || false, move || {
                                        s_reset
                                            .lock()
                                            .unwrap_or_else(|e| e.into_inner())
                                            .reset_camera();
                                        w_reset.wake();
                                    }));
                                    let s_spin = shared.clone();
                                    let w_spin = waker.clone();
                                    row = row.child(
                                        view()
                                            .px(px(9.0))
                                            .py(px(5.0))
                                            .rounded(px(6.0))
                                            .border(px(1.0))
                                            .border_color(move || {
                                                if turntable_on.get() {
                                                    bg_accent()
                                                } else {
                                                    border_subtle()
                                                }
                                            })
                                            .bg(move || {
                                                if turntable_on.get() {
                                                    bg_accent()
                                                } else {
                                                    bg_card()
                                                }
                                            })
                                            .cursor_pointer()
                                            .on_press(move |_: &PressEvent| {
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
                                                                    .unwrap_or_else(|e| {
                                                                        e.into_inner()
                                                                    });
                                                                guard.camera.yaw += 0.014;
                                                                guard.camera_revision = guard
                                                                    .camera_revision
                                                                    .wrapping_add(1);
                                                            }
                                                            w.wake();
                                                        }
                                                    });
                                                }
                                            })
                                            .child(
                                                text(move || {
                                                    if turntable_on.get() {
                                                        "Spin ON"
                                                    } else {
                                                        "Spin OFF"
                                                    }
                                                })
                                                .text_size(px(11.5))
                                                .text_color(move || {
                                                    if turntable_on.get() {
                                                        rgb(0xffffff)
                                                    } else {
                                                        text_primary()
                                                    }
                                                }),
                                            ),
                                    );
                                    row
                                }),
                        ),
                )
                .child(
                    // Lighting Preset Bar
                    view()
                        .h(px(34.0))
                        .px(px(14.0))
                        .flex_row()
                        .items_center()
                        .gap(px(6.0))
                        .bg(bg_panel())
                        .border_b(px(1.0))
                        .border_color(border_subtle())
                        .child(section_title("LIGHTING"))
                        .child({
                            let mut row = view().flex_row().items_center().gap(px(5.0));
                            for preset in LightingPreset::ALL {
                                let c1 = ctx.clone();
                                let c2 = ctx.clone();
                                row = row.child(pill_button(
                                    preset.label(),
                                    move || c1.recipe.get().style.lighting == preset,
                                    move || c2.mutate(|rc| rc.style.lighting = preset),
                                ));
                            }
                            row
                        }),
                )
                .child(
                    // Interactive GPU Viewport surface
                    view()
                        .flex_1()
                        .flex_col()
                        .w_full()
                        .h_full()
                        .cursor_pointer()
                        .on_press_down(move |e: &PressEvent| {
                            dragging.set(true);
                            last_pos.set((e.position.x.0, e.position.y.0));
                            let _ = &vp_shared_down;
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
                            let stats_sig = ctx.stats_text;
                            gpu_view()
                                .flex_1()
                                .w_full()
                                .h_full()
                                .on_native_event(move |ev: &NativeEvent| {
                                    if ev.name.as_ref() == "stats"
                                        && let (Some(l0), Some(q0), Some(l1), Some(l2)) = (
                                            ev.data.get("lod0_tris").and_then(|v| v.as_u64()),
                                            ev.data.get("lod0_quads").and_then(|v| v.as_u64()),
                                            ev.data.get("lod1_tris").and_then(|v| v.as_u64()),
                                            ev.data.get("lod2_tris").and_then(|v| v.as_u64()),
                                        )
                                    {
                                        stats_sig.set(format!(
                                            "LOD0: {l0} tris ({q0} quads)  |  LOD1: {l1}  |  LOD2: {l2}"
                                        ));
                                    }
                                })
                                .renderer(move || {
                                    NshStockingAdapter::new(gpu_shared.clone(), gpu_waker.clone())
                                })
                        }),
                )
                .child(
                    view()
                        .h(px(26.0))
                        .px(px(14.0))
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .bg(bg_panel())
                        .border_t(px(1.0))
                        .border_color(border_subtle())
                        .child(
                            text(
                                "Drag orbit  ·  Shift+Drag pan  ·  Scroll zoom  ·  R reset  ·  P pose  ·  1/2/3 style  ·  W wire  ·  OpenPBR 1.39",
                            )
                            .text_size(px(10.5))
                            .text_color(text_muted()),
                        ),
                ),
        )
        .child(
            // Right: Inspector Sidebar
            scroll()
                .w(px(330.0))
                .bg(bg_panel())
                .border_l(px(1.0))
                .border_color(border_subtle())
                .child(
                    view()
                        .flex_col()
                        .p(px(14.0))
                        .gap(px(14.0))
                        // Presets + Recipe Load/Save
                        .child(
                            view()
                                .flex_col()
                                .gap(px(6.0))
                                .child(
                                    view()
                                        .flex_row()
                                        .items_center()
                                        .justify_between()
                                        .child(section_title("PRESETS"))
                                        .child({
                                            let c_load = ctx.clone();
                                            let c_save = ctx.clone();
                                            view()
                                                .flex_row()
                                                .gap(px(5.0))
                                                .child(pill_button(
                                                    "Load…",
                                                    || false,
                                                    move || {
                                                        let c = c_load.clone();
                                                        spawn(async move {
                                                            match file_dialog()
                                                                .title("Load Recipe")
                                                                .button_label("Open")
                                                                .filter(FileFilter::new(
                                                                    "Reachin Recipe",
                                                                    ["json"],
                                                                ))
                                                                .open_file()
                                                                .await
                                                            {
                                                                Ok(Some(path)) => {
                                                                    let read_res =
                                                                        blocking(move || {
                                                                            std::fs::read_to_string(
                                                                                &path,
                                                                            )
                                                                            .map(|text| (path, text))
                                                                        })
                                                                        .await;
                                                                    match read_res {
                                                                        Ok(Ok((path, content))) => {
                                                                            match Recipe::from_json(
                                                                                &content,
                                                                            ) {
                                                                                Ok(r) => {
                                                                                    c.set_loaded_recipe(r);
                                                                                    let name = path
                                                                                        .file_name()
                                                                                        .and_then(|n| n.to_str())
                                                                                        .unwrap_or("recipe");
                                                                                    c.export_status.set(format!(
                                                                                        "Loaded {name}"
                                                                                    ));
                                                                                }
                                                                                Err(err) => {
                                                                                    c.export_status.set(format!(
                                                                                        "Invalid recipe JSON: {err}"
                                                                                    ));
                                                                                }
                                                                            }
                                                                        }
                                                                        Ok(Err(err)) => {
                                                                            c.export_status.set(
                                                                                format!(
                                                                                    "Read error: {err}"
                                                                                ),
                                                                            );
                                                                        }
                                                                        Err(err) => {
                                                                            c.export_status.set(
                                                                                format!(
                                                                                    "Task error: {err:?}"
                                                                                ),
                                                                            );
                                                                        }
                                                                    }
                                                                }
                                                                Ok(None) => {}
                                                                Err(err) => {
                                                                    c.export_status.set(format!(
                                                                        "Dialog error: {err}"
                                                                    ));
                                                                }
                                                            }
                                                        });
                                                    },
                                                ))
                                                .child(pill_button(
                                                    "Save…",
                                                    || false,
                                                    move || {
                                                        let c = c_save.clone();
                                                        let recipe = c.recipe.get();
                                                        spawn(async move {
                                                            match file_dialog()
                                                                .title("Save Recipe")
                                                                .button_label("Save")
                                                                .file_name("design.rsk.json")
                                                                .filter(FileFilter::new(
                                                                    "Reachin Recipe",
                                                                    ["json"],
                                                                ))
                                                                .save_file()
                                                                .await
                                                            {
                                                                Ok(Some(path)) => {
                                                                    let write_res =
                                                                        blocking(move || {
                                                                            let json = recipe
                                                                                .to_json_pretty()
                                                                                .map_err(|e| {
                                                                                    e.to_string()
                                                                                })?;
                                                                            std::fs::write(
                                                                                &path, json,
                                                                            )
                                                                            .map_err(|e| {
                                                                                e.to_string()
                                                                            })?;
                                                                            Ok::<_, String>(path)
                                                                        })
                                                                        .await;
                                                                    match write_res {
                                                                        Ok(Ok(path)) => {
                                                                            let name = path
                                                                                .file_name()
                                                                                .and_then(|n| n.to_str())
                                                                                .unwrap_or("recipe");
                                                                            c.export_status.set(
                                                                                format!(
                                                                                    "Saved {name}"
                                                                                ),
                                                                            );
                                                                        }
                                                                        Ok(Err(err)) => {
                                                                            c.export_status.set(
                                                                                format!(
                                                                                    "Save error: {err}"
                                                                                ),
                                                                            );
                                                                        }
                                                                        Err(err) => {
                                                                            c.export_status.set(
                                                                                format!(
                                                                                    "Task error: {err:?}"
                                                                                ),
                                                                            );
                                                                        }
                                                                    }
                                                                }
                                                                Ok(None) => {}
                                                                Err(err) => {
                                                                    c.export_status.set(format!(
                                                                        "Dialog error: {err}"
                                                                    ));
                                                                }
                                                            }
                                                        });
                                                    },
                                                ))
                                        }),
                                )
                                .child({
                                    let mut row = view().flex_row().flex_wrap().gap(px(6.0));
                                    for p in PRESETS {
                                        let c = ctx.clone();
                                        let active_sig = ctx.active_preset;
                                        let id = p.id;
                                        row = row.child(pill_button(
                                            p.label,
                                            move || active_sig.get() == Some(id),
                                            move || c.apply_preset(id),
                                        ));
                                    }
                                    row
                                }),
                        )
                        // Pose & Mannequin
                        .child(
                            view()
                                .flex_col()
                                .gap(px(8.0))
                                .p(px(10.0))
                                .rounded(px(8.0))
                                .bg(bg_app())
                                .border(px(1.0))
                                .border_color(border_subtle())
                                .child(section_title("POSE & MANNEQUIN"))
                                .child({
                                    let mut row = view().flex_row().flex_wrap().gap(px(5.0));
                                    for preset in PosePreset::ALL {
                                        let c1 = ctx.clone();
                                        let c2 = ctx.clone();
                                        row = row.child(pill_button(
                                            preset.label(),
                                            move || c1.recipe.get().pose.preset == preset,
                                            move || c2.mutate(|r| r.pose.preset = preset),
                                        ));
                                    }
                                    row
                                })
                                .child({
                                    let c1 = ctx.clone();
                                    let c2 = ctx.clone();
                                    toggle_row(
                                        "Walk Cycle Animation",
                                        move || c1.recipe.get().pose.animate_walk,
                                        move || {
                                            c2.mutate(|rc| {
                                                rc.pose.animate_walk = !rc.pose.animate_walk;
                                            });
                                        },
                                    )
                                })
                                .child({
                                    let c = ctx.clone();
                                    let r = ctx.recipe;
                                    studio_slider(
                                        "Pose Transition",
                                        0.0,
                                        1.2,
                                        move || r.get().pose.transition_duration,
                                        |v| format!("{v:.2}s"),
                                        move |v| c.mutate(|rc| rc.pose.transition_duration = v),
                                    )
                                })
                                .child(section_title("MANNEQUIN MODEL"))
                                .child({
                                    let c1 = ctx.clone();
                                    let c2 = ctx.clone();
                                    let c3 = ctx.clone();
                                    let c4 = ctx.clone();
                                    view()
                                        .flex_row()
                                        .flex_wrap()
                                        .gap(px(5.0))
                                        .child(pill_button(
                                            "CC0 Sculpted",
                                            move || c1.recipe.get().pose.use_cc0_mannequin,
                                            move || c2.mutate(|r| r.pose.use_cc0_mannequin = true),
                                        ))
                                        .child(pill_button(
                                            "Procedural",
                                            move || !c3.recipe.get().pose.use_cc0_mannequin,
                                            move || c4.mutate(|r| r.pose.use_cc0_mannequin = false),
                                        ))
                                })
                                .child(section_title("MANNEQUIN FINISH"))
                                .child({
                                    let mut row = view().flex_row().flex_wrap().gap(px(5.0));
                                    for finish in MannequinFinish::ALL {
                                        let c1 = ctx.clone();
                                        let c2 = ctx.clone();
                                        row = row.child(pill_button(
                                            finish.label(),
                                            move || c1.recipe.get().pose.mannequin_finish == finish,
                                            move || {
                                                c2.mutate(|r| r.pose.mannequin_finish = finish)
                                            },
                                        ));
                                    }
                                    row
                                })
                                .child({
                                    let c = ctx.clone();
                                    let r = ctx.recipe;
                                    studio_slider(
                                        "Knee Bend",
                                        0.0,
                                        1.0,
                                        move || r.get().pose.knee_bend,
                                        |v| format!("{:.0}%", v * 100.0),
                                        move |v| c.mutate(|rc| rc.pose.knee_bend = v),
                                    )
                                })
                                .child({
                                    let c = ctx.clone();
                                    let r = ctx.recipe;
                                    studio_slider(
                                        "Hip Shift",
                                        -1.0,
                                        1.0,
                                        move || r.get().pose.hip_shift,
                                        |v| format!("{:+.0}%", v * 100.0),
                                        move |v| c.mutate(|rc| rc.pose.hip_shift = v),
                                    )
                                })
                                .child({
                                    let c = ctx.clone();
                                    let r = ctx.recipe;
                                    studio_slider(
                                        "Heel Arch",
                                        0.0,
                                        1.0,
                                        move || r.get().pose.heel_arch,
                                        |v| format!("{:.0}%", v * 100.0),
                                        move |v| c.mutate(|rc| rc.pose.heel_arch = v),
                                    )
                                }),
                        )
                        // Silhouette & Cut
                        .child(
                            view()
                                .flex_col()
                                .gap(px(8.0))
                                .p(px(10.0))
                                .rounded(px(8.0))
                                .bg(bg_app())
                                .border(px(1.0))
                                .border_color(border_subtle())
                                .child(section_title("SILHOUETTE & CUT"))
                                .child({
                                    let mut row = view().flex_row().flex_wrap().gap(px(5.0));
                                    for cut in CutType::ALL {
                                        let c1 = ctx.clone();
                                        let c2 = ctx.clone();
                                        row = row.child(pill_button(
                                            cut.label(),
                                            move || c1.recipe.get().silhouette.cut_type == cut,
                                            move || {
                                                c2.mutate(|r| {
                                                    r.silhouette.cut_type = cut;
                                                    r.silhouette.s_end = cut.default_s_end();
                                                });
                                            },
                                        ));
                                    }
                                    row
                                })
                                .child({
                                    let c = ctx.clone();
                                    let r = ctx.recipe;
                                    studio_slider(
                                        "Top Height (s)",
                                        0.16,
                                        1.0,
                                        move || r.get().silhouette.s_end,
                                        |v| format!("{v:.2}"),
                                        move |v| c.mutate(|rc| rc.silhouette.s_end = v),
                                    )
                                })
                                .child({
                                    let c = ctx.clone();
                                    let r = ctx.recipe;
                                    studio_slider(
                                        "Thigh Squish",
                                        0.0,
                                        1.0,
                                        move || r.get().silhouette.thigh_squish,
                                        |v| format!("{:.0}%", v * 100.0),
                                        move |v| c.mutate(|rc| rc.silhouette.thigh_squish = v),
                                    )
                                })
                                .child({
                                    let c1 = ctx.clone();
                                    let c2 = ctx.clone();
                                    toggle_row(
                                        "Back Seam",
                                        move || c1.recipe.get().silhouette.back_seam,
                                        move || {
                                            c2.mutate(|rc| {
                                                rc.silhouette.back_seam = !rc.silhouette.back_seam
                                            })
                                        },
                                    )
                                })
                                .child({
                                    let c1 = ctx.clone();
                                    let c2 = ctx.clone();
                                    toggle_row(
                                        "Scalloped Lace Welt",
                                        move || c1.recipe.get().silhouette.lace_welt,
                                        move || {
                                            c2.mutate(|rc| {
                                                rc.silhouette.lace_welt = !rc.silhouette.lace_welt
                                            })
                                        },
                                    )
                                })
                                .child({
                                    let c1 = ctx.clone();
                                    let c2 = ctx.clone();
                                    toggle_row(
                                        "Open Toe",
                                        move || c1.recipe.get().silhouette.open_toe,
                                        move || {
                                            c2.mutate(|rc| {
                                                rc.silhouette.open_toe = !rc.silhouette.open_toe
                                            })
                                        },
                                    )
                                })
                                .child({
                                    let c1 = ctx.clone();
                                    let c2 = ctx.clone();
                                    toggle_row(
                                        "Reinforced Toe",
                                        move || c1.recipe.get().textile.reinforced_toe,
                                        move || {
                                            c2.mutate(|rc| {
                                                rc.textile.reinforced_toe =
                                                    !rc.textile.reinforced_toe
                                            })
                                        },
                                    )
                                })
                                .child({
                                    let c1 = ctx.clone();
                                    let c2 = ctx.clone();
                                    toggle_row(
                                        "Reinforced Heel",
                                        move || c1.recipe.get().textile.reinforced_heel,
                                        move || {
                                            c2.mutate(|rc| {
                                                rc.textile.reinforced_heel =
                                                    !rc.textile.reinforced_heel
                                            })
                                        },
                                    )
                                })
                                .child({
                                    let c1 = ctx.clone();
                                    let c2 = ctx.clone();
                                    toggle_row(
                                        "Reinforced Gusset",
                                        move || c1.recipe.get().textile.reinforced_gusset,
                                        move || {
                                            c2.mutate(|rc| {
                                                rc.textile.reinforced_gusset =
                                                    !rc.textile.reinforced_gusset
                                            })
                                        },
                                    )
                                }),
                        )
                        // Textile & Optical
                        .child(
                            view()
                                .flex_col()
                                .gap(px(8.0))
                                .p(px(10.0))
                                .rounded(px(8.0))
                                .bg(bg_app())
                                .border(px(1.0))
                                .border_color(border_subtle())
                                .child(section_title("TEXTILE & OPTICAL"))
                                .child({
                                    let mut row = view().flex_row().flex_wrap().gap(px(5.0));
                                    for w in WeaveType::ALL {
                                        let c1 = ctx.clone();
                                        let c2 = ctx.clone();
                                        row = row.child(pill_button(
                                            w.label(),
                                            move || c1.recipe.get().textile.weave_type == w,
                                            move || c2.mutate(|rc| rc.textile.weave_type = w),
                                        ));
                                    }
                                    row
                                })
                                .child({
                                    let c = ctx.clone();
                                    let r = ctx.recipe;
                                    studio_slider(
                                        "Denier (D)",
                                        5.0,
                                        180.0,
                                        move || r.get().textile.denier,
                                        |v| format!("{v:.0}D"),
                                        move |v| c.mutate(|rc| rc.textile.denier = v),
                                    )
                                })
                                .child({
                                    let c = ctx.clone();
                                    let r = ctx.recipe;
                                    studio_slider(
                                        "Oil Shine / Gloss",
                                        0.0,
                                        1.0,
                                        move || r.get().textile.oiliness,
                                        |v| format!("{:.0}%", v * 100.0),
                                        move |v| c.mutate(|rc| rc.textile.oiliness = v),
                                    )
                                })
                                .child({
                                    let c = ctx.clone();
                                    let r = ctx.recipe;
                                    studio_slider(
                                        "Micro-Fiber Sheen",
                                        0.0,
                                        1.0,
                                        move || r.get().textile.sheen,
                                        |v| format!("{:.0}%", v * 100.0),
                                        move |v| c.mutate(|rc| rc.textile.sheen = v),
                                    )
                                })
                                .child({
                                    let c = ctx.clone();
                                    let r = ctx.recipe;
                                    studio_slider(
                                        "Micro Weave Scale",
                                        12.0,
                                        120.0,
                                        move || r.get().textile.micro_scale,
                                        |v| format!("{v:.0}x"),
                                        move |v| c.mutate(|rc| rc.textile.micro_scale = v),
                                    )
                                })
                                .child(
                                    view()
                                        .flex_row()
                                        .items_center()
                                        .gap(px(8.0))
                                        .pt(px(2.0))
                                        .child(
                                            text("Yarn")
                                                .text_size(px(11.5))
                                                .text_color(text_muted()),
                                        )
                                        .child(color_swatch(
                                            0x161418,
                                            [0.055, 0.05, 0.062],
                                            ctx.clone(),
                                        ))
                                        .child(color_swatch(
                                            0x3a2a24,
                                            [0.16, 0.10, 0.08],
                                            ctx.clone(),
                                        ))
                                        .child(color_swatch(
                                            0xcba896,
                                            [0.68, 0.48, 0.38],
                                            ctx.clone(),
                                        ))
                                        .child(color_swatch(
                                            0xebe8ee,
                                            [0.85, 0.83, 0.87],
                                            ctx.clone(),
                                        ))
                                        .child(color_swatch(
                                            0x4a1d28,
                                            [0.22, 0.055, 0.085],
                                            ctx.clone(),
                                        )),
                                )
                                .child(
                                    view()
                                        .flex_row()
                                        .items_center()
                                        .gap(px(10.0))
                                        .pt(px(2.0))
                                        .child(
                                            text("Skin")
                                                .text_size(px(11.5))
                                                .text_color(text_muted()),
                                        )
                                        .child({
                                            let mut row = view().flex_row().items_center().gap(px(8.0));
                                            for (label, hex, linear) in SKIN_TONES {
                                                row = row.child(skin_swatch(
                                                    label,
                                                    hex,
                                                    linear,
                                                    ctx.clone(),
                                                ));
                                            }
                                            row
                                        }),
                                ),
                        )
                        // Pattern & Damage
                        .child(
                            view()
                                .flex_col()
                                .gap(px(8.0))
                                .p(px(10.0))
                                .rounded(px(8.0))
                                .bg(bg_app())
                                .border(px(1.0))
                                .border_color(border_subtle())
                                .child(section_title("PATTERN & DAMAGE"))
                                .child({
                                    let mut row = view().flex_row().flex_wrap().gap(px(5.0));
                                    for pat in PatternType::ALL {
                                        let c1 = ctx.clone();
                                        let c2 = ctx.clone();
                                        row = row.child(pill_button(
                                            pat.label(),
                                            move || c1.recipe.get().textile.pattern == pat,
                                            move || c2.mutate(|rc| rc.textile.pattern = pat),
                                        ));
                                    }
                                    row
                                })
                                .child({
                                    let c = ctx.clone();
                                    let r = ctx.recipe;
                                    studio_slider(
                                        "Pattern Scale",
                                        0.25,
                                        4.0,
                                        move || r.get().textile.pattern_scale,
                                        |v| format!("{v:.2}x"),
                                        move |v| c.mutate(|rc| rc.textile.pattern_scale = v),
                                    )
                                })
                                .child({
                                    let c = ctx.clone();
                                    let r = ctx.recipe;
                                    studio_slider(
                                        "Pattern Opacity",
                                        0.0,
                                        1.0,
                                        move || r.get().textile.pattern_opacity,
                                        |v| format!("{:.0}%", v * 100.0),
                                        move |v| c.mutate(|rc| rc.textile.pattern_opacity = v),
                                    )
                                })
                                .child({
                                    let c = ctx.clone();
                                    let r = ctx.recipe;
                                    studio_slider(
                                        "Runs / Ladders",
                                        0.0,
                                        1.0,
                                        move || r.get().textile.damage_runs,
                                        |v| format!("{:.0}%", v * 100.0),
                                        move |v| c.mutate(|rc| rc.textile.damage_runs = v),
                                    )
                                })
                                .child({
                                    let c = ctx.clone();
                                    let r = ctx.recipe;
                                    view()
                                        .flex_row()
                                        .items_center()
                                        .justify_between()
                                        .pt(px(2.0))
                                        .child(
                                            text(move || {
                                                format!("Seed: {}", r.get().textile.damage_seed)
                                            })
                                            .text_size(px(11.0))
                                            .text_color(text_muted()),
                                        )
                                        .child(pill_button(
                                            "Reseed Runs",
                                            || false,
                                            move || {
                                                c.mutate(|rc| {
                                                    rc.textile.damage_seed =
                                                        rc.textile.damage_seed.wrapping_add(1);
                                                });
                                            },
                                        ))
                                }),
                        )
                        // Style & Debug
                        .child(
                            view()
                                .flex_col()
                                .gap(px(8.0))
                                .p(px(10.0))
                                .rounded(px(8.0))
                                .bg(bg_app())
                                .border(px(1.0))
                                .border_color(border_subtle())
                                .child(section_title("STYLE COMPILER"))
                                .child({
                                    let mut row = view().flex_row().flex_wrap().gap(px(5.0));
                                    for st in StyleProfile::ALL {
                                        let c1 = ctx.clone();
                                        let c2 = ctx.clone();
                                        row = row.child(pill_button(
                                            st.label(),
                                            move || c1.recipe.get().style.profile == st,
                                            move || c2.mutate(|rc| rc.style.profile = st),
                                        ));
                                    }
                                    row
                                })
                                .child({
                                    let c = ctx.clone();
                                    let r = ctx.recipe;
                                    studio_slider(
                                        "NPR Steps",
                                        2.0,
                                        8.0,
                                        move || r.get().style.npr_steps,
                                        |v| format!("{:.0}", v.round()),
                                        move |v| c.mutate(|rc| rc.style.npr_steps = v.round()),
                                    )
                                })
                                .child({
                                    let c = ctx.clone();
                                    let r = ctx.recipe;
                                    studio_slider(
                                        "Rim Strength",
                                        0.0,
                                        1.0,
                                        move || r.get().style.rim_strength,
                                        |v| format!("{:.0}%", v * 100.0),
                                        move |v| c.mutate(|rc| rc.style.rim_strength = v),
                                    )
                                })
                                .child(section_title("DEBUG VIEW"))
                                .child({
                                    let mut row = view().flex_row().flex_wrap().gap(px(5.0));
                                    for dv in DebugViewMode::ALL {
                                        let c1 = ctx.clone();
                                        let c2 = ctx.clone();
                                        row = row.child(pill_button(
                                            dv.label(),
                                            move || c1.recipe.get().style.debug_view == dv,
                                            move || c2.mutate(|rc| rc.style.debug_view = dv),
                                        ));
                                    }
                                    row
                                }),
                        )
                        // OpenPBR Surface (live read-only IR)
                        .child({
                            let r1 = ctx.recipe;
                            let r2 = ctx.recipe;
                            let r3 = ctx.recipe;
                            let r4 = ctx.recipe;
                            let r5 = ctx.recipe;
                            let r6 = ctx.recipe;
                            let r7 = ctx.recipe;
                            let r8 = ctx.recipe;
                            let r9 = ctx.recipe;
                            let r10 = ctx.recipe;
                            view()
                                .flex_col()
                                .gap(px(5.0))
                                .p(px(10.0))
                                .rounded(px(8.0))
                                .bg(bg_app())
                                .border(px(1.0))
                                .border_color(border_subtle())
                                .child(
                                    view()
                                        .flex_row()
                                        .items_center()
                                        .justify_between()
                                        .pb(px(2.0))
                                        .child(section_title("OPENPBR SURFACE"))
                                        .child(
                                            text("1.39")
                                                .text_size(px(10.0))
                                                .text_color(bg_accent()),
                                        ),
                                )
                                .child(openpbr_row("Base Roughness", move || {
                                    let m = OpenPbrSurface::from_recipe(&r1.get());
                                    format!("{:.2}", m.base_diffuse_roughness)
                                }))
                                .child(openpbr_row("Spec Rough / Aniso", move || {
                                    let m = OpenPbrSurface::from_recipe(&r2.get());
                                    format!(
                                        "{:.2} / {:.2}",
                                        m.specular_roughness, m.specular_roughness_anisotropy
                                    )
                                }))
                                .child(openpbr_row("Coat / Darkening", move || {
                                    let m = OpenPbrSurface::from_recipe(&r3.get());
                                    format!("{:.2} / {:.2}", m.coat_weight, m.coat_darkening)
                                }))
                                .child(openpbr_row("Fuzz / Roughness", move || {
                                    let m = OpenPbrSurface::from_recipe(&r4.get());
                                    format!("{:.2} / {:.2}", m.fuzz_weight, m.fuzz_roughness)
                                }))
                                .child(
                                    view()
                                        .flex_row()
                                        .items_center()
                                        .justify_between()
                                        .pt(px(4.0))
                                        .border_t(px(1.0))
                                        .border_color(border_subtle())
                                        .child(
                                            text(move || {
                                                let m = OpenPbrSurface::from_recipe(&r5.get());
                                                format!("IOR (Nylon) {:.2}", m.specular_ior)
                                            })
                                            .text_size(px(10.5))
                                            .text_color(text_muted()),
                                        )
                                        .child(
                                            view()
                                                .px(px(7.0))
                                                .py(px(2.0))
                                                .rounded(px(4.0))
                                                .border(px(1.0))
                                                .border_color(move || {
                                                    if OpenPbrSurface::from_recipe(&r6.get())
                                                        .geometry_thin_walled
                                                    {
                                                        bg_accent()
                                                    } else {
                                                        border_subtle()
                                                    }
                                                })
                                                .bg(move || {
                                                    if OpenPbrSurface::from_recipe(&r7.get())
                                                        .geometry_thin_walled
                                                    {
                                                        rgb(0x2a2740)
                                                    } else {
                                                        bg_card()
                                                    }
                                                })
                                                .child(
                                                    text(move || {
                                                        if OpenPbrSurface::from_recipe(&r8.get())
                                                            .geometry_thin_walled
                                                        {
                                                            "Thin-Walled: ON"
                                                        } else {
                                                            "Thin-Walled: OFF"
                                                        }
                                                    })
                                                    .text_size(px(10.0))
                                                    .font_weight(FontWeight::SEMIBOLD)
                                                    .text_color(move || {
                                                        if OpenPbrSurface::from_recipe(&r9.get())
                                                            .geometry_thin_walled
                                                        {
                                                            text_primary()
                                                        } else {
                                                            text_muted()
                                                        }
                                                    }),
                                                ),
                                        ),
                                )
                                .child(
                                    text(move || {
                                        let m = OpenPbrSurface::from_recipe(&r10.get());
                                        format!(
                                            "Opacity {:.0}%  ·  k={:.3}  ·  β={:.2}",
                                            m.geometry_opacity * 100.0,
                                            m.stocking_ext.absorption_k,
                                            m.stocking_ext.fresnel_beta
                                        )
                                    })
                                    .text_size(px(10.0))
                                    .text_color(text_muted()),
                                )
                        })
                        // Export
                        .child(
                            view()
                                .flex_col()
                                .gap(px(8.0))
                                .p(px(10.0))
                                .rounded(px(8.0))
                                .bg(bg_app())
                                .border(px(1.0))
                                .border_color(border_subtle())
                                .child(section_title("ENGINEERING EXPORT"))
                                .child({
                                    let c1 = ctx.clone();
                                    let c2 = ctx.clone();
                                    let c3 = ctx.clone();
                                    let c4 = ctx.clone();
                                    view()
                                        .flex_row()
                                        .gap(px(5.0))
                                        .child(pill_button(
                                            "DirectX (UE5)",
                                            move || {
                                                c1.recipe.get().export.normal_convention
                                                    == NormalConvention::DirectX
                                            },
                                            move || {
                                                c2.mutate(|rc| {
                                                    rc.export.normal_convention =
                                                        NormalConvention::DirectX
                                                })
                                            },
                                        ))
                                        .child(pill_button(
                                            "OpenGL (Blender)",
                                            move || {
                                                c3.recipe.get().export.normal_convention
                                                    == NormalConvention::OpenGL
                                            },
                                            move || {
                                                c4.mutate(|rc| {
                                                    rc.export.normal_convention =
                                                        NormalConvention::OpenGL
                                                })
                                            },
                                        ))
                                })
                                .child(
                                    view()
                                        .flex_row()
                                        .items_center()
                                        .gap(px(6.0))
                                        .child(
                                            text("Map Res")
                                                .text_size(px(11.0))
                                                .text_color(text_muted()),
                                        )
                                        .child({
                                            let mut row = view().flex_row().gap(px(5.0));
                                            for res in EXPORT_RESOLUTIONS {
                                                let c1 = ctx.clone();
                                                let c2 = ctx.clone();
                                                row = row.child(pill_button(
                                                    res.to_string(),
                                                    move || {
                                                        c1.recipe.get().export.macro_resolution
                                                            == res
                                                    },
                                                    move || {
                                                        c2.mutate(|rc| {
                                                            rc.export.macro_resolution = res
                                                        })
                                                    },
                                                ));
                                            }
                                            row
                                        }),
                                )
                                .child({
                                    let c = ctx.clone();
                                    let exporting = ctx.exporting;
                                    view()
                                        .h(px(36.0))
                                        .rounded(px(7.0))
                                        .bg(move || {
                                            if exporting.get() {
                                                rgb(0x4c4578)
                                            } else {
                                                bg_accent()
                                            }
                                        })
                                        .items_center()
                                        .justify_center()
                                        .cursor_pointer()
                                        .on_press(move |_: &PressEvent| {
                                            if c.exporting.get() {
                                                return;
                                            }
                                            let recipe = c.recipe.get();
                                            let status = c.export_status;
                                            let flag = c.exporting;
                                            spawn(async move {
                                                match file_dialog()
                                                    .title("Select Export Folder")
                                                    .button_label("Export")
                                                    .open_folder()
                                                    .await
                                                {
                                                    Ok(Some(folder)) => {
                                                        flag.set(true);
                                                        status.set(
                                                            "Exporting GLB + PBR maps…".to_string(),
                                                        );
                                                        let res = blocking(move || {
                                                            export_package(&recipe, &folder)
                                                        })
                                                        .await;
                                                        flag.set(false);
                                                        match res {
                                                            Ok(Ok(report)) => status.set(format!(
                                                                "Exported {} files (LOD0 {} tris)",
                                                                report.files.len(),
                                                                report.lod0_tris
                                                            )),
                                                            Ok(Err(err)) => status
                                                                .set(format!("Export error: {err}")),
                                                            Err(err) => status
                                                                .set(format!("Task error: {err:?}")),
                                                        }
                                                    }
                                                    Ok(None) => {}
                                                    Err(err) => {
                                                        status.set(format!("Dialog error: {err}"));
                                                    }
                                                }
                                            });
                                        })
                                        .child(
                                            text(move || {
                                                if exporting.get() {
                                                    "Exporting…"
                                                } else {
                                                    "Export GLB + PBR Pack…"
                                                }
                                            })
                                            .text_size(px(12.0))
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(white()),
                                        )
                                })
                                .child({
                                    let st = ctx.export_status;
                                    text(move || st.get())
                                        .text_size(px(10.5))
                                        .text_color(text_muted())
                                }),
                        ),
                ),
        )
}
