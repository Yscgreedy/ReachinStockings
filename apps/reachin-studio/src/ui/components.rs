//! Reusable Studio UI widgets for compact industrial editing and live Canvas charts.

use std::f32::consts::TAU;
use std::rc::Rc;

use nsh_core::element::input;
use nsh_core::prelude::*;
use reachin_core::{
    OpenPbrSurface,
    covered::Bundle,
    industrial::{Covering, IndustrialSpec},
};

use super::{
    StudioCtx, bg_accent, bg_accent_soft, bg_card, bg_well, border_subtle, text_muted,
    text_primary, text_secondary,
};

/// Styled dark tooltip element for `Interactive::tooltip(...)`.
pub(super) fn tip_box(msg: &'static str) -> View {
    view()
        .max_w(px(220.0))
        .px(px(8.0))
        .py(px(5.0))
        .rounded(px(6.0))
        .bg(rgb(0x101218))
        .border(px(1.0))
        .border_color(border_subtle())
        .child(text(msg).text_size(px(10.0)).text_color(text_primary()))
}

/// Equal-width two-column horizontal layout for paired controls.
pub(super) fn compact_pair_row(
    left: impl IntoElement + 'static,
    right: impl IntoElement + 'static,
) -> impl IntoElement {
    view()
        .flex_row()
        .w_full()
        .gap(px(8.0))
        .child(view().flex_1().child(left))
        .child(view().flex_1().child(right))
}

fn kpi_pill(
    label: &'static str,
    value: impl Fn() -> String + 'static,
    tip: &'static str,
) -> impl IntoElement {
    view()
        .flex_1()
        .flex_col()
        .items_center()
        .gap(px(1.0))
        .px(px(6.0))
        .py(px(4.5))
        .rounded(px(6.0))
        .bg(bg_well())
        .border(px(1.0))
        .border_color(border_subtle())
        .tooltip(tip_box(tip))
        .child(text(label).text_size(px(9.5)).text_color(text_muted()))
        .child(
            text(value)
                .text_size(px(10.5))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(text_primary()),
        )
}

/// Persistent compact strip displaying live derived physical/optical metrics.
pub(super) fn metric_kpi_strip(ctx: StudioCtx) -> impl IntoElement {
    let r1 = ctx.recipe;
    let r2 = ctx.recipe;
    let r3 = ctx.recipe;
    let r4 = ctx.recipe;
    let r5 = ctx.recipe;
    view()
        .flex_row()
        .w_full()
        .gap(px(5.0))
        .child(kpi_pill(
            "成纱 D",
            move || {
                let spec = r1.get().industrial;
                let has_process = match spec.covering {
                    Covering::Plain => true,
                    Covering::SCY => spec.scy.is_some(),
                    Covering::DCY => spec.dcy.is_some(),
                    Covering::ACY => spec.acy.is_some(),
                };
                if has_process {
                    spec.estimated_denier().map_or("—".into(), |d| format!("{d:.1}"))
                } else {
                    "—".into()
                }
            },
            "估算成纱旦数；缺少包覆工艺时不显示估算，光学模型仍可回退到主纱",
        ))
        .child(kpi_pill(
            "DPF",
            move || {
                r2.get()
                    .industrial
                    .outer_dpf()
                    .map_or("—".into(), |d| format!("{d:.2}"))
            },
            "外层单丝纤度（Denier Per Filament），越小越细腻柔和，越大越锐利闪亮",
        ))
        .child(kpi_pill(
            "克重",
            move || format!("{:.0}g", r3.get().industrial.areal_density_gsm()),
            "织物面密度 GSM (g/m²)，同时驱动 VBD 动态布料的节点质量与弯曲刚度",
        ))
        .child(kpi_pill(
            "紧度 K",
            move || format!("{:.2}", r4.get().industrial.cover_factor()),
            "针织紧度因子 K = √D / 线圈长度(mm)",
        ))
        .child(kpi_pill(
            "IOR",
            move || format!("{:.2}", OpenPbrSurface::from_recipe(&r5.get()).specular_ior),
            "由最外层可见纱线聚合物决定的 OpenPBR 折射率",
        ))
}

