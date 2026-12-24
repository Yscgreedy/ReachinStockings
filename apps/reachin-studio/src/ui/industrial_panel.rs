use super::*;
use crate::industrial::{CYLINDER_PRESETS, FIELDS, MATERIAL_PRESETS, NEEDLE_PRESETS};
use reachin_core::industrial::{Covering, IndustrialSpec, Source, Unit};

fn fmt_step(value: f64, decimals: usize) -> String {
    if decimals == 0 {
        format!("{:.0}", value.round())
    } else {
        let s = format!("{value:.decimals$}");
        s.trim_end_matches('0').trim_end_matches('.').to_owned()
    }
}

fn snap(value: f32, step: f32) -> f32 {
    if step <= 0.0 {
        value
    } else {
        (value / step).round() * step
    }
}

fn step_decimals(step: f32) -> usize {
    if step >= 1.0 {
        0
    } else if step >= 0.1 {
        1
    } else if step >= 0.01 {
        2
    } else if step >= 0.001 {
        3
    } else {
        4
    }
}

fn draft_slider(
    draft: Signal<Draft>,
    label: &'static str,
    min: f32,
    max: f32,
    step: f32,
    access: impl Fn(&mut Draft) -> &mut String + Copy + 'static,
    format_val: impl Fn(f32) -> String + 'static,
) -> impl IntoElement {
    let decimals = step_decimals(step);
    studio_slider(
        label,
        min,
        max,
        move || {
            let mut d = draft.get();
            access(&mut d)
                .trim()
                .parse::<f32>()
                .ok()
                .filter(|v| v.is_finite())
                .unwrap_or(min)
        },
        format_val,
        move |v| {
            let q = snap(v, step).clamp(min, max);
            let mut d = draft.get();
            *access(&mut d) = fmt_step(f64::from(q), decimals);
            draft.set(d);
        },
    )
}

fn density_per_cm_slider(
    draft: Signal<Draft>,
    label: &'static str,
    min: f32,
    max: f32,
    access: impl Fn(&mut Draft) -> &mut String + Copy + 'static,
) -> impl IntoElement {
    studio_slider(
        label,
        min,
        max,
        move || {
            let mut d = draft.get();
            access(&mut d)
                .trim()
                .parse::<f32>()
                .ok()
                .filter(|v| v.is_finite())
                .unwrap_or(min)
        },
        |v| {
            if v < 3.0 {
                format!("{v:.2} /cm")
            } else {
                format!("{v:.1} /cm")
            }
        },
        move |v| {
            let step = if v < 3.0 { 0.05 } else { 0.5 };
            let decimals = if v < 3.0 { 2 } else { 1 };
            let q = snap(v, step).clamp(min, max);
            let mut d = draft.get();
            *access(&mut d) = fmt_step(f64::from(q), decimals);
            draft.set(d);
        },
    )
}

