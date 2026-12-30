#[allow(unused_imports)]
use super::*;
#[allow(unused_imports)]
use super::{labels::*, widgets::*, ctx::*};

pub(super) fn build_style_tab(ctx: StudioCtx, reinf_open: Signal<bool>) -> impl IntoElement {
    let mut panel = view().flex_col().gap(px(10.0));

    // 1. Quick Presets
    let mut preset_grid = view().flex_row().flex_wrap().gap(px(5.0));
    for p in PRESETS {
        let c = ctx.clone();
        let active_sig = ctx.active_preset;
        let id = p.id;
        let (label, dot_hex) = preset_meta(id);
        preset_grid = preset_grid.child(preset_chip(
            label,
            dot_hex,
            move || active_sig.get().as_deref() == Some(id),
            move || c.apply_preset(id),
        ));
    }
    let keep_on_preset = ctx.keep_accessories_on_preset;
    let c_keep = ctx.clone();
    panel = panel.child(
        card()
            .child(
                view()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .child(card_title("快速预设"))
                    .child(
                        view()
                            .px(px(9.0))
                            .py(px(4.5))
                            .rounded(px(6.0))
                            .border(px(1.0))
                            .border_color(move || {
                                if keep_on_preset.get() {
                                    bg_accent()
                                } else {
                                    border_subtle()
                                }
                            })
                            .bg(move || {
                                if keep_on_preset.get() {
                                    bg_accent_soft()
                                } else {
                                    bg_hover()
                                }
                            })
                            .cursor_pointer()
                            .on_press(move |_: &PressEvent| {
                                c_keep.set_keep_accessories_on_preset(!keep_on_preset.get());
                            })
                            .child(
                                text(move || {
                                    if keep_on_preset.get() {
                                        "保留配饰: 开"
                                    } else {
                                        "保留配饰: 关"
                                    }
                                })
                                .text_size(px(11.0))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(move || {
                                    if keep_on_preset.get() {
                                        rgb(0xffffff)
                                    } else {
                                        text_primary()
                                    }
                                }),
                            ),
                    ),
            )
            .child(preset_grid),
    );

    let recipe = ctx.recipe;
    let clear_decoration = ctx.clone();
    panel = panel.child(when(
        move || recipe.get().has_legacy_decoration(),
        move || {
            let c = clear_decoration.clone();
            card()
                .child(card_title("旧版装饰"))
                .child(subtle_label("此配方的旧版装饰仍会预览和导出。"))
                .child(action_button(
                    "只移除装饰",
                    || false,
                    move || c.exec(|ctrl| ctrl.clear_legacy_decoration()),
                ))
        },
    ));

    // 2. Cut & Silhouette (progressive disclosure for welt controls)
    let mut cut_seg = segmented_well().w_full();
    for cut in CutType::ALL {
        let c1 = ctx.clone();
        let c2 = ctx.clone();
        cut_seg = cut_seg.child(seg_item(
            cut_label(cut),
            move || c1.recipe.get().silhouette.cut_type == cut,
            move || c2.exec(|ctrl| ctrl.set_cut_type(cut)),
        ));
    }
    let c_s_start = ctx.clone();
    let r_s_start = ctx.recipe;
    let c_s_end = ctx.clone();
    let r_s_end = ctx.recipe;
    let c_welt_height = ctx.clone();
    let r_welt_height = ctx.recipe;
    let r_welt_check = ctx.recipe;
    let c_squish = ctx.clone();
    let r_squish = ctx.recipe;

    panel = panel.child(
        card()
            .child(card_title("长度与版型"))
            .child(cut_seg)
            .child(when(
                move || {
                    let [min, max] = r_s_start.get().silhouette.coverage_start_edit_bounds();
                    min < max
                },
                move || {
                    let c = c_s_start.clone();
                    studio_slider(
                        "下缘高度",
                        0.0,
                        1.0,
                        move || {
                            let sil = r_s_start.get().silhouette;
                            range_fraction(sil.coverage_start_edit_bounds(), sil.coverage_bounds()[0])
                        },
                        move |_| {
                            format!("{:.1}%", r_s_start.get().silhouette.coverage_bounds()[0] * 100.0)
                        },
                        move |t| c.exec(|ctrl| ctrl.set_coverage_start_fraction(t)),
                    )
                },
            ))
            .child(when(
                move || {
                    let [min, max] = r_s_start.get().silhouette.coverage_start_edit_bounds();
                    min == max
                },
                move || {
                    text(move || {
                        format!(
                            "下缘高度 {:.1}%（当前长度限制）",
                            r_s_start.get().silhouette.coverage_bounds()[0] * 100.0
                        )
                    })
                    .text_size(px(10.5))
                    .text_color(text_secondary())
                },
            ))
            .child(studio_slider(
                "袜口高度",
                0.0,
                1.0,
                move || {
                    let sil = r_s_end.get().silhouette;
                    range_fraction(sil.coverage_end_edit_bounds(), sil.coverage_bounds()[1])
                },
                move |_| format!("{:.1}%", r_s_end.get().silhouette.coverage_bounds()[1] * 100.0),
                move |t| c_s_end.exec(|ctrl| ctrl.set_coverage_end_fraction(t)),
            ))
            .child(when(
                move || r_welt_check.get().silhouette.has_welt(),
                move || {
                    let cs = c_squish.clone();
                    let rs = r_squish;
                    let cw = c_welt_height.clone();
                    let rw = r_welt_height;
                    view()
                        .flex_col()
                        .gap(px(7.0))
                        .pt(px(2.0))
                        .child(studio_slider(
                            "大腿勒肉感",
                            0.0,
                            1.0,
                            move || rs.get().silhouette.thigh_squish,
                            |v| format!("{:.0}%", v * 100.0),
                            move |v| cs.mutate(|rc| rc.silhouette.thigh_squish = v),
                        ))
                        .child(studio_slider(
                            "袜口宽度",
                            0.015,
                            0.14,
                            move || rw.get().silhouette.welt_height,
                            |v| format!("{:.1}% 全长", v * 100.0),
                            move |v| cw.mutate(|rc| rc.silhouette.welt_height = v),
                        ))
                },
            )),
    );

    // 3. Key Detail Switches
    let c_toe1 = ctx.clone();
    let c_toe2 = ctx.clone();
    panel = panel.child(
        card()
            .child(card_title("细节开关"))
            .child(switch_row(
                "露趾设计",
                move || c_toe1.recipe.get().silhouette.open_toe,
                move || c_toe2.mutate(|rc| rc.silhouette.open_toe = !rc.silhouette.open_toe),
            )),
    );

    // 4. Collapsible Reinforcement Controls
    let c_rt1 = ctx.clone();
    let c_rt2 = ctx.clone();
    let c_rh1 = ctx.clone();
    let c_rh2 = ctx.clone();
    let c_rg1 = ctx.clone();
    let c_rg2 = ctx.clone();
    panel = panel.child(collapsible_card(
        "加固区设置",
        "脚尖 · 脚跟 · 腰头",
        reinf_open,
        move || {
            let t1 = c_rt1.clone();
            let t2 = c_rt2.clone();
            let h1 = c_rh1.clone();
            let h2 = c_rh2.clone();
            let g1 = c_rg1.clone();
            let g2 = c_rg2.clone();
            view()
                .flex_col()
                .gap(px(5.0))
                .child(switch_row(
                    "脚尖阴影加固",
                    move || t1.recipe.get().textile.reinforced_toe,
                    move || t2.mutate(|rc| rc.textile.reinforced_toe = !rc.textile.reinforced_toe),
                ))
                .child(switch_row(
                    "脚跟水滴加固",
                    move || h1.recipe.get().textile.reinforced_heel,
                    move || {
                        h2.mutate(|rc| rc.textile.reinforced_heel = !rc.textile.reinforced_heel)
                    },
                ))
                .child(switch_row(
                    "腰头加固",
                    move || g1.recipe.get().textile.reinforced_gusset,
                    move || {
                        g2.mutate(|rc| rc.textile.reinforced_gusset = !rc.textile.reinforced_gusset)
                    },
                ))
        },
    ));

    panel
}
