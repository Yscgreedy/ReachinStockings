use super::*;
use crate::industrial::FIELDS;
use reachin_core::industrial::{Covering, IndustrialSpec, Source, Unit};

fn field(
    draft: Signal<Draft>,
    label: &'static str,
    access: impl Fn(&mut Draft) -> &mut String + Copy + 'static,
) -> impl IntoElement {
    view()
        .flex_row()
        .items_center()
        .justify_between()
        .child(subtle_label(label))
        .child(
            nsh_core::element::input()
                .w(px(128.0))
                .h(px(26.0))
                .px(px(6.0))
                .rounded(px(4.0))
                .bg(bg_well())
                .text_size(px(12.0))
                .text_color(text_primary())
                .value(move || access(&mut draft.get()).clone())
                .on_change(move |v: &str| {
                    let mut d = draft.get();
                    *access(&mut d) = v.to_owned();
                    draft.set(d);
                }),
        )
}

fn component_row(d: Signal<Draft>, i: usize) -> impl IntoElement {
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
        .child(field(d, "材料", move |s| &mut s.yarns[i].material))
        .child(units)
        .child(field(d, "线密度", move |s| &mut s.yarns[i].density))
        .child(field(d, "单丝数 F", move |s| &mut s.yarns[i].filaments))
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

pub(super) fn build(ctx: StudioCtx) -> impl IntoElement {
    let d = ctx.industrial_draft;
    let r = ctx.recipe;
    let mut covers = segmented_well();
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
                next.covering = kind;
                d.set(next);
            },
        ));
    }
    let mut source = segmented_well();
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
    let mut body = view()
        .flex_col()
        .gap(px(7.0))
        .child(subtle_label("平纹与罗纹按松弛尺寸和密度计算应变"))
        .child(action_button(
            "填入示例 · 仅草稿",
            || false,
            move || {
                let sample =
                    IndustrialSpec::parse(include_str!("../../../../docs/industrial-v1.json"))
                        .expect("bundled example");
                d.set(Draft::new(Some(&sample)));
            },
        ))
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
                let mut panel = view().flex_col().gap(px(6.));
                for (i, label) in crate::industrial::WINDING.into_iter().enumerate() {
                    panel = panel.child(field(d, label, move |s| &mut s.winding[i]));
                }
                let mut hands = segmented_well();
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
                panel
                    .child(hands)
                    .child(openpbr_row("成纱估算 / 螺距", move || {
                        d.get()
                            .parse()
                            .ok()
                            .and_then(|s| Bundle::from_spec(&s))
                            .map(|b| {
                                format!("{:.2} D · {:.3} mm", b.finished_denier(), b.pitch(1.))
                            })
                            .unwrap_or_else(|| "—".into())
                    }))
                    .child(subtle_label("材料密度为输入假设，成纱估算不覆盖光学旦数"))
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
                let mut panel = view().flex_col().gap(px(6.));
                for (i, label) in crate::industrial::DCY_FIELDS.into_iter().enumerate() {
                    panel = panel.child(field(d, label, move |s| &mut s.dcy_fields[i]));
                }
                for (idx, title) in [(0, "内层捻向"), (1, "外层捻向")] {
                    let mut hands = segmented_well();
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
                let mut panel = view().flex_col().gap(px(6.));
                for (i, label) in crate::industrial::ACY_FIELDS.into_iter().enumerate() {
                    panel = panel.child(field(d, label, move |s| &mut s.acy_fields[i]));
                }
                panel.child(openpbr_row("成纱估算 / 网络节距", move || {
                    d.get()
                        .parse()
                        .ok()
                        .and_then(|s| Bundle::from_spec(&s))
                        .map(|b| format!("{:.2} D · {:.3} mm", b.finished_denier(), b.pitch(1.)))
                        .unwrap_or_else(|| "—".into())
                }))
            },
        ));
    body = body.child(card_title("松弛态织物")).child(source);
    for (i, label) in FIELDS.into_iter().enumerate() {
        if i == 5 {
            body = body.child(card_title("针织机"));
        }
        body = body.child(field(d, label, move |s| &mut s.fabric[i]));
    }
    let mut modes = segmented_well();
    for (label, enabled) in [("面积估算", false), ("双向张力", true)] {
        modes = modes.child(seg_item(
            label,
            move || d.get().tension_enabled == enabled,
            move || {
                let mut next = d.get();
                if enabled && next.profile.is_none() {
                    let sample =
                        IndustrialSpec::parse(include_str!("../../../../docs/tension-v1.json"))
                            .unwrap();
                    let demo = Draft::new(Some(&sample));
                    next.profile = demo.profile;
                    next.response = demo.response;
                }
                next.tension_enabled = enabled;
                d.set(next);
            },
        ));
    }
    body = body
        .child(card_title("单丝光学"))
        .child(switch_row(
            "方向散射与微闪光",
            move || d.get().filament_optics,
            move || {
                let mut draft = d.get();
                draft.filament_optics = !draft.filament_optics;
                d.set(draft);
            },
        ))
        .child(subtle_label("仅写实预览 · 平纹与罗纹 · 实验参数"))
        .child(card_title("受力与织纹"))
        .child(modes)
        .child(subtle_label("首次启用使用标称试样 · 峰值 1 表示直接拉伸"))
        .child(when(
            move || d.get().tension_enabled,
            move || {
                let mut fields = view().flex_col().gap(px(5.));
                for (i, label) in [
                    "环向刚度倍率",
                    "轴向刚度倍率",
                    "环向历史峰值",
                    "轴向历史峰值",
                    "耦合 N/m",
                    "半响应张力 N/m",
                    "剪切刚度 N/m",
                    "泊松比 0–0.95",
                ]
                .into_iter()
                .enumerate()
                {
                    fields = fields.child(field(d, label, move |s| &mut s.response[i]));
                }
                fields = fields.child(switch_row(
                    "静态接触求解",
                    move || d.get().profile.is_some_and(|t| t.contact),
                    move || {
                        let mut draft = d.get();
                        if let Some(t) = &mut draft.profile {
                            t.contact = !t.contact;
                        }
                        d.set(draft);
                    },
                ));
                fields.child(openpbr_row("双向 1.5 倍 · 环 / 轴", move || {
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
            },
        ));
    let clear = ctx.clone();
    let dyn_shared = ctx.shared.clone();
    let dyn_waker = ctx.waker.clone();
    let dyn_status_text = signal(String::new());
    let mut region_seg = segmented_well();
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
    body = body
        .child(card_title("局部动态仿真"))
        .child(switch_row(
            "启用局部动态仿真",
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
                    .child(field(d, "摩擦系数 μ", move |s| &mut s.dynamics_fields[0]))
                    .child(field(d, "弯曲刚度", move |s| &mut s.dynamics_fields[1]))
                    .child(field(d, "数值阻尼", move |s| &mut s.dynamics_fields[2]))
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
                                    dyn_status_text.set(String::new());
                                    r_w.wake();
                                },
                            )),
                    )
                    .child(subtle_label("仅实时局部预览 · 关闭可恢复静态预览与导出"))
            },
        ));
    body.child(openpbr_row("推导机号", move || {
        d.get()
            .parse()
            .ok()
            .and_then(|s| s.machine_gauge())
            .map(|g| format!("{g:.2} 针/in"))
            .unwrap_or_else(|| "—".into())
    }))
    .child(
        text(move || {
            let recipe = r.get();
            let saved = recipe.industrial.as_ref();
            let draft = d.get();
            if draft == Draft::new(saved) {
                match saved {
                    Some(spec) => {
                        let provenance = match spec.fabric_source {
                            Source::Nominal => "标称规格 · 未标定",
                            Source::Measured => "松弛态数据标为实测",
                        };
                        if reachin_core::strain::Reference::from_recipe(&recipe).is_some() {
                            format!("已应用 · {provenance}")
                        } else {
                            format!("已保存 · {provenance} · 旧版织纹回退")
                        }
                    }
                    None if matches!(
                        recipe.textile.weave_type,
                        reachin_core::WeaveType::PlainSheerNylon | reachin_core::WeaveType::MicroRib
                    ) => "未启用 · 旧版兼容".to_owned(),
                    None => "当前织法未工业化 · 旧版织纹".to_owned(),
                }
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
                move || d.get().parse().is_ok(),
                move || {
                    if let Ok(spec) = d.get().parse() {
                        ctx.mutate(|rc| rc.industrial = Some(spec.clone()));
                        d.set(Draft::new(Some(&spec)));
                    }
                },
            ))
            .child(action_button(
                "撤销草稿",
                || false,
                move || d.set(Draft::new(r.get().industrial.as_ref())),
            ))
            .child(action_button(
                "移除规格",
                || false,
                move || {
                    clear.mutate(|rc| rc.industrial = None);
                    d.set(Draft::new(None));
                },
            )),
    )
}