fn component_row(d: Signal<Draft>, i: usize) -> impl IntoElement {
    let mut materials = segmented_well().w_full();
    for (mat, _) in MATERIAL_PRESETS {
        materials = materials.child(seg_item(
            mat,
            move || d.get().yarns[i].material == mat,
            move || {
                let mut draft = d.get();
                draft.set_component_material(i, mat);
                d.set(draft);
            },
        ));
    }

    let mut units = segmented_well();
    for (label, unit) in [("D", Unit::D), ("dtex", Unit::Dtex)] {
        units = units.child(seg_item(
            label,
            move || d.get().yarns[i].unit == unit,
            move || {
                let mut draft = d.get();
                draft.yarns[i].switch_unit(unit);
                d.set(draft);
            },
        ));
    }

    view()
        .flex_col()
        .gap(px(5.0))
        .child(card_title(["主纱 / 芯丝", "外包丝 1", "外包丝 2"][i]))
        .child(materials)
        .child(when(
            move || {
                let draft = d.get();
                let mat = draft.yarns[i].material.as_str();
                !mat.is_empty() && !MATERIAL_PRESETS.iter().any(|(preset, _)| *preset == mat)
            },
            move || {
                text(move || format!("自定义材料：{}", d.get().yarns[i].material))
                    .text_color(text_muted())
                    .text_size(px(10.5))
            },
        ))
        .child(units)
        .child(studio_slider(
            "线密度",
            5.0,
            120.0,
            move || {
                d.get().yarns[i]
                    .density
                    .trim()
                    .parse::<f32>()
                    .ok()
                    .filter(|v| v.is_finite())
                    .unwrap_or(5.0)
            },
            move |v| match d.get().yarns[i].unit {
                Unit::D => format!("{v:.0} D"),
                Unit::Dtex => format!("{v:.0} dtex"),
            },
            move |v| {
                let q = f64::from(snap(v, 1.0).clamp(5.0, 120.0));
                let mut draft = d.get();
                draft.yarns[i].set_density_value(q);
                d.set(draft);
            },
        ))
        .child(draft_slider(
            d,
            "单丝数 F",
            1.0,
            96.0,
            1.0,
            move |s| &mut s.yarns[i].filaments,
            |v| format!("{:.0}F", v.round()),
        ))
        .child(
            text(move || {
                d.get()
                    .parse()
                    .ok()
                    .and_then(|s| s.components.get(i).map(|y| y.summary()))
                    .unwrap_or_default()
            })
            .text_color(text_secondary())
            .text_size(px(11.0)),
        )
}

fn apply_footer(ctx: StudioCtx) -> impl IntoElement {
    let d = ctx.industrial_draft;
    let r = ctx.recipe;
    view()
        .flex_col()
        .gap(px(6.0))
        .child(
            text(move || {
                let recipe = r.get();
                let draft = d.get();
                if draft == Draft::new(&recipe.industrial) {
                    let provenance = match recipe.industrial.fabric_source {
                        Source::Nominal => "标称规格 · 未标定",
                        Source::Measured => "松弛态数据标为实测",
                    };
                    format!("已应用 · {provenance}")
                } else {
                    match draft.parse() {
                        Ok(_) => "草稿待应用".to_owned(),
                        Err(e) => e,
                    }
                }
            })
            .text_color(text_secondary())
            .text_size(px(11.0)),
        )
        .child(
            view()
                .flex_row()
                .gap(px(6.0))
                .child(action_button(
                    "应用",
                    move || {
                        let draft = d.get();
                        draft != Draft::new(&r.get().industrial) && draft.parse().is_ok()
                    },
                    move || {
                        if let Ok(spec) = d.get().parse() {
                            ctx.mutate(|rc| rc.industrial = spec.clone());
                            d.set(Draft::new(&spec));
                        }
                    },
                ))
                .child(action_button(
                    "撤销草稿",
                    || false,
                    move || d.set(Draft::new(&r.get().industrial)),
                )),
        )
}