fn step_btn(symbol: &'static str, on_click: impl Fn() + 'static) -> impl IntoElement {
    view()
        .w(px(16.0))
        .h(px(16.0))
        .rounded(px(4.0))
        .bg(bg_well())
        .border(px(1.0))
        .border_color(border_subtle())
        .items_center()
        .justify_center()
        .cursor_pointer()
        .on_press(move |_: &PressEvent| on_click())
        .child(
            text(symbol)
                .text_size(px(10.5))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(text_secondary()),
        )
}

/// Enhanced slider with optional tooltip, `-`/`+` micro-steppers, and click-to-edit numeric input.
#[allow(clippy::too_many_arguments)]
pub(super) fn stepper_slider_with_commit(
    label: &'static str,
    tip: &'static str,
    min: f32,
    max: f32,
    step: f32,
    get_val: impl Fn() -> f32 + 'static,
    format_val: impl Fn(f32) -> String + 'static,
    set_val: impl Fn(f32) + 'static,
    on_commit: impl Fn() + 'static,
) -> impl IntoElement {
    let track_w = signal(180.0f32);
    let dragging = signal(false);
    let editing = signal(false);
    let edit_text = signal(String::new());

    let get_val = Rc::new(get_val);
    let g_fmt = get_val.clone();
    let g_dec = get_val.clone();
    let g_inc = get_val.clone();
    let g_open = get_val.clone();
    let g_bar = get_val;

    let set_val = Rc::new(set_val);
    let s_down = set_val.clone();
    let s_move = set_val.clone();
    let s_dec = set_val.clone();
    let s_inc = set_val.clone();
    let s_input = set_val;

    let on_commit = Rc::new(on_commit);
    let c_up = on_commit.clone();
    let c_leave = on_commit.clone();
    let c_dec = on_commit.clone();
    let c_inc = on_commit.clone();
    let c_input = on_commit;

    let format_val = Rc::new(format_val);
    let fmt_disp = format_val;

    let title_el = if tip.is_empty() {
        view().child(text(label).text_size(px(11.0)).text_color(text_primary()))
    } else {
        view()
            .tooltip(tip_box(tip))
            .child(text(label).text_size(px(11.0)).text_color(text_primary()))
    };

    view()
        .flex_col()
        .gap(px(2.5))
        .child(
            view()
                .flex_row()
                .items_center()
                .justify_between()
                .gap(px(4.0))
                .child(title_el)
                .child(
                    view()
                        .flex_row()
                        .items_center()
                        .gap(px(3.0))
                        .child(step_btn("−", move || {
                            let next = (g_dec() - step).clamp(min, max);
                            s_dec(next);
                            c_dec();
                        }))
                        .child(when(
                            move || !editing.get(),
                            move || {
                                let g_open = g_open.clone();
                                let fmt_disp = fmt_disp.clone();
                                view()
                                    .px(px(4.0))
                                    .py(px(1.5))
                                    .rounded(px(4.0))
                                    .bg(bg_well())
                                    .cursor_pointer()
                                    .tooltip(tip_box("点击直接输入数值"))
                                    .on_press(move |_: &PressEvent| {
                                        let v = g_open();
                                        let s = if step >= 1.0 {
                                            format!("{v:.0}")
                                        } else if step >= 0.1 {
                                            format!("{v:.1}")
                                        } else if step >= 0.01 {
                                            format!("{v:.2}")
                                        } else {
                                            format!("{v:.4}")
                                        };
                                        edit_text.set(s);
                                        editing.set(true);
                                    })
                                    .child({
                                        let g_fmt = g_fmt.clone();
                                        text(move || fmt_disp(g_fmt()))
                                            .text_size(px(10.0))
                                            .font_weight(FontWeight::MEDIUM)
                                            .text_color(text_secondary())
                                    })
                            },
                        ))
                        .child(when(
                            move || editing.get(),
                            move || {
                                let s_input = s_input.clone();
                                let c_input = c_input.clone();
                                input()
                                    .w(px(54.0))
                                    .h(px(18.0))
                                    .px(px(4.0))
                                    .rounded(px(4.0))
                                    .bg(bg_accent_soft())
                                    .border(px(1.0))
                                    .border_color(bg_accent())
                                    .text_size(px(10.0))
                                    .text_color(text_primary())
                                    .value(move || edit_text.get())
                                    .auto_focus(true)
                                    .select_text_on_focus(true)
                                    .on_change(move |txt: &str| edit_text.set(txt.to_owned()))
                                    .on_submit(move |txt: &str| {
                                        if let Ok(parsed) = txt.trim().parse::<f32>()
                                            && parsed.is_finite()
                                        {
                                            s_input(parsed.clamp(min, max));
                                            c_input();
                                        }
                                        editing.set(false);
                                    })
                                    .on_key_press(move |key: &str| {
                                        if key == "Escape" {
                                            editing.set(false);
                                        }
                                    })
                            },
                        ))
                        .child(step_btn("+", move || {
                            let next = (g_inc() + step).clamp(min, max);
                            s_inc(next);
                            c_inc();
                        })),
                ),
        )
        .child(
            view()
                .h(px(16.0))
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
                    s_down(min + (max - min) * t);
                })
                .on_mouse_move(move |e: &MouseEvent| {
                    if dragging.get() || e.pressed_button.is_some() {
                        let w = track_w.get().max(1.0);
                        let t = (e.position.x.0 / w).clamp(0.0, 1.0);
                        s_move(min + (max - min) * t);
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
                            let t = ((g_bar() - min) / (max - min)).clamp(0.0, 1.0);
                            let usable = (track_w.get() - 10.0).max(0.0);
                            px(t * usable)
                        }),
                )
                .child(
                    view()
                        .w(px(10.0))
                        .h(px(10.0))
                        .rounded(px(5.0))
                        .bg(rgb(0xf6f7fb))
                        .border(px(2.0))
                        .border_color(bg_accent()),
                )
                .child(view().flex_1().h(px(4.0)).rounded(px(2.0)).bg(bg_well())),
        )
}

