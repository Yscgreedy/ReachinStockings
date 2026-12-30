//! Reusable Studio UI widgets for compact industrial editing and live Canvas charts.

use std::f32::consts::TAU;
use std::rc::Rc;

use nsh_core::element::input;
use nsh_core::prelude::*;

use crate::controller::charts::{
    MetricKpiSnapshot, tension_curve_data, yarn_cross_section_data, yarn_cross_section_summary,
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
            move || MetricKpiSnapshot::from_recipe(&r1.get()).finished_denier_label,
            "成纱旦数模型估算，不应用光学等效 D 的 5–180 限幅；缺少包覆工艺时无成纱估算",
        ))
        .child(kpi_pill(
            "DPF",
            move || MetricKpiSnapshot::from_recipe(&r2.get()).outer_dpf_label,
            "外层单丝纤度（Denier Per Filament），越小越细腻柔和，越大越锐利闪亮",
        ))
        .child(kpi_pill(
            "克重",
            move || MetricKpiSnapshot::from_recipe(&r3.get()).areal_density_label,
            "织物面密度 GSM (g/m²)，同时驱动 VBD 动态布料的节点质量与弯曲刚度",
        ))
        .child(kpi_pill(
            "紧度 K",
            move || MetricKpiSnapshot::from_recipe(&r4.get()).cover_factor_label,
            "针织紧度因子 K = √D / 线圈长度(mm)",
        ))
        .child(kpi_pill(
            "IOR",
            move || MetricKpiSnapshot::from_recipe(&r5.get()).specular_ior_label,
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
                let data = yarn_cross_section_data(&spec);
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

                for c in &data.circles {
                    let min_r = if data.is_covered_bundle {
                        if c.layer_index == 0 { 3.5 } else { 1.5 }
                    } else {
                        0.0
                    };
                    let r_px = (c.r_norm * max_draw_r).max(min_r);
                    p = p
                        .fill_color(polymer_color(&c.material))
                        .begin_path()
                        .arc(
                            px(cx + c.x_norm * max_draw_r),
                            px(cy + c.y_norm * max_draw_r),
                            px(r_px),
                            radians(0.0),
                            radians(TAU),
                        )
                        .fill();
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
                        format!("截面模型示意 · {}", yarn_cross_section_data(&spec).mode_label)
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
                let data = tension_curve_data(&spec);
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

                if data.enabled {
                    let map_pt = |s: f32, l: f32| -> (f32, f32) {
                        let x = pad_l + pw * ((s - 1.0) / 1.5);
                        let y = pad_t + ph * (1.0 - (l / data.max_load_n_m).clamp(0.0, 1.0));
                        (x, y)
                    };

                    // Hoop curve (accent purple).
                    p = p.stroke_color(rgb(0x7c6cf0)).line_width(px(2.0)).begin_path();
                    for (i, (&s, &l)) in data.stretches.iter().zip(&data.hoop_loads_n_m).enumerate() {
                        let (x, y) = map_pt(s, l);
                        p = if i == 0 {
                            p.move_to(px(x), px(y))
                        } else {
                            p.line_to(px(x), px(y))
                        };
                    }
                    p = p.stroke();

                    // Axial curve (teal).
                    p = p.stroke_color(rgb(0x38bdf8)).line_width(px(2.0)).begin_path();
                    for (i, (&s, &l)) in data.stretches.iter().zip(&data.axial_loads_n_m).enumerate() {
                        let (x, y) = map_pt(s, l);
                        p = if i == 0 {
                            p.move_to(px(x), px(y))
                        } else {
                            p.line_to(px(x), px(y))
                        };
                    }
                    p = p.stroke();

                    // Unloading dashed indicator when hysteresis peak > 1.05.
                    if let Some([[s0, l0], [s1, l1]]) = data.unload_segment {
                        let (px0, py0) = map_pt(s0, l0);
                        let (px1, py1) = map_pt(s1, l1);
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
                tension_curve_data(&spec).summary_text
            })
            .text_size(px(10.0))
            .text_color(text_secondary()),
        )
}