/// Primary Card 2: Yarn & Fabric Structure (covering, components, relaxed dimensions/densities).
pub(super) fn build_structure_card(ctx: StudioCtx) -> impl IntoElement {
    let d = ctx.industrial_draft;
    let mut covers = segmented_well().w_full();
    for (label, kind) in [
        ("无包覆", Covering::Plain),
        ("SCY", Covering::SCY),
        ("DCY", Covering::DCY),
        ("ACY", Covering::ACY),
    ] {
        covers = covers.child(seg_item(
            label,
            move || d.get().covering == kind,
            move || {
                let mut next = d.get();
                next.set_covering(kind);
                d.set(next);
            },
        ));
    }
    let mut source = segmented_well().w_full();
    for (label, kind) in [("标称", Source::Nominal), ("实测", Source::Measured)] {
        source = source.child(seg_item(
            label,
            move || d.get().source == kind,
            move || {
                let mut next = d.get();
                next.source = kind;
                d.set(next);
            },
        ));
    }

    let mut body = card()
        .child(card_title("纱线与织物结构"))
        .child(covers);

    for i in 0..3 {
        body = body.child(when(
            move || d.get().covering.count() > i,
            move || component_row(d, i),
        ));
    }

    body = body
        .child(when(
            move || d.get().covering == Covering::SCY,
            move || {
                switch_row(
                    "模拟单包覆纱",
                    move || d.get().scy_enabled,
                    move || {
                        let mut draft = d.get();
                        draft.scy_enabled = !draft.scy_enabled;
                        d.set(draft);
                    },
                )
            },
        ))
        .child(when(
            move || d.get().covering == Covering::SCY && d.get().scy_enabled,
            move || {
                use reachin_core::covered::{Bundle, Hand};
                let mut hands = segmented_well().w_full();
                for (label, hand) in [("S 捻", Hand::S), ("Z 捻", Hand::Z)] {
                    hands = hands.child(seg_item(
                        label,
                        move || d.get().hand == hand,
                        move || {
                            let mut draft = d.get();
                            draft.hand = hand;
                            d.set(draft);
                        },
                    ));
                }
                view()
                    .flex_col()
                    .gap(px(6.0))
                    .child(draft_slider(
                        d,
                        "芯丝预牵伸倍数",
                        1.0,
                        5.0,
                        0.1,
                        |s| &mut s.winding[0],
                        |v| format!("{v:.1}×"),
                    ))
                    .child(draft_slider(
                        d,
                        "包覆圈数 / m",
                        200.0,
                        3500.0,
                        50.0,
                        |s| &mut s.winding[1],
                        |v| format!("{v:.0} /m"),
                    ))
                    .child(hands)
                    .child(openpbr_row("成纱估算 / 螺距", move || {
                        d.get()
                            .parse()
                            .ok()
                            .and_then(|s| Bundle::from_spec(&s))
                            .map(|b| format!("{:.2} D · {:.3} mm", b.finished_denier(), b.pitch(1.)))
                            .unwrap_or_else(|| "—".into())
                    }))
            },
        ))
        .child(when(
            move || d.get().covering == Covering::DCY,
            move || {
                switch_row(
                    "模拟双包覆纱",
                    move || d.get().dcy_enabled,
                    move || {
                        let mut draft = d.get();
                        draft.dcy_enabled = !draft.dcy_enabled;
                        d.set(draft);
                    },
                )
            },
        ))
        .child(when(
            move || d.get().covering == Covering::DCY && d.get().dcy_enabled,
            move || {
                use reachin_core::covered::{Bundle, Hand};
                let mut panel = view()
                    .flex_col()
                    .gap(px(6.0))
                    .child(draft_slider(
                        d,
                        "芯丝预牵伸倍数",
                        1.0,
                        5.0,
                        0.1,
                        |s| &mut s.dcy_fields[0],
                        |v| format!("{v:.1}×"),
                    ))
                    .child(draft_slider(
                        d,
                        "内层圈数 / m",
                        200.0,
                        3500.0,
                        50.0,
                        |s| &mut s.dcy_fields[1],
                        |v| format!("{v:.0} /m"),
                    ))
                    .child(draft_slider(
                        d,
                        "外层圈数 / m",
                        200.0,
                        3500.0,
                        50.0,
                        |s| &mut s.dcy_fields[2],
                        |v| format!("{v:.0} /m"),
                    ));
                for (idx, title) in [(0, "内层捻向"), (1, "外层捻向")] {
                    let mut hands = segmented_well().w_full();
                    for (label, hand) in [("S 捻", Hand::S), ("Z 捻", Hand::Z)] {
                        hands = hands.child(seg_item(
                            label,
                            move || d.get().dcy_hands[idx] == hand,
                            move || {
                                let mut draft = d.get();
                                draft.dcy_hands[idx] = hand;
                                d.set(draft);
                            },
                        ));
                    }
                    panel = panel.child(subtle_label(title)).child(hands);
                }
                panel.child(openpbr_row("成纱估算 / 内层螺距", move || {
                    d.get()
                        .parse()
                        .ok()
                        .and_then(|s| Bundle::from_spec(&s))
                        .map(|b| format!("{:.2} D · {:.3} mm", b.finished_denier(), b.pitch(1.)))
                        .unwrap_or_else(|| "—".into())
                }))
            },
        ))
        .child(when(
            move || d.get().covering == Covering::ACY,
            move || {
                switch_row(
                    "模拟空气包覆纱",
                    move || d.get().acy_enabled,
                    move || {
                        let mut draft = d.get();
                        draft.acy_enabled = !draft.acy_enabled;
                        d.set(draft);
                    },
                )
            },
        ))
        .child(when(
            move || d.get().covering == Covering::ACY && d.get().acy_enabled,
            move || {
                use reachin_core::covered::Bundle;
                view()
                    .flex_col()
                    .gap(px(6.0))
                    .child(draft_slider(
                        d,
                        "芯丝预牵伸倍数",
                        1.0,
                        5.0,
                        0.1,
                        |s| &mut s.acy_fields[0],
                        |v| format!("{v:.1}×"),
                    ))
                    .child(draft_slider(
                        d,
                        "网络点 / m",
                        20.0,
                        300.0,
                        5.0,
                        |s| &mut s.acy_fields[1],
                        |v| format!("{v:.0} /m"),
                    ))
                    .child(draft_slider(
                        d,
                        "缠结系数",
                        0.05,
                        1.0,
                        0.05,
                        |s| &mut s.acy_fields[2],
                        |v| format!("{v:.2}"),
                    ))
                    .child(openpbr_row("成纱估算 / 网络节距", move || {
                        d.get()
                            .parse()
                            .ok()
                            .and_then(|s| Bundle::from_spec(&s))
                            .map(|b| format!("{:.2} D · {:.3} mm", b.finished_denier(), b.pitch(1.)))
                            .unwrap_or_else(|| "—".into())
                    }))
            },
        ))
        .child(card_title("松弛态织物"))
        .child(source)
        .child(draft_slider(
            d,
            FIELDS[0],
            100.0,
            360.0,
            5.0,
            |s| &mut s.fabric[0],
            |v| format!("{v:.0} mm"),
        ))
        .child(draft_slider(
            d,
            FIELDS[1],
            300.0,
            1000.0,
            10.0,
            |s| &mut s.fabric[1],
            |v| format!("{v:.0} mm"),
        ))
        .child(density_per_cm_slider(d, FIELDS[2], 0.5, 40.0, |s| {
            &mut s.fabric[2]
        }))
        .child(density_per_cm_slider(d, FIELDS[3], 0.3, 60.0, |s| {
            &mut s.fabric[3]
        }))
        .child(draft_slider(
            d,
            FIELDS[4],
            0.8,
            20.0,
            0.1,
            |s| &mut s.fabric[4],
            |v| format!("{v:.1} mm"),
        ));

    body.child(action_button(
        "填入示例 · 仅草稿",
        || false,
        move || {
            let mut sample =
                IndustrialSpec::parse(include_str!("../../../../docs/industrial-v1.json"))
                    .expect("bundled example");
            sample.tension = Some(reachin_core::tension::default_nominal_profile());
            d.set(Draft::new(&sample));
        },
    ))
    .child(apply_footer(ctx))
}

