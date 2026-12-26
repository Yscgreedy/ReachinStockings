use super::components::{
    compact_pair_row, stepper_slider, stepper_slider_with_commit, tension_curve_canvas, tip_box,
    yarn_cross_section_canvas,
};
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

/// Immediately parse and push the current draft into the live `Recipe` & GPU viewport.
/// When `denier_linked` is enabled, `textile.denier` tracks the yarn's estimated finished denier.
pub(super) fn commit_draft(ctx: &StudioCtx, draft: &Draft) {
    if let Ok(spec) = draft.parse() {
        let linked = ctx.denier_linked.get();
        ctx.mutate(|rc| {
            let yarn_changed = rc.industrial.estimated_denier() != spec.estimated_denier();
            rc.industrial = spec.clone();
            if linked && yarn_changed {
                rc.sync_denier_from_industrial();
            }
        });
    }
}

#[allow(clippy::too_many_arguments)]
fn live_slider(
    ctx: StudioCtx,
    label: &'static str,
    tip: &'static str,
    min: f32,
    max: f32,
    step: f32,
    access: impl Fn(&mut Draft) -> &mut String + Copy + 'static,
    format_val: impl Fn(f32) -> String + 'static,
) -> impl IntoElement {
    let d = ctx.industrial_draft;
    let decimals = step_decimals(step);
    stepper_slider(
        label,
        tip,
        min,
        max,
        step,
        move || {
            let mut draft = d.get();
            access(&mut draft)
                .trim()
                .parse::<f32>()
                .ok()
                .filter(|v| v.is_finite())
                .unwrap_or(min)
        },
        format_val,
        move |v| {
            let q = snap(v, step).clamp(min, max);
            let mut draft = d.get();
            *access(&mut draft) = fmt_step(f64::from(q), decimals);
            d.set(draft.clone());
            commit_draft(&ctx, &draft);
        },
    )
}

/// Slider whose changes update live draft readouts while dragging and commit to the
/// contact-mesh solver once released (or immediately on stepper/input commit).
#[allow(clippy::too_many_arguments)]
fn deferred_slider(
    ctx: StudioCtx,
    label: &'static str,
    tip: &'static str,
    min: f32,
    max: f32,
    step: f32,
    access: impl Fn(&mut Draft) -> &mut String + Copy + 'static,
    format_val: impl Fn(f32) -> String + 'static,
) -> impl IntoElement {
    let d = ctx.industrial_draft;
    let commit_ctx = ctx.clone();
    let decimals = step_decimals(step);
    stepper_slider_with_commit(
        label,
        tip,
        min,
        max,
        step,
        move || {
            let mut draft = d.get();
            access(&mut draft)
                .trim()
                .parse::<f32>()
                .ok()
                .filter(|v| v.is_finite())
                .unwrap_or(min)
        },
        format_val,
        move |v| {
            let q = snap(v, step).clamp(min, max);
            let mut draft = d.get();
            *access(&mut draft) = fmt_step(f64::from(q), decimals);
            d.set(draft);
        },
        move || {
            let draft = d.get();
            commit_draft(&commit_ctx, &draft);
        },
    )
}

fn density_per_cm_slider(
    ctx: StudioCtx,
    label: &'static str,
    tip: &'static str,
    min: f32,
    max: f32,
    access: impl Fn(&mut Draft) -> &mut String + Copy + 'static,
) -> impl IntoElement {
    let d = ctx.industrial_draft;
    stepper_slider(
        label,
        tip,
        min,
        max,
        0.5,
        move || {
            let mut draft = d.get();
            access(&mut draft)
                .trim()
                .parse::<f32>()
                .ok()
                .filter(|v| v.is_finite())
                .unwrap_or(min)
        },
        |v| {
            if v < 3.0 {
                format!("{v:.2}")
            } else {
                format!("{v:.1}")
            }
        },
        move |v| {
            let step = if v < 3.0 { 0.05 } else { 0.5 };
            let decimals = if v < 3.0 { 2 } else { 1 };
            let q = snap(v, step).clamp(min, max);
            let mut draft = d.get();
            *access(&mut draft) = fmt_step(f64::from(q), decimals);
            d.set(draft.clone());
            commit_draft(&ctx, &draft);
        },
    )
}

