#[allow(unused_imports)]
use super::*;
#[allow(unused_imports)]
use super::{labels::*, widgets::*, ctx::*};

fn build_external_body_controls(ctx: StudioCtx) -> impl IntoElement {
    let actual = ctx.recipe;
    let draft = ctx.body_input_draft;
    let auto_ctx = ctx.clone();
    let mut axes = view()
        .flex_col()
        .gap(px(4.0))
        .child(
            segmented_well()
                .w_full()
                .child(seg_item(
                    "自动推断",
                    move || draft.get().orientation.is_none(),
                    move || auto_ctx.stage_body_orientation(None),
                )),
        );
    for pair in [
        [BodyInputOrientation::YUpPositiveZ, BodyInputOrientation::YUpNegativeZ],
        [BodyInputOrientation::ZUpPositiveY, BodyInputOrientation::ZUpNegativeY],
    ] {
        let mut row = segmented_well().w_full();
        for orientation in pair {
            let select = ctx.clone();
            row = row.child(seg_item(
                body_axes_label(orientation),
                move || draft.get().orientation == Some(orientation),
                move || select.stage_body_orientation(Some(orientation)),
            ));
        }
        axes = axes.child(row);
    }

    let unit_ctx = ctx.clone();
    let apply_ctx = ctx.clone();
    let cancel_ctx = ctx.clone();
    card()
        .child(card_title("外部人台坐标与单位"))
        .child(
            text(move || format!("配方当前设置：{}", body_input_label(actual.get().body_input)))
                .text_size(px(10.5))
                .text_color(text_secondary()),
        )
        .child(subtle_label("原始坐标朝向（右手系）"))
        .child(axes)
        .child(subtle_label("原始长度单位"))
        .child(when(
            move || draft.get().orientation.is_some(),
            move || {
                let mut units = segmented_well().w_full();
                for unit in [BodyInputUnits::M, BodyInputUnits::Dm, BodyInputUnits::Cm, BodyInputUnits::Mm] {
                    let select = unit_ctx.clone();
                    units = units.child(seg_item(
                        body_unit_label(unit),
                        move || draft.get().units == Some(unit),
                        move || select.stage_body_units(unit),
                    ));
                }
                units
            },
        ))
        .child(when(
            move || draft.get().orientation.is_none(),
            move || subtle_label("单位随 Auto 自动推断"),
        ))
        .child(
            text(move || {
                let recipe = actual.get();
                let current = draft.get();
                if !current.can_apply(&recipe) {
                    "请先选择朝向与单位。尚未改变配方。"
                } else if current != BodyInputDraft::from_recipe(&recipe) {
                    "草稿尚未应用；预览与导出仍用当前配方设置。"
                } else {
                    "与当前配方一致；可重新载入以重试。"
                }
            })
            .text_size(px(10.0))
            .text_color(text_muted()),
        )
        .child(
            view()
                .flex_row()
                .gap(px(6.0))
                .child(when(
                    move || draft.get().can_apply(&actual.get()),
                    move || {
                        let apply = apply_ctx.clone();
                        action_button(
                            "应用并重新载入",
                            move || draft.get() != BodyInputDraft::from_recipe(&actual.get()),
                            move || apply.apply_body_input(),
                        )
                    },
                ))
                .child(when(
                    move || draft.get() != BodyInputDraft::from_recipe(&actual.get()),
                    move || {
                        let cancel = cancel_ctx.clone();
                        action_button("取消草稿", || false, move || cancel.cancel_body_input_draft())
                    },
                )),
        )
        .child(
            text("GLB：设置解释原始 POSITION，不含节点变换。")
                .text_size(px(10.0))
                .text_color(text_muted()),
        )
}