/// Primary Card 4: Mechanics, Static Contact & Local Dynamics.
pub(super) fn build_mechanics_card(ctx: StudioCtx) -> impl IntoElement {
    let d = ctx.industrial_draft;
    let dyn_shared = ctx.shared.clone();
    let dyn_waker = ctx.waker.clone();
    let mut region_seg = segmented_well().w_full();
    for (label, region) in [
        ("膝部", reachin_core::dynamics::DynamicRegion::Knee),
        ("脚踝", reachin_core::dynamics::DynamicRegion::Ankle),
    ] {
        region_seg = region_seg.child(seg_item(
            label,
            move || d.get().dynamics.region == region,
            move || {
                let mut draft = d.get();
                draft.dynamics.region = region;
                d.set(draft);
            },
        ));
    }
    let play_shared = dyn_shared.clone();
    let play_waker = dyn_waker.clone();
    let pause_shared = dyn_shared.clone();
    let pause_waker = dyn_waker.clone();
    let reset_shared = dyn_shared.clone();
    let reset_waker = dyn_waker.clone();

    card()
        .child(card_title("力学接触与动态"))
        .child(switch_row(
            "静态接触求解",
            move || d.get().profile.as_ref().is_some_and(|t| t.contact),
            move || {
                let mut draft = d.get();
                if let Some(t) = &mut draft.profile {
                    t.contact = !t.contact;
                }
                d.set(draft);
            },
        ))
        .child(openpbr_row("双向 1.5 倍 · 环 / 轴", move || {
            d.get()
                .parse()
                .ok()
                .and_then(|s| s.tension?.table())
                .map(|t| {
                    let [a, b] = t.loads([1.5; 2]);
                    format!("{a:.1} / {b:.1} N/m")
                })
                .unwrap_or_else(|| "—".into())
        }))
        .child(subtle_label("双向张力本构始终启用；修改参数后在下方点击应用"))
        .child(switch_row(
            "局部动态仿真 (XPBD)",
            move || d.get().dynamics.enabled,
            move || {
                let mut draft = d.get();
                draft.dynamics.enabled = !draft.dynamics.enabled;
                d.set(draft);
            },
        ))
        .child(when(
            move || d.get().dynamics.enabled,
            move || {
                let p_s = play_shared.clone();
                let p_w = play_waker.clone();
                let pa_s = pause_shared.clone();
                let pa_w = pause_waker.clone();
                let r_s = reset_shared.clone();
                let r_w = reset_waker.clone();
                view()
                    .flex_col()
                    .gap(px(5.0))
                    .child(region_seg.clone())
                    .child(draft_slider(
                        d,
                        "摩擦系数 μ",
                        0.0,
                        1.5,
                        0.05,
                        |s| &mut s.dynamics_fields[0],
                        |v| format!("{v:.2}"),
                    ))
                    .child(draft_slider(
                        d,
                        "弯曲刚度",
                        0.0,
                        0.01,
                        0.0001,
                        |s| &mut s.dynamics_fields[1],
                        |v| format!("{v:.4}"),
                    ))
                    .child(draft_slider(
                        d,
                        "数值阻尼",
                        0.0,
                        0.5,
                        0.01,
                        |s| &mut s.dynamics_fields[2],
                        |v| format!("{v:.2}"),
                    ))
                    .child(switch_row(
                        "材料迟滞",
                        move || d.get().dynamics.hysteresis,
                        move || {
                            let mut draft = d.get();
                            draft.dynamics.hysteresis = !draft.dynamics.hysteresis;
                            d.set(draft);
                        },
                    ))
                    .child(
                        view()
                            .flex_row()
                            .gap(px(6.0))
                            .child(action_button(
                                "播放序列",
                                || true,
                                move || {
                                    p_s.lock()
                                        .unwrap_or_else(|e| e.into_inner())
                                        .play_dynamic_sequence();
                                    p_w.wake();
                                },
                            ))
                            .child(action_button(
                                "暂停 / 继续",
                                || false,
                                move || {
                                    pa_s.lock()
                                        .unwrap_or_else(|e| e.into_inner())
                                        .toggle_dynamic_pause();
                                    pa_w.wake();
                                },
                            ))
                            .child(action_button(
                                "重置",
                                || false,
                                move || {
                                    r_s.lock()
                                        .unwrap_or_else(|e| e.into_inner())
                                        .reset_dynamic_simulation();
                                    r_w.wake();
                                },
                            )),
                    )
                    .child(subtle_label("仅实时局部预览 · 关闭可恢复静态预览与导出"))
            },
        ))
        .child(apply_footer(ctx))
}