fn polymer_tip(mat: &str) -> &'static str {
    match mat {
        "PU" => "氨纶/弹性芯丝：IOR 1.49，高弹回复力",
        "PA66" => "锦纶 66：IOR 1.54，丝袜基准尼龙",
        "PA6" => "锦纶 6：IOR 1.54，手感较软",
        "PA" => "通用锦纶：IOR 1.54，均衡光泽",
        "PET" => "涤纶：IOR 1.60，更高亮泽与锐利高光",
        "Silk" => "桑蚕丝：IOR 1.56，柔亮强各向异性与丝光",
        "Cotton" => "棉/莫代尔：IOR 1.53，哑光高粗糙度强绒感",
        _ => "",
    }
}

fn component_editor(ctx: StudioCtx, i: usize) -> impl IntoElement {
    let d = ctx.industrial_draft;
    let mut materials_row1 = segmented_well().w_full();
    let mut materials_row2 = segmented_well().w_full();
    for (idx, (mat, _)) in MATERIAL_PRESETS.iter().enumerate() {
        let c_mat = ctx.clone();
        let item = view()
            .flex_1()
            .items_center()
            .justify_center()
            .px(px(4.0))
            .py(px(4.0))
            .rounded(px(5.0))
            .tooltip(tip_box(polymer_tip(mat)))
            .bg(move || {
                if d.get().yarns[i].material == *mat {
                    bg_accent()
                } else {
                    rgba(0x00000000)
                }
            })
            .cursor_pointer()
            .on_press(move |_: &PressEvent| {
                let mut draft = d.get();
                draft.set_component_material(i, mat);
                d.set(draft.clone());
                commit_draft(&c_mat, &draft);
            })
            .child(
                text(*mat)
                    .text_size(px(10.5))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(move || {
                        if d.get().yarns[i].material == *mat {
                            rgb(0xffffff)
                        } else {
                            text_secondary()
                        }
                    }),
            );
        if idx < 4 {
            materials_row1 = materials_row1.child(item);
        } else {
            materials_row2 = materials_row2.child(item);
        }
    }

    let mut units = segmented_well();
    for (label, unit) in [("D", Unit::D), ("dtex", Unit::Dtex)] {
        let c_unit = ctx.clone();
        units = units.child(seg_item(
            label,
            move || d.get().yarns[i].unit == unit,
            move || {
                let mut draft = d.get();
                draft.yarns[i].switch_unit(unit);
                d.set(draft.clone());
                commit_draft(&c_unit, &draft);
            },
        ));
    }

    let c_den = ctx.clone();
    view()
        .flex_col()
        .gap(px(6.0))
        .child(
            view()
                .flex_row()
                .items_center()
                .justify_between()
                .child(subtle_label("聚合物 / 材质（影响 IOR、粗糙度与绒光）"))
                .child(units),
        )
        .child(materials_row1)
        .child(materials_row2)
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
        .child(compact_pair_row(
            stepper_slider(
                "线密度",
                "单组纱线的纤度（可点击数值直接输入）",
                5.0,
                120.0,
                1.0,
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
                    Unit::D => format!("{v:.0}D"),
                    Unit::Dtex => format!("{v:.0}tx"),
                },
                move |v| {
                    let q = f64::from(snap(v, 1.0).clamp(5.0, 120.0));
                    let mut draft = d.get();
                    draft.yarns[i].set_density_value(q);
                    d.set(draft.clone());
                    commit_draft(&c_den, &draft);
                },
            ),
            live_slider(
                ctx,
                "单丝数 F",
                "该组分包含的独立单丝根数，影响 DPF 与柔光散射",
                1.0,
                96.0,
                1.0,
                move |s| &mut s.yarns[i].filaments,
                |v| format!("{:.0}F", v.round()),
            ),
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
            .text_size(px(10.5)),
        )
}