pub(super) fn build_body_tab(ctx: StudioCtx) -> impl IntoElement {
    let mut panel = view().flex_col().gap(px(10.0));

    // 1. Mannequin Model & Finish
    let mut builtin_seg = segmented_well().w_full();
    for mannequin in BuiltinMannequin::ALL {
        let c1 = ctx.clone();
        let c2 = ctx.clone();
        builtin_seg = builtin_seg.child(seg_item(
            mannequin.label(),
            move || {
                let r = c1.recipe.get();
                !external_selected(&r) && r.pose.mannequin == mannequin
            },
            move || c2.choose_builtin(mannequin),
        ));
    }
    let mut finish_seg = segmented_well().w_full();
    for finish in MannequinFinish::ALL {
        let c1 = ctx.clone();
        let c2 = ctx.clone();
        finish_seg = finish_seg.child(seg_item(
            finish_label(finish),
            move || c1.recipe.get().pose.mannequin_finish == finish,
            move || c2.mutate(|r| r.pose.mannequin_finish = finish),
        ));
    }
    let c_import = ctx.clone();
    let r_custom_check = ctx.recipe;
    let c_reset_body = ctx.clone();
    let r_body_name = ctx.recipe;
    let body_mesh_error = ctx.body_mesh_error;
    let body_mesh_pending = ctx.body_mesh_pending;
    let external_controls = ctx.clone();
    let external_recipe = ctx.recipe;
    ctx.refresh_local_mannequins();
    let local_files = ctx.local_mannequins;
    let c_refresh_local = ctx.clone();
    let c_local = ctx.clone();

    panel = panel.child(
        card()
            .child(card_title("人台模型 (CC0 1.0)"))
            .child(builtin_seg)
            .child(subtle_label("表面材质"))
            .child(finish_seg)
            .child(
                view()
                    .flex_row()
                    .gap(px(6.0))
                    .pt(px(2.0))
                    .child(
                        view()
                            .flex_1()
                            .items_center()
                            .justify_center()
                            .py(px(6.0))
                            .rounded(px(6.0))
                            .bg(bg_hover())
                            .border(px(1.0))
                            .border_color(border_subtle())
                            .cursor_pointer()
                            .on_press(move |_: &PressEvent| c_import.open_body_import_dialog())
                            .child(
                                text("导入外部人台 (OBJ / GLB)…")
                                    .text_size(px(11.0))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(text_primary()),
                            ),
                    )
                    .child(when(
                        move || external_selected(&r_custom_check.get()),
                        move || {
                            let cr = c_reset_body.clone();
                            action_button("恢复默认", || false, move || {
                                let mannequin = cr.recipe.get().pose.mannequin;
                                cr.choose_builtin(mannequin);
                            })
                        },
                    )),
            )
            .child(
                view()
                    .flex_col()
                    .gap(px(4.0))
                    .pt(px(4.0))
                    .child(
                        view()
                            .flex_row()
                            .items_center()
                            .justify_between()
                            .child(subtle_label("本地快速切换 (local_mannequins/)"))
                            .child(action_button("刷新", || false, move || {
                                c_refresh_local.refresh_local_mannequins();
                            })),
                    )
                    .child(dynamic(move || {
                        let paths = local_files.get();
                        if paths.is_empty() {
                            return view()
                                .child(
                                    text("将本地 UE 5.9 (Quinn/MetaHuman) 或 Blender 导出的 OBJ/GLB 放入 local_mannequins/（已 gitignore）即可一键切换。")
                                        .text_size(px(9.8))
                                        .text_color(text_muted()),
                                );
                        }
                        let mut grid = view().flex_row().flex_wrap().gap(px(5.0));
                        for p in paths {
                            let path_str = p.to_string_lossy().to_string();
                            let name = p
                                .file_name()
                                .and_then(|n| n.to_str())
                                .unwrap_or("body")
                                .to_string();
                            let p_match = path_str.clone();
                            let p_set = p.clone();
                            let c_pick = c_local.clone();
                            grid = grid.child(action_button(
                                name,
                                move || c_local.recipe.get().body_mesh_path.as_deref() == Some(p_match.as_str()),
                                move || c_pick.exec(|ctrl| ctrl.select_local_mannequin(&p_set)),
                            ));
                        }
                        grid
                    })),
            )
            .child(
                text(move || {
                    let rc = r_body_name.get();
                    if external_selected(&rc) && !has_external_path(&rc) {
                        return format!("请重新导入外部人台（配方：{}）", body_input_label(rc.body_input));
                    }
                    if body_mesh_pending.get() {
                        return "正在更新预览网格…".to_string();
                    }
                    if let Some(error) = body_mesh_error.get() {
                        return format!("人台未加载：{error}");
                    }
                    match rc.body_mesh_path.as_deref() {
                        Some(p) => {
                            let name = Path::new(p).file_name().and_then(|n| n.to_str()).unwrap_or(p);
                            format!("所选人台：{name}（{}）", body_input_label(rc.body_input))
                        }
                        None if rc.body_mesh_required || rc.body_input.is_some() => {
                            "请重新导入外部人台".to_string()
                        }
                        None => match rc.pose.mannequin {
                            BuiltinMannequin::Cc0FemaleStandard => {
                                "所选人台：MakeHuman CC0 标准女性下肢".to_string()
                            }
                            BuiltinMannequin::Cc0FemaleGeneric => {
                                "所选人台：MPFB2 CC0 精修关节女性下肢".to_string()
                            }
                            BuiltinMannequin::Cc0FemaleAthletic => {
                                "所选人台：MPFB2 CC0 运动体态女性下肢".to_string()
                            }
                        },
                    }
                })
                .text_size(px(10.0))
                .text_color(text_muted()),
            ),
    );

    panel = panel.child(when(
        move || has_external_path(&external_recipe.get()),
        move || build_external_body_controls(external_controls.clone()),
    ));

    // 2. Animation & Transition
    let c_w1 = ctx.clone();
    let c_w2 = ctx.clone();
    let c_tr = ctx.clone();
    let r_tr = ctx.recipe;
    panel = panel.child(
        card()
            .child(card_title("过渡与动画"))
            .child(switch_row(
                "行走循环动画",
                move || c_w1.recipe.get().pose.animate_walk,
                move || c_w2.mutate(|rc| rc.pose.animate_walk = !rc.pose.animate_walk),
            ))
            .child(studio_slider(
                "动作过渡时长",
                0.0,
                1.2,
                move || r_tr.get().pose.transition_duration,
                |v| format!("{v:.2}s"),
                move |v| c_tr.mutate(|rc| rc.pose.transition_duration = v),
            )),
    );

    // 3. Joint Fine-Tuning with one-click reset
    let r_nonzero = ctx.recipe;
    let c_zero = ctx.clone();
    let c_kb = ctx.clone();
    let r_kb = ctx.recipe;
    let c_hs = ctx.clone();
    let r_hs = ctx.recipe;
    let c_ha = ctx.clone();
    let r_ha = ctx.recipe;
    panel = panel.child(
        card()
            .child(
                view()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .child(card_title("关节微调"))
                    .child(when(
                        move || {
                            let p = r_nonzero.get().pose;
                            p.knee_bend.abs() > 0.005
                                || p.hip_shift.abs() > 0.005
                                || p.heel_arch.abs() > 0.005
                        },
                        move || {
                            let cz = c_zero.clone();
                            action_button("归零", || false, move || {
                                cz.exec(|ctrl| ctrl.zero_pose_joints());
                            })
                        },
                    )),
            )
            .child(studio_slider(
                "屈膝幅度",
                0.0,
                1.0,
                move || r_kb.get().pose.knee_bend,
                |v| format!("{:.0}%", v * 100.0),
                move |v| c_kb.mutate(|rc| rc.pose.knee_bend = v),
            ))
            .child(studio_slider(
                "重心偏移",
                -1.0,
                1.0,
                move || r_hs.get().pose.hip_shift,
                |v| format!("{:+.0}%", v * 100.0),
                move |v| c_hs.mutate(|rc| rc.pose.hip_shift = v),
            ))
            .child(studio_slider(
                "高跟足弓",
                0.0,
                1.0,
                move || r_ha.get().pose.heel_arch,
                |v| format!("{:.0}%", v * 100.0),
                move |v| c_ha.mutate(|rc| rc.pose.heel_arch = v),
            )),
    );

    panel.child(ctx.wear.view())
}