#[allow(clippy::too_many_arguments)]
pub(super) fn stepper_slider(
    label: &'static str,
    tip: &'static str,
    min: f32,
    max: f32,
    step: f32,
    get_val: impl Fn() -> f32 + 'static,
    format_val: impl Fn(f32) -> String + 'static,
    set_val: impl Fn(f32) + 'static,
) -> impl IntoElement {
    stepper_slider_with_commit(label, tip, min, max, step, get_val, format_val, set_val, || {})
}

fn polymer_color(material: &str) -> Rgba {
    match material.trim().to_ascii_uppercase().as_str() {
        "PU" | "SPANDEX" | "ELASTANE" => rgb(0xf59e0b),
        "PET" | "POLYESTER" => rgb(0x22d3ee),
        "SILK" | "MULBERRY" => rgb(0xfde68a),
        "COTTON" | "MODAL" => rgb(0xf1f5f9),
        "WOOL" => rgb(0xfca5a5),
        _ => rgb(0x818cf8),
    }
}

fn yarn_cross_section_summary(spec: &IndustrialSpec) -> String {
    let Some(first) = spec.components.first() else {
        return "—".into();
    };
    if spec.covering == Covering::Plain {
        return format!(
            "单组 {:.2} D · {}F · {:.2} DPF\n{}",
            first.denier(), first.filaments, first.dpf(), first.material
        );
    }
    let Some(bundle) = Bundle::from_spec(spec) else {
        return format!("未提供 {:?} 包覆工艺；无包覆成纱估算", spec.covering);
    };

    let process = match (spec.covering, bundle.layers.as_slice()) {
        (Covering::SCY, [layer]) => format!("1× 螺距估算 {:.3} mm", layer.pitch(1.0)),
        (Covering::DCY, [inner, outer]) => format!(
            "1× 内 / 外螺距估算 {:.3} / {:.3} mm",
            inner.pitch(1.0), outer.pitch(1.0)
        ),
        (Covering::ACY, [layer]) => format!("网络点（输入）{}/m", layer.nips_per_m),
        _ => return "包覆工艺不可用".into(),
    };
    let outer_count = spec.components.last().map_or(0, |y| y.filaments);
    format!(
        "成纱估算 {:.2} D\n{process}\n外层单丝 {outer_count}F · {} 层",
        bundle.finished_denier(), bundle.layers.len()
    )
}