/// Yarn & Fabric sub-tab body: live cross-section canvas, covering, active component, fabric & machine.
pub(super) fn build_yarn_subtab(
    ctx: StudioCtx,
    active_comp: Signal<usize>,
    expert_mode: Signal<bool>,
) -> impl IntoElement {
    let d = ctx.industrial_draft;
    // Samples, defaults, and recipes can change the number of yarn components.
    // Keep the selected editor valid regardless of which action changed the draft.
    effect(move || {
        if active_comp.get() >= d.get().covering.count() {
            active_comp.set(0);
        }
    });
    let mut covers = segmented_well().w_full();
    for (label, kind) in [
        ("无包覆", Covering::Plain),
        ("SCY", Covering::SCY),
        ("DCY", Covering::DCY),
        ("ACY", Covering::ACY),
    ] {
        let c_cov = ctx.clone();
        covers = covers.child(seg_item(
            label,
            move || d.get().covering == kind,
            move || {
                let mut next = d.get();
                next.set_covering(kind);
                d.set(next.clone());
                commit_draft(&c_cov, &next);
            },
        ));
    }

    let mut comp_tabs = segmented_well().w_full();
    for (i, label) in [(0, "主纱 / 芯丝"), (1, "外包丝 1"), (2, "外包丝 2")] {
        comp_tabs = comp_tabs.child(when(
            move || d.get().covering.count() > i,
            move || {
                seg_item(
                    label,
                    move || active_comp.get() == i,
                    move || active_comp.set(i),
                )
            },
        ));
    }

    let mut source = segmented_well().w_full();
    for (label, kind) in [("标称 (自动耦合力学)", Source::Nominal), ("实测 (锁定标定曲线)", Source::Measured)] {
        let c_src = ctx.clone();
        source = source.child(seg_item(
            label,
            move || d.get().source == kind,
            move || {
                let mut next = d.get();
                next.source = kind;
                d.set(next.clone());
                commit_draft(&c_src, &next);
            },
        ));
    }

    let c_scy_sw = ctx.clone();
    let c_scy = ctx.clone();
    let c_dcy_sw = ctx.clone();
    let c_dcy = ctx.clone();
    let c_acy_sw = ctx.clone();
    let c_acy = ctx.clone();
    let c_sample = ctx.clone();
    let c_reset = ctx.clone();
    let c_sync_wales = ctx.clone();
    let c_eng = ctx.clone();
    let c_n = ctx.clone();
    let c_cyl = ctx.clone();

    let mut needles = segmented_well().w_full();
    for preset in NEEDLE_PRESETS {
        let label = match preset {
            None => "无",
            Some(200) => "200",
            Some(400) => "400",
            Some(600) => "600",
            Some(800) => "800",
            Some(1000) => "1000",
            Some(_) => "其他",
        };
        let c_btn = c_n.clone();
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
                d.set(draft.clone());
                commit_draft(&c_btn, &draft);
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
        let c_btn = c_cyl.clone();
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
                d.set(draft.clone());
                commit_draft(&c_btn, &draft);
            },
        ));
    }

    let c_comp0 = ctx.clone();
    let c_comp1 = ctx.clone();
    let c_comp2 = ctx.clone();

    view()
        .flex_col()
        .gap(px(9.0))
        .child(yarn_cross_section_canvas(ctx.clone()))
        .child(
            card()
                .child(card_title("包覆与组分纱线"))
                .child(when(
                    move || d.get().parse().is_err(),
                    move || {
                        text(move || {
                            d.get()
                                .parse()
                                .err()
                                .map(|e| format!("未应用更改 · {e}"))
                                .unwrap_or_default()
                        })
                        .text_color(rgb(0xf59e0b))
                        .text_size(px(10.5))
                    },
                ))
                .child(covers)
                .child(when(
                    move || d.get().covering.count() > 1,
                    move || comp_tabs.clone(),
                ))
                .child(when(
                    move || active_comp.get() == 0,
                    move || component_editor(c_comp0.clone(), 0),
                ))
                .child(when(
                    move || active_comp.get() == 1 && d.get().covering.count() > 1,
                    move || component_editor(c_comp1.clone(), 1),
                ))
                .child(when(
                    move || active_comp.get() == 2 && d.get().covering.count() > 2,
                    move || component_editor(c_comp2.clone(), 2),
                )),
        )
        .child(when(
            move || d.get().covering != Covering::Plain,
            move || {
                let c_scy_sw = c_scy_sw.clone();
                let c_scy = c_scy.clone();
                let c_dcy_sw = c_dcy_sw.clone();
                let c_dcy = c_dcy.clone();
                let c_acy_sw = c_acy_sw.clone();
                let c_acy = c_acy.clone();
                card()
                    .child(card_title("包覆工艺参数"))
                    .child(when(
                        move || d.get().covering == Covering::SCY,
                        move || {
                            let c_sw = c_scy_sw.clone();
                            let c_s = c_scy.clone();
                            view()
                                .flex_col()
                                .gap(px(6.0))
                                .child(switch_row(
                                    "模拟单包覆纱",
                                    move || d.get().scy_enabled,
                                    move || {
                                        let mut draft = d.get();
                                        draft.scy_enabled = !draft.scy_enabled;
                                        d.set(draft.clone());
                                        commit_draft(&c_sw, &draft);
                                    },
                                ))
                                .child(when(
                                    move || d.get().scy_enabled,
                                    move || {
                                        use reachin_core::covered::Hand;
                                        let mut hands = segmented_well().w_full();
                                        for (label, hand) in [("S 捻", Hand::S), ("Z 捻", Hand::Z)] {
                                            let c_h = c_s.clone();
                                            hands = hands.child(seg_item(
                                                label,
                                                move || d.get().hand == hand,
                                                move || {
                                                    let mut draft = d.get();
                                                    draft.hand = hand;
                                                    d.set(draft.clone());
                                                    commit_draft(&c_h, &draft);
                                                },
                                            ));
                                        }
                                        view()
                                            .flex_col()
                                            .gap(px(6.0))
                                            .child(compact_pair_row(
                                                live_slider(
                                                    c_s.clone(),
                                                    "芯丝预牵伸",
                                                    "芯丝在包覆前的预拉伸倍数，影响弹性与成品旦数",
                                                    1.0,
                                                    5.0,
                                                    0.1,
                                                    |s| &mut s.winding[0],
                                                    |v| format!("{v:.1}×"),
                                                ),
                                                live_slider(
                                                    c_s.clone(),
                                                    "包覆圈数",
                                                    "每米包覆螺旋圈数",
                                                    200.0,
                                                    3500.0,
                                                    50.0,
                                                    |s| &mut s.winding[1],
                                                    |v| format!("{v:.0}/m"),
                                                ),
                                            ))
                                            .child(hands)
                                    },
                                ))
                        },
                    ))
                    .child(when(
                        move || d.get().covering == Covering::DCY,
                        move || {
                            let c_sw = c_dcy_sw.clone();
                            let c_s = c_dcy.clone();
                            view()
                                .flex_col()
                                .gap(px(6.0))
                                .child(switch_row(
                                    "模拟双包覆纱",
                                    move || d.get().dcy_enabled,
                                    move || {
                                        let mut draft = d.get();
                                        draft.dcy_enabled = !draft.dcy_enabled;
                                        d.set(draft.clone());
                                        commit_draft(&c_sw, &draft);
                                    },
                                ))
                                .child(when(
                                    move || d.get().dcy_enabled,
                                    move || {
                                        use reachin_core::covered::Hand;
                                        let panel = view()
                                            .flex_col()
                                            .gap(px(6.0))
                                            .child(live_slider(
                                                c_s.clone(),
                                                "芯丝预牵伸倍数",
                                                "芯丝在双层包覆前的预拉伸倍数",
                                                1.0,
                                                5.0,
                                                0.1,
                                                |s| &mut s.dcy_fields[0],
                                                |v| format!("{v:.1}×"),
                                            ))
                                            .child(compact_pair_row(
                                                live_slider(
                                                    c_s.clone(),
                                                    "内层圈数",
                                                    "内包丝每米螺旋圈数",
                                                    200.0,
                                                    3500.0,
                                                    50.0,
                                                    |s| &mut s.dcy_fields[1],
                                                    |v| format!("{v:.0}/m"),
                                                ),
                                                live_slider(
                                                    c_s.clone(),
                                                    "外层圈数",
                                                    "外包丝每米螺旋圈数",
                                                    200.0,
                                                    3500.0,
                                                    50.0,
                                                    |s| &mut s.dcy_fields[2],
                                                    |v| format!("{v:.0}/m"),
                                                ),
                                            ));
                                        let mut hands_row = view().flex_row().gap(px(8.0));
                                        for (idx, title) in [(0, "内层捻向"), (1, "外层捻向")] {
                                            let mut hands = segmented_well().w_full();
                                            for (label, hand) in [("S", Hand::S), ("Z", Hand::Z)] {
                                                let c_h = c_s.clone();
                                                hands = hands.child(seg_item(
                                                    label,
                                                    move || d.get().dcy_hands[idx] == hand,
                                                    move || {
                                                        let mut draft = d.get();
                                                        draft.dcy_hands[idx] = hand;
                                                        d.set(draft.clone());
                                                        commit_draft(&c_h, &draft);
                                                    },
                                                ));
                                            }
                                            hands_row = hands_row.child(
                                                view()
                                                    .flex_1()
                                                    .flex_col()
                                                    .gap(px(3.0))
                                                    .child(subtle_label(title))
                                                    .child(hands),
                                            );
                                        }
                                        panel.child(hands_row)
                                    },
                                ))
                        },
                    ))
                    .child(when(
                        move || d.get().covering == Covering::ACY,
                        move || {
                            let c_sw = c_acy_sw.clone();
                            let c_s = c_acy.clone();
                            view()
                                .flex_col()
                                .gap(px(6.0))
                                .child(switch_row(
                                    "模拟空气包覆纱",
                                    move || d.get().acy_enabled,
                                    move || {
                                        let mut draft = d.get();
                                        draft.acy_enabled = !draft.acy_enabled;
                                        d.set(draft.clone());
                                        commit_draft(&c_sw, &draft);
                                    },
                                ))
                                .child(when(
                                    move || d.get().acy_enabled,
                                    move || {
                                        view()
                                            .flex_col()
                                            .gap(px(6.0))
                                            .child(live_slider(
                                                c_s.clone(),
                                                "芯丝预牵伸倍数",
                                                "芯丝在空气喷嘴网络前的预牵伸倍数",
                                                1.0,
                                                5.0,
                                                0.1,
                                                |s| &mut s.acy_fields[0],
                                                |v| format!("{v:.1}×"),
                                            ))
                                            .child(compact_pair_row(
                                                live_slider(
                                                    c_s.clone(),
                                                    "网络点",
                                                    "每米空气喷嘴缠结网络点数，越高越蓬松哑光",
                                                    20.0,
                                                    300.0,
                                                    5.0,
                                                    |s| &mut s.acy_fields[1],
                                                    |v| format!("{v:.0}/m"),
                                                ),
                                                live_slider(
                                                    c_s.clone(),
                                                    "缠结系数",
                                                    "影响 ACY 外观绒感与光泽各向异性",
                                                    0.05,
                                                    1.0,
                                                    0.05,
                                                    |s| &mut s.acy_fields[2],
                                                    |v| format!("{v:.2}"),
                                                ),
                                            ))
                                    },
                                ))
                        },
                    ))
            },
        ))
        .child(
            card()
                .child(card_title("松弛态织物与密度"))
                .child(source)
                .child(compact_pair_row(
                    deferred_slider(
                        ctx.clone(),
                        FIELDS[0],
                        "松弛状态下的袜筒周长（松手后更新静态接触网格）",
                        100.0,
                        360.0,
                        5.0,
                        |s| &mut s.fabric[0],
                        |v| format!("{v:.0}mm"),
                    ),
                    deferred_slider(
                        ctx.clone(),
                        FIELDS[1],
                        "松弛状态下的袜筒长度（松手后更新静态接触网格）",
                        300.0,
                        1000.0,
                        10.0,
                        |s| &mut s.fabric[1],
                        |v| format!("{v:.0}mm"),
                    ),
                ))
                .child(compact_pair_row(
                    density_per_cm_slider(
                        ctx.clone(),
                        FIELDS[2],
                        "环向线圈纵密（wales/cm）",
                        0.5,
                        80.0,
                        |s| &mut s.fabric[2],
                    ),
                    density_per_cm_slider(
                        ctx.clone(),
                        FIELDS[3],
                        "轴向线圈横密（courses/cm）",
                        0.3,
                        100.0,
                        |s| &mut s.fabric[3],
                    ),
                ))
                .child(live_slider(
                    ctx,
                    FIELDS[4],
                    "单个线圈纱线长度（mm），影响克重与微结构密度",
                    0.8,
                    20.0,
                    0.1,
                    |s| &mut s.fabric[4],
                    |v| format!("{v:.1} mm"),
                ))
                .child(
                    view()
                        .flex_row()
                        .gap(px(6.0))
                        .pt(px(2.0))
                        .child(action_button("填入标称示例", || false, move || {
                            let mut sample = IndustrialSpec::parse(include_str!(
                                "../../../../docs/industrial-v1.json"
                            ))
                            .expect("bundled example");
                            sample.tension =
                                Some(reachin_core::tension::default_nominal_profile());
                            let draft = Draft::new(&sample);
                            d.set(draft.clone());
                            commit_draft(&c_sample, &draft);
                        }))
                        .child(action_button("恢复织法默认", || false, move || {
                            let linked = c_reset.denier_linked.get();
                            c_reset.mutate(|rc| {
                                rc.industrial =
                                    IndustrialSpec::for_weave_default(rc.textile.weave_type);
                                if linked {
                                    rc.sync_denier_from_industrial();
                                }
                            });
                            d.set(Draft::new(&c_reset.recipe.get().industrial));
                        })),
                ),
        )
        .child(
            card()
                .child(
                    view()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .child(card_title("针织机元数据"))
                        .child(when(
                            move || d.get().parse().ok().and_then(|s| s.needle_count).is_some(),
                            move || {
                                let c_sw = c_sync_wales.clone();
                                action_button("按针数同步纵密", || false, move || {
                                    if let Ok(mut spec) = d.get().parse()
                                        && spec.sync_wales_from_machine()
                                    {
                                        let next = Draft::new(&spec);
                                        d.set(next.clone());
                                        commit_draft(&c_sw, &next);
                                    }
                                })
                            },
                        )),
                )
                .child(subtle_label("总针数"))
                .child(needles)
                .child(components::stepper_slider(
                    "精确总针数",
                    "支持 0–1000 针（0 表示未设置）",
                    0.0,
                    1000.0,
                    20.0,
                    move || {
                        d.get()
                            .fabric[5]
                            .trim()
                            .parse::<f32>()
                            .ok()
                            .unwrap_or(0.0)
                    },
                    |v| {
                        if v < 1.0 {
                            "未设置".to_owned()
                        } else {
                            format!("{:.0} 针", v.round())
                        }
                    },
                    move |v| {
                        let mut draft = d.get();
                        draft.fabric[5] = if v < 1.0 {
                            String::new()
                        } else {
                            format!("{:.0}", v.round())
                        };
                        d.set(draft.clone());
                        commit_draft(&c_n, &draft);
                    },
                ))
                .child(subtle_label("针筒直径 in"))
                .child(cylinders)
                .child(openpbr_row("推导机号 / 理论纵密", move || {
                    d.get()
                        .parse()
                        .ok()
                        .map(|s| {
                            let g = s
                                .machine_gauge()
                                .map_or("—".into(), |v| format!("{v:.1} 针/in"));
                            let w = s
                                .derived_wales_per_cm()
                                .map_or("—".into(), |v| format!("{v:.1} /cm"));
                            format!("{g} · {w}")
                        })
                        .unwrap_or_else(|| "—".into())
                })),
        )
        .child(when(
            move || {
                expert_mode.get() && d.get().covering != Covering::Plain
            },
            move || {
                let c_e1 = c_eng.clone();
                let c_e2 = c_eng.clone();
                let c_e3 = c_eng.clone();
                card()
                    .child(card_title("工程模式 · 包覆常数"))
                    .child(when(
                        move || d.get().covering == Covering::SCY && d.get().scy_enabled,
                        move || {
                            view()
                                .flex_col()
                                .gap(px(5.0))
                                .child(live_slider(
                                    c_e1.clone(),
                                    "参考长度 mm",
                                    "",
                                    2.0,
                                    50.0,
                                    1.0,
                                    |s| &mut s.winding[2],
                                    |v| format!("{v:.0} mm"),
                                ))
                                .child(compact_pair_row(
                                    live_slider(
                                        c_e1.clone(),
                                        "芯丝密度",
                                        "kg/m³",
                                        900.0,
                                        1600.0,
                                        10.0,
                                        |s| &mut s.winding[3],
                                        |v| format!("{v:.0}"),
                                    ),
                                    live_slider(
                                        c_e1.clone(),
                                        "外包密度",
                                        "kg/m³",
                                        900.0,
                                        1600.0,
                                        10.0,
                                        |s| &mut s.winding[4],
                                        |v| format!("{v:.0}"),
                                    ),
                                ))
                        },
                    ))
                    .child(when(
                        move || d.get().covering == Covering::DCY && d.get().dcy_enabled,
                        move || {
                            view()
                                .flex_col()
                                .gap(px(5.0))
                                .child(live_slider(
                                    c_e2.clone(),
                                    "参考长度 mm",
                                    "",
                                    2.0,
                                    50.0,
                                    1.0,
                                    |s| &mut s.dcy_fields[3],
                                    |v| format!("{v:.0} mm"),
                                ))
                                .child(compact_pair_row(
                                    live_slider(
                                        c_e2.clone(),
                                        "芯丝密度",
                                        "kg/m³",
                                        900.0,
                                        1600.0,
                                        10.0,
                                        |s| &mut s.dcy_fields[4],
                                        |v| format!("{v:.0}"),
                                    ),
                                    live_slider(
                                        c_e2.clone(),
                                        "内包密度",
                                        "kg/m³",
                                        900.0,
                                        1600.0,
                                        10.0,
                                        |s| &mut s.dcy_fields[5],
                                        |v| format!("{v:.0}"),
                                    ),
                                ))
                                .child(live_slider(
                                    c_e2.clone(),
                                    "外包丝密度 kg/m³",
                                    "",
                                    900.0,
                                    1600.0,
                                    10.0,
                                    |s| &mut s.dcy_fields[6],
                                    |v| format!("{v:.0}"),
                                ))
                        },
                    ))
                    .child(when(
                        move || d.get().covering == Covering::ACY && d.get().acy_enabled,
                        move || {
                            view()
                                .flex_col()
                                .gap(px(5.0))
                                .child(live_slider(
                                    c_e3.clone(),
                                    "参考长度 mm",
                                    "",
                                    2.0,
                                    50.0,
                                    1.0,
                                    |s| &mut s.acy_fields[3],
                                    |v| format!("{v:.0} mm"),
                                ))
                                .child(compact_pair_row(
                                    live_slider(
                                        c_e3.clone(),
                                        "芯丝密度",
                                        "kg/m³",
                                        900.0,
                                        1600.0,
                                        10.0,
                                        |s| &mut s.acy_fields[4],
                                        |v| format!("{v:.0}"),
                                    ),
                                    live_slider(
                                        c_e3.clone(),
                                        "外包密度",
                                        "kg/m³",
                                        900.0,
                                        1600.0,
                                        10.0,
                                        |s| &mut s.acy_fields[5],
                                        |v| format!("{v:.0}"),
                                    ),
                                ))
                        },
                    ))
            },
        ))
}