/// Advanced Card 6 section: Tension constitutive parameters, covering engineering constants & machine metadata.
pub(super) fn build_advanced_section(ctx: StudioCtx) -> impl IntoElement {
    let d = ctx.industrial_draft;

    let mut needles = segmented_well().w_full();
    for preset in NEEDLE_PRESETS {
        let label = match preset {
            None => "无",
            Some(200) => "200",
            Some(320) => "320",
            Some(400) => "400",
            Some(480) => "480",
            Some(_) => "其他",
        };
        needles = needles.child(seg_item(
            label,
            move || {
                let text = d.get().fabric[5].trim().to_owned();
                match preset {
                    None => text.is_empty(),
                    Some(n) => text.parse::<u32>().ok() == Some(n),
                }
            },
            move || {
                let mut draft = d.get();
                draft.fabric[5] = preset.map(|n| n.to_string()).unwrap_or_default();
                d.set(draft);
            },
        ));
    }

    let mut cylinders = segmented_well().w_full();
    for preset in CYLINDER_PRESETS {
        let label = match preset {
            None => "无",
            Some(x) if (x - 3.5).abs() < 1e-6 => "3.5\"",
            Some(x) if (x - 3.75).abs() < 1e-6 => "3.75\"",
            Some(x) if (x - 4.0).abs() < 1e-6 => "4\"",
            Some(x) if (x - 4.5).abs() < 1e-6 => "4.5\"",
            Some(_) => "其他",
        };
        cylinders = cylinders.child(seg_item(
            label,
            move || {
                let text = d.get().fabric[6].trim().to_owned();
                match preset {
                    None => text.is_empty(),
                    Some(target) => text
                        .parse::<f64>()
                        .ok()
                        .is_some_and(|v| (v - target).abs() < 1e-6),
                }
            },
            move || {
                let mut draft = d.get();
                draft.fabric[6] = preset.map(|n| fmt_step(n, 2)).unwrap_or_default();
                d.set(draft);
            },
        ));
    }

    view()
        .flex_col()
        .gap(px(5.0))
        .child(card_title("张力本构参数"))
        .child(draft_slider(
            d,
            "环向刚度倍率",
            0.1,
            5.0,
            0.05,
            |s| &mut s.response[0],
            |v| format!("{v:.2}×"),
        ))
        .child(draft_slider(
            d,
            "轴向刚度倍率",
            0.1,
            5.0,
            0.05,
            |s| &mut s.response[1],
            |v| format!("{v:.2}×"),
        ))
        .child(draft_slider(
            d,
            "环向历史峰值",
            1.0,
            3.0,
            0.05,
            |s| &mut s.response[2],
            |v| format!("{v:.2}×"),
        ))
        .child(draft_slider(
            d,
            "轴向历史峰值",
            1.0,
            3.0,
            0.05,
            |s| &mut s.response[3],
            |v| format!("{v:.2}×"),
        ))
        .child(draft_slider(
            d,
            "耦合 N/m",
            0.0,
            50.0,
            0.5,
            |s| &mut s.response[4],
            |v| format!("{v:.1} N/m"),
        ))
        .child(draft_slider(
            d,
            "半响应张力 N/m",
            1.0,
            120.0,
            1.0,
            |s| &mut s.response[5],
            |v| format!("{v:.0} N/m"),
        ))
        .child(draft_slider(
            d,
            "剪切刚度 N/m",
            0.0,
            50.0,
            0.5,
            |s| &mut s.response[6],
            |v| format!("{v:.1} N/m"),
        ))
        .child(draft_slider(
            d,
            "泊松比",
            0.0,
            0.95,
            0.01,
            |s| &mut s.response[7],
            |v| format!("{v:.2}"),
        ))
        .child(when(
            move || {
                let draft = d.get();
                (draft.covering == Covering::SCY && draft.scy_enabled)
                    || (draft.covering == Covering::DCY && draft.dcy_enabled)
                    || (draft.covering == Covering::ACY && draft.acy_enabled)
            },
            move || {
                view()
                    .flex_col()
                    .gap(px(5.0))
                    .child(card_title("包覆工艺工程常数"))
                    .child(when(
                        move || d.get().covering == Covering::SCY && d.get().scy_enabled,
                        move || {
                            view()
                                .flex_col()
                                .gap(px(5.0))
                                .child(draft_slider(
                                    d,
                                    "参考长度 mm",
                                    2.0,
                                    50.0,
                                    1.0,
                                    |s| &mut s.winding[2],
                                    |v| format!("{v:.0} mm"),
                                ))
                                .child(draft_slider(
                                    d,
                                    "芯丝密度 kg/m³",
                                    900.0,
                                    1600.0,
                                    10.0,
                                    |s| &mut s.winding[3],
                                    |v| format!("{v:.0} kg/m³"),
                                ))
                                .child(draft_slider(
                                    d,
                                    "外包丝密度 kg/m³",
                                    900.0,
                                    1600.0,
                                    10.0,
                                    |s| &mut s.winding[4],
                                    |v| format!("{v:.0} kg/m³"),
                                ))
                        },
                    ))
                    .child(when(
                        move || d.get().covering == Covering::DCY && d.get().dcy_enabled,
                        move || {
                            view()
                                .flex_col()
                                .gap(px(5.0))
                                .child(draft_slider(
                                    d,
                                    "参考长度 mm",
                                    2.0,
                                    50.0,
                                    1.0,
                                    |s| &mut s.dcy_fields[3],
                                    |v| format!("{v:.0} mm"),
                                ))
                                .child(draft_slider(
                                    d,
                                    "芯丝密度 kg/m³",
                                    900.0,
                                    1600.0,
                                    10.0,
                                    |s| &mut s.dcy_fields[4],
                                    |v| format!("{v:.0} kg/m³"),
                                ))
                                .child(draft_slider(
                                    d,
                                    "内包丝密度 kg/m³",
                                    900.0,
                                    1600.0,
                                    10.0,
                                    |s| &mut s.dcy_fields[5],
                                    |v| format!("{v:.0} kg/m³"),
                                ))
                                .child(draft_slider(
                                    d,
                                    "外包丝密度 kg/m³",
                                    900.0,
                                    1600.0,
                                    10.0,
                                    |s| &mut s.dcy_fields[6],
                                    |v| format!("{v:.0} kg/m³"),
                                ))
                        },
                    ))
                    .child(when(
                        move || d.get().covering == Covering::ACY && d.get().acy_enabled,
                        move || {
                            view()
                                .flex_col()
                                .gap(px(5.0))
                                .child(draft_slider(
                                    d,
                                    "参考长度 mm",
                                    2.0,
                                    50.0,
                                    1.0,
                                    |s| &mut s.acy_fields[3],
                                    |v| format!("{v:.0} mm"),
                                ))
                                .child(draft_slider(
                                    d,
                                    "芯丝密度 kg/m³",
                                    900.0,
                                    1600.0,
                                    10.0,
                                    |s| &mut s.acy_fields[4],
                                    |v| format!("{v:.0} kg/m³"),
                                ))
                                .child(draft_slider(
                                    d,
                                    "外包丝密度 kg/m³",
                                    900.0,
                                    1600.0,
                                    10.0,
                                    |s| &mut s.acy_fields[5],
                                    |v| format!("{v:.0} kg/m³"),
                                ))
                        },
                    ))
            },
        ))
        .child(card_title("针织机元数据"))
        .child(subtle_label("总针数"))
        .child(needles)
        .child(subtle_label("针筒直径 in"))
        .child(cylinders)
        .child(openpbr_row("推导机号", move || {
            d.get()
                .parse()
                .ok()
                .and_then(|s| s.machine_gauge())
                .map(|g| format!("{g:.2} 针/in"))
                .unwrap_or_else(|| "—".into())
        }))
        .child(apply_footer(ctx))
}