/// Live Canvas drawing of the yarn cross-section (core + packed cover filament rings).
pub(super) fn yarn_cross_section_canvas(ctx: StudioCtx) -> impl IntoElement {
    let d = ctx.industrial_draft;
    let r_fallback = ctx.recipe;

    view()
        .flex_row()
        .items_center()
        .gap(px(10.0))
        .p(px(8.0))
        .rounded(px(9.0))
        .bg(bg_card())
        .border(px(1.0))
        .border_color(border_subtle())
        .child(
            canvas(move || {
                let spec = d.get().parse().unwrap_or_else(|_| r_fallback.get().industrial);
                let size = 104.0f32;
                let cx = size * 0.5;
                let cy = size * 0.5;
                let max_draw_r = 40.0f32;

                let mut p = Painter::new()
                    .fill_color(rgb(0x13161d))
                    .fill_rect(px(0.0), px(0.0), px(size), px(size))
                    // Subtle crosshair & reference circle.
                    .stroke_color(rgba(0x47556966))
                    .line_width(px(1.0))
                    .begin_path()
                    .move_to(px(cx), px(6.0))
                    .line_to(px(cx), px(size - 6.0))
                    .move_to(px(6.0), px(cy))
                    .line_to(px(size - 6.0), px(cy))
                    .stroke()
                    .begin_path()
                    .arc(px(cx), px(cy), px(max_draw_r), radians(0.0), radians(TAU))
                    .stroke();

                if let Some(bundle) = Bundle::from_spec(&spec) {
                    let mut env_r = bundle.core_radius;
                    for layer in &bundle.layers {
                        for f in &layer.fibers {
                            env_r = env_r.max(f.radius() + layer.filament_radius);
                        }
                    }
                    let scale = if env_r > 1e-6 {
                        max_draw_r / env_r as f32
                    } else {
                        1.0
                    };
                    // Core filament.
                    let core_col = polymer_color(&spec.components[0].material);
                    let cr = (bundle.core_radius as f32 * scale).max(3.5);
                    p = p
                        .fill_color(core_col)
                        .begin_path()
                        .arc(px(cx), px(cy), px(cr), radians(0.0), radians(TAU))
                        .fill();

                    // Cover filament layers.
                    for (li, layer) in bundle.layers.iter().enumerate() {
                        let mat = spec
                            .components
                            .get(li + 1)
                            .map(|y| y.material.as_str())
                            .unwrap_or("PA");
                        let col = polymer_color(mat);
                        let fr = (layer.filament_radius as f32 * scale).max(1.5);
                        p = p.fill_color(col);
                        for f in &layer.fibers {
                            let fx = cx + f.y as f32 * scale;
                            let fy = cy + f.z as f32 * scale;
                            p = p
                                .begin_path()
                                .arc(px(fx), px(fy), px(fr), radians(0.0), radians(TAU))
                                .fill();
                        }
                    }
                } else if let Some(y) = spec.components.first() {
                    // Centered plain multifilament bundle.
                    let n = y.filaments.clamp(1, 96) as usize;
                    let col = polymer_color(&y.material);
                    let rings = ((((12.0 * n as f32 - 3.0).sqrt() - 3.0) / 6.0).ceil()).max(0.0);
                    let fr = (max_draw_r / (1.0 + 2.1 * rings)).clamp(2.2, 22.0);
                    p = p.fill_color(col);
                    let mut drawn = 0usize;
                    let mut ring = 0usize;
                    while drawn < n {
                        let cnt = if ring == 0 { 1 } else { (n - drawn).min(6 * ring) };
                        let rr = if ring == 0 { 0.0 } else { 2.1 * fr * ring as f32 };
                        for j in 0..cnt {
                            let a = TAU * j as f32 / cnt as f32;
                            p = p
                                .begin_path()
                                .arc(
                                    px(cx + rr * a.cos()),
                                    px(cy + rr * a.sin()),
                                    px(fr * 0.92),
                                    radians(0.0),
                                    radians(TAU),
                                )
                                .fill();
                        }
                        drawn += cnt;
                        ring += 1;
                    }
                }
                p
            })
            .w(px(104.0))
            .h(px(104.0))
            .rounded(px(7.0)),
        )
        .child(
            view()
                .flex_1()
                .flex_col()
                .gap(px(4.0))
                .child(
                    text(move || {
                        let spec = d.get().parse().unwrap_or_else(|_| r_fallback.get().industrial);
                        let mode = match spec.covering {
                            Covering::Plain => "无包覆 Plain",
                            Covering::SCY => "单包覆 SCY",
                            Covering::DCY => "双包覆 DCY",
                            Covering::ACY => "空气包覆 ACY",
                        };
                        format!("截面模型示意 · {mode}")
                    })
                    .text_size(px(11.0))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(text_primary()),
                )
                .child(
                    text(move || {
                        let spec = d.get().parse().unwrap_or_else(|_| r_fallback.get().industrial);
                        yarn_cross_section_summary(&spec)
                    })
                    .text_size(px(10.0))
                    .text_color(text_secondary()),
                )
                .child(
                    text("● 琥珀 PU · 紫蓝 PA · 青 PET · 金 Silk · 白 Cotton")
                        .text_size(px(9.0))
                        .text_color(text_muted()),
                ),
        )
}