/// Mechanics & VBD Dynamics sub-tab body: live tension chart, contact, VBD, and 4×2 constitutive grid.
pub(super) fn build_mechanics_subtab(
    ctx: StudioCtx,
    expert_mode: Signal<bool>,
) -> impl IntoElement {
    let d = ctx.industrial_draft;
    let dyn_shared = ctx.shared.clone();
    let dyn_waker = ctx.waker.clone();
    let mut region_seg = segmented_well().w_full();
    for (label, region) in [
        ("膝部", reachin_core::dynamics::DynamicRegion::Knee),
        ("脚踝", reachin_core::dynamics::DynamicRegion::Ankle),
    ] {
        let c_reg = ctx.clone();
        region_seg = region_seg.child(seg_item(
            label,
            move || d.get().dynamics.region == region,
            move || {
                let mut draft = d.get();
                draft.dynamics.region = region;
                d.set(draft.clone());
                commit_draft(&c_reg, &draft);
            },
        ));
    }

    let play_shared = dyn_shared.clone();
    let play_waker = dyn_waker.clone();
    let pause_shared = dyn_shared.clone();
    let pause_waker = dyn_waker.clone();
    let reset_shared = dyn_shared.clone();
    let reset_waker = dyn_waker.clone();
    let c_contact = ctx.clone();
    let c_dyn_sw = ctx.clone();
    let c_dyn = ctx.clone();
    let c_const = ctx.clone();

    view()
        .flex_col()
        .gap(px(9.0))
        .child(tension_curve_canvas(ctx.clone()))
        .child(
            card()
                .child(card_title("静态接触与动态仿真 (VBD)"))
                .child(switch_row(
                    "静态接触求解",
                    move || d.get().profile.as_ref().is_some_and(|t| t.contact),
                    move || {
                        let mut draft = d.get();
                        if let Some(t) = &mut draft.profile {
                            t.contact = !t.contact;
                        } else {
                            draft.profile = Some(reachin_core::tension::default_nominal_profile());
                        }
                        d.set(draft.clone());
                        commit_draft(&c_contact, &draft);
                    },
                ))
                .child(switch_row(
                    "局部动态仿真 (VBD)",
                    move || d.get().dynamics.enabled,
                    move || {
                        let mut draft = d.get();
                        draft.dynamics.enabled = !draft.dynamics.enabled;
                        d.set(draft.clone());
                        commit_draft(&c_dyn_sw, &draft);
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
                        let c_hyst = c_dyn.clone();
                        view()
                            .flex_col()
                            .gap(px(6.0))
                            .child(region_seg.clone())
                            .child(compact_pair_row(
                                live_slider(
                                    c_dyn.clone(),
                                    "摩擦 μ",
                                    "织物与皮肤间库仑静摩擦系数（动摩擦为 0.85μ）",
                                    0.0,
                                    1.5,
                                    0.05,
                                    |s| &mut s.dynamics_fields[0],
                                    |v| format!("{v:.2}"),
                                ),
                                live_slider(
                                    c_dyn.clone(),
                                    "弯曲刚度",
                                    "控制压缩褶皱幅度（同时受克重自动缩放）",
                                    0.0,
                                    0.01,
                                    0.0001,
                                    |s| &mut s.dynamics_fields[1],
                                    |v| format!("{v:.4}"),
                                ),
                            ))
                            .child(compact_pair_row(
                                live_slider(
                                    c_dyn.clone(),
                                    "数值阻尼",
                                    "时间步无关指数速度阻尼",
                                    0.0,
                                    0.5,
                                    0.01,
                                    |s| &mut s.dynamics_fields[2],
                                    |v| format!("{v:.2}"),
                                ),
                                view().justify_end().child(switch_row(
                                    "材料迟滞",
                                    move || d.get().dynamics.hysteresis,
                                    move || {
                                        let mut draft = d.get();
                                        draft.dynamics.hysteresis = !draft.dynamics.hysteresis;
                                        d.set(draft.clone());
                                        commit_draft(&c_hyst, &draft);
                                    },
                                )),
                            ))
                            .child(
                                view()
                                    .flex_row()
                                    .gap(px(6.0))
                                    .child(action_button("播放序列", || true, move || {
                                        p_s.lock()
                                            .unwrap_or_else(|e| e.into_inner())
                                            .play_dynamic_sequence();
                                        p_w.wake();
                                    }))
                                    .child(action_button("暂停 / 继续", || false, move || {
                                        pa_s.lock()
                                            .unwrap_or_else(|e| e.into_inner())
                                            .toggle_dynamic_pause();
                                        pa_w.wake();
                                    }))
                                    .child(action_button("重置", || false, move || {
                                        r_s.lock()
                                            .unwrap_or_else(|e| e.into_inner())
                                            .reset_dynamic_simulation();
                                        r_w.wake();
                                    })),
                            )
                            .child(subtle_label("仅实时局部预览 · 关闭可恢复静态预览与导出"))
                    },
                )),
        )
        .child(when(
            move || expert_mode.get(),
            move || {
                card()
                    .child(card_title("工程模式 · 张力本构 8 参"))
                    .child(subtle_label("拖动更新曲线读数，松手后自动重算接触网格"))
                    .child(compact_pair_row(
                        deferred_slider(
                            c_const.clone(),
                            "环向刚度",
                            "环向试样曲线缩放倍率",
                            0.1,
                            5.0,
                            0.05,
                            |s| &mut s.response[0],
                            |v| format!("{v:.2}×"),
                        ),
                        deferred_slider(
                            c_const.clone(),
                            "轴向刚度",
                            "轴向试样曲线缩放倍率",
                            0.1,
                            5.0,
                            0.05,
                            |s| &mut s.response[1],
                            |v| format!("{v:.2}×"),
                        ),
                    ))
                    .child(compact_pair_row(
                        deferred_slider(
                            c_const.clone(),
                            "环向峰值",
                            "历史最大拉伸倍率（决定卸载迟滞分支）",
                            1.0,
                            3.0,
                            0.05,
                            |s| &mut s.response[2],
                            |v| format!("{v:.2}×"),
                        ),
                        deferred_slider(
                            c_const.clone(),
                            "轴向峰值",
                            "历史最大拉伸倍率（决定卸载迟滞分支）",
                            1.0,
                            3.0,
                            0.05,
                            |s| &mut s.response[3],
                            |v| format!("{v:.2}×"),
                        ),
                    ))
                    .child(compact_pair_row(
                        deferred_slider(
                            c_const.clone(),
                            "耦合 N/m",
                            "双轴非线性交叉耦合系数",
                            0.0,
                            50.0,
                            0.5,
                            |s| &mut s.response[4],
                            |v| format!("{v:.1}"),
                        ),
                        deferred_slider(
                            c_const.clone(),
                            "半响应张力",
                            "光学响应饱和的半响应张力 (N/m)",
                            1.0,
                            120.0,
                            1.0,
                            |s| &mut s.response[5],
                            |v| format!("{v:.0}"),
                        ),
                    ))
                    .child(compact_pair_row(
                        deferred_slider(
                            c_const.clone(),
                            "剪切 N/m",
                            "面内剪切刚度",
                            0.0,
                            50.0,
                            0.5,
                            |s| &mut s.response[6],
                            |v| format!("{v:.1}"),
                        ),
                        deferred_slider(
                            c_const.clone(),
                            "泊松比",
                            "二维针织物泊松比（上限 0.95）",
                            0.0,
                            0.95,
                            0.01,
                            |s| &mut s.response[7],
                            |v| format!("{v:.2}"),
                        ),
                    ))
            },
        ))
        .child(when(
            move || !expert_mode.get(),
            move || subtle_label("提示：切换右上角「工程」可展开完整 8 项张力本构参数"),
        ))
}

#[cfg(test)]
mod tests;