/// Live Canvas plot of biaxial hoop/axial tension vs stretch (1.0×–2.5×).
pub(super) fn tension_curve_canvas(ctx: StudioCtx) -> impl IntoElement {
    let d = ctx.industrial_draft;
    let r_fallback = ctx.recipe;

    view()
        .flex_col()
        .gap(px(5.0))
        .p(px(8.0))
        .rounded(px(9.0))
        .bg(bg_card())
        .border(px(1.0))
        .border_color(border_subtle())
        .child(
            view()
                .flex_row()
                .items_center()
                .justify_between()
                .child(
                    text("双向张力-拉伸曲线 (1.0×–2.5×)")
                        .text_size(px(11.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(text_primary()),
                )
                .child(
                    text("— 环向   — 轴向   -- 卸载")
                        .text_size(px(9.5))
                        .text_color(text_muted()),
                ),
        )
        .child(
            canvas(move || {
                let spec = d.get().parse().unwrap_or_else(|_| r_fallback.get().industrial);
                let w = 356.0f32;
                let h = 116.0f32;
                let pad_l = 12.0f32;
                let pad_r = 12.0f32;
                let pad_t = 10.0f32;
                let pad_b = 14.0f32;
                let pw = w - pad_l - pad_r;
                let ph = h - pad_t - pad_b;

                let mut p = Painter::new()
                    .fill_color(rgb(0x13161d))
                    .fill_rect(px(0.0), px(0.0), px(w), px(h))
                    .stroke_color(rgba(0x33415599))
                    .line_width(px(1.0));

                // Grid lines.
                for i in 0..=4 {
                    let y = pad_t + ph * (i as f32 / 4.0);
                    p = p.begin_path().move_to(px(pad_l), px(y)).line_to(px(w - pad_r), px(y)).stroke();
                }
                for i in 0..=3 {
                    let x = pad_l + pw * (i as f32 / 3.0);
                    p = p.begin_path().move_to(px(x), px(pad_t)).line_to(px(x), px(h - pad_b)).stroke();
                }

                // 1.5x reference marker.
                let ref_x = pad_l + pw * ((1.5 - 1.0) / 1.5);
                p = p
                    .stroke_color(rgba(0xeab30888))
                    .line_dash(&[px(3.0), px(3.0)])
                    .begin_path()
                    .move_to(px(ref_x), px(pad_t))
                    .line_to(px(ref_x), px(h - pad_b))
                    .stroke()
                    .line_dash(&[]);

                if let Some(profile) = spec.effective_tension_profile()
                    && let Some(table) = profile.table()
                {
                    let samples = 32usize;
                    let mut max_load = 10.0f32;
                    let mut hoop = Vec::with_capacity(samples + 1);
                    let mut axial = Vec::with_capacity(samples + 1);
                    for i in 0..=samples {
                        let s = 1.0 + 1.5 * (i as f32 / samples as f32);
                        let [hl, al] = table.loads([s; 2]);
                        max_load = max_load.max(hl).max(al);
                        hoop.push((s, hl));
                        axial.push((s, al));
                    }
                    let map_pt = |(s, l): (f32, f32)| -> (f32, f32) {
                        let x = pad_l + pw * ((s - 1.0) / 1.5);
                        let y = pad_t + ph * (1.0 - (l / max_load).clamp(0.0, 1.0));
                        (x, y)
                    };

                    // Hoop curve (accent purple).
                    p = p.stroke_color(rgb(0x7c6cf0)).line_width(px(2.0)).begin_path();
                    for (i, pt) in hoop.iter().enumerate() {
                        let (x, y) = map_pt(*pt);
                        p = if i == 0 {
                            p.move_to(px(x), px(y))
                        } else {
                            p.line_to(px(x), px(y))
                        };
                    }
                    p = p.stroke();

                    // Axial curve (teal).
                    p = p.stroke_color(rgb(0x38bdf8)).line_width(px(2.0)).begin_path();
                    for (i, pt) in axial.iter().enumerate() {
                        let (x, y) = map_pt(*pt);
                        p = if i == 0 {
                            p.move_to(px(x), px(y))
                        } else {
                            p.line_to(px(x), px(y))
                        };
                    }
                    p = p.stroke();

                    // Unloading dashed indicator when hysteresis peak > 1.05.
                    let peak = profile.previous_peak[0].max(profile.previous_peak[1]).clamp(1.0, 2.5);
                    if peak > 1.05 {
                        let [hp, _] = table.loads([peak; 2]);
                        let (px0, py0) = map_pt((peak, hp));
                        let (px1, py1) = map_pt((1.0 + (peak - 1.0) * 0.25, 0.0));
                        p = p
                            .stroke_color(rgba(0xc4b5fdcc))
                            .line_width(px(1.2))
                            .line_dash(&[px(4.0), px(3.0)])
                            .begin_path()
                            .move_to(px(px0), px(py0))
                            .line_to(px(px1), px(py1))
                            .stroke()
                            .line_dash(&[]);
                    }
                }
                p
            })
            .w_full()
            .h(px(116.0))
            .rounded(px(6.0)),
        )
        .child(
            text(move || {
                let spec = d.get().parse().unwrap_or_else(|_| r_fallback.get().industrial);
                if let Some(table) = spec.effective_tension_profile().and_then(|t| t.table()) {
                    let [a, b] = table.loads([1.5; 2]);
                    let scale = spec.mechanical_stiffness_scale();
                    format!("1.5× 载荷：环向 {a:.1} N/m · 轴向 {b:.1} N/m · 刚度系数 {scale:.2}×")
                } else {
                    "当前未启用张力本构（开启静态接触载入标称本构）".into()
                }
            })
            .text_size(px(10.0))
            .text_color(text_secondary()),
        )
}
