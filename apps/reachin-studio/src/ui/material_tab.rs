#[allow(unused_imports)]
use super::*;
#[allow(unused_imports)]
use super::{labels::*, widgets::*, ctx::*};

fn rgb_editor(
    ctx: StudioCtx,
    get: impl Fn(&Recipe) -> [f32; 3] + Copy + 'static,
    set: impl Fn(&StudioCtx, [f32; 3]) + Copy + 'static,
) -> impl IntoElement {
    let recipe = ctx.recipe;
    let mut row = view().flex_row().items_center().gap(px(8.0)).child(
        view()
            .w(px(22.0))
            .h(px(30.0))
            .rounded(px(5.0))
            .border(px(1.0))
            .border_color(rgba(0xffffff38))
            .bg(move || {
                let [r, g, b] = get(&recipe.get()).map(srgb_byte);
                rgb(u32::from_be_bytes([0, r, g, b]))
            }),
    );
    for (i, label) in ["R", "G", "B"].into_iter().enumerate() {
        let edit = ctx.clone();
        row = row.child(view().flex_1().child(studio_slider(
            label,
            0.0,
            255.0,
            move || srgb_byte(get(&recipe.get())[i]) as f32,
            |v| format!("{v:.0}"),
            move |v| {
                let mut color = get(&edit.recipe.get());
                color[i] = linear_channel(v);
                set(&edit, color);
            },
        )));
    }
    row
}

fn optional_color(
    ctx: StudioCtx,
    label: &'static str,
    get: fn(&Recipe) -> Option<[f32; 3]>,
    on_toggle: fn(&mut StudioController),
    on_set: fn(&mut StudioController, [f32; 3]),
    initial: [f32; 3],
) -> impl IntoElement {
    let recipe = ctx.recipe;
    let toggle = ctx.clone();
    view()
        .flex_col()
        .gap(px(5.0))
        .child(switch_row(
            label,
            move || get(&recipe.get()).is_some(),
            move || toggle.exec(on_toggle),
        ))
        .child(when(
            move || get(&recipe.get()).is_some(),
            move || {
                rgb_editor(
                    ctx.clone(),
                    move |rc| get(rc).unwrap_or(initial),
                    move |c, color| c.exec(|ctrl| on_set(ctrl, color)),
                )
            },
        ))
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum MaterialSubTab {
    Look,
    Yarn,
    Mechanics,
    Render,
}

impl MaterialSubTab {
    const ALL: [MaterialSubTab; 4] = [
        MaterialSubTab::Look,
        MaterialSubTab::Yarn,
        MaterialSubTab::Mechanics,
        MaterialSubTab::Render,
    ];

    fn label(self) -> &'static str {
        match self {
            MaterialSubTab::Look => "外观",
            MaterialSubTab::Yarn => "纱线",
            MaterialSubTab::Mechanics => "力学",
            MaterialSubTab::Render => "渲染",
        }
    }
}

fn highlight_control(
    ctx: &StudioCtx,
    label: &'static str,
    field: OpenPbrOverrideField,
    get: fn(&Recipe) -> Option<f32>,
    degrees: bool,
) -> impl IntoElement {
    let recipe = ctx.recipe;
    let toggle = ctx.clone();
    let slider = ctx.clone();
    view()
        .flex_col()
        .child(switch_row(
            label,
            move || get(&recipe.get()).is_some(),
            move || toggle.exec(|ctrl| ctrl.toggle_openpbr_override(field)),
        ))
        .child(when(
            move || get(&recipe.get()).is_some(),
            move || {
                let edit = slider.clone();
                components::stepper_slider(
                    label,
                    "",
                    0.0,
                    1.0,
                    0.01,
                    move || get(&recipe.get()).unwrap_or_default(),
                    move |v| {
                        if degrees {
                            format!("{:.1}°", v * 180.0)
                        } else {
                            format!("{:.0}%", v * 100.0)
                        }
                    },
                    move |v| edit.exec(|ctrl| ctrl.set_openpbr_override(field, v)),
                )
            },
        ))
}

pub(super) fn build_material_tab(ctx: StudioCtx, _openpbr_open: Signal<bool>) -> impl IntoElement {
    let subtab = signal(MaterialSubTab::Look);
    let expert_mode = signal(false);
    let active_comp = signal(0usize);

    let mut sub_seg = segmented_well().flex_1();
    for st in MaterialSubTab::ALL {
        sub_seg = sub_seg.child(seg_item(
            st.label(),
            move || subtab.get() == st,
            move || subtab.set(st),
        ));
    }

    let mode_toggle = action_button(
        "工程",
        move || expert_mode.get(),
        move || expert_mode.set(!expert_mode.get()),
    );

    // ── Sub-tab 1: Look (Weave, Craft Quick-Presets, Colors, Optical Controls) ──
    let ctx_look = ctx.clone();
    let look_body = move || {
        let ctx = ctx_look.clone();
        let mut weave_seg = segmented_well().w_full();
        for w in WeaveType::ALL {
            let c1 = ctx.clone();
            let c2 = ctx.clone();
            weave_seg = weave_seg.child(seg_item(
                weave_label(w),
                move || c1.recipe.get().textile.weave_type == w,
                move || c2.exec(|ctrl| ctrl.set_weave_type(w)),
            ));
        }

        let mut craft_grid = view().flex_row().flex_wrap().gap(px(5.0));
        for preset in &crate::industrial::YARN_CRAFT_PRESETS {
            let c_p = ctx.clone();
            let id = preset.id;
            craft_grid = craft_grid.child(
                view()
                    .tooltip(components::tip_box(preset.summary))
                    .child(action_button(preset.label, || false, move || {
                        c_p.exec(|ctrl| {
                            ctrl.apply_yarn_craft_preset(id);
                        });
                    })),
            );
        }

        let mut ref_grid = view().flex_row().flex_wrap().gap(px(5.0));
        for preset in &crate::industrial::REFERENCE_LOOK_PRESETS {
            let c_r = ctx.clone();
            let id = preset.id;
            ref_grid = ref_grid.child(
                view()
                    .tooltip(components::tip_box(preset.summary))
                    .child(action_button(preset.label, || false, move || {
                        c_r.exec(|ctrl| {
                            ctrl.apply_reference_look_preset(id);
                        });
                    })),
            );
        }

        let mut pattern_grid = view().flex_row().flex_wrap().gap(px(5.0));
        for pat in PatternType::ALL {
            let c_sel = ctx.clone();
            let c_set = ctx.clone();
            pattern_grid = pattern_grid.child(action_button(
                pattern_label(pat),
                move || c_sel.recipe.get().textile.pattern == pat,
                move || c_set.mutate(|rc| rc.textile.pattern = pat),
            ));
        }

        let r_pat_vis = ctx.recipe;
        let r_pat_s = ctx.recipe;
        let c_pat_s = ctx.clone();
        let r_pat_o = ctx.recipe;
        let c_pat_o = ctx.clone();
        let ctx_pat_col = ctx.clone();

        let mut yarn_row = view().flex_row().items_center().justify_between();
        for (label, linear) in YARN_COLORS {
            yarn_row = yarn_row.child(yarn_swatch(label, linear, ctx.clone()));
        }
        let mut skin_row = view().flex_row().items_center().justify_between();
        for (label, hex, linear) in SKIN_TONES {
            skin_row = skin_row.child(skin_swatch(label, hex, linear, ctx.clone()));
        }

        let c_link = ctx.clone();
        let c_d = ctx.clone();
        let r_d = ctx.recipe;
        let d_linked = ctx.denier_linked;
        let d_linked_hint = ctx.denier_linked;
        let transmission = ctx.clone();
        let c_o = ctx.clone();
        let r_o = ctx.recipe;
        let c_sh = ctx.clone();
        let r_sh = ctx.recipe;
        let r_m = ctx.recipe;
        let relief = ctx.clone();
        let variation = ctx.clone();

        view()
            .flex_col()
            .gap(px(9.0))
            .child(
                card()
                    .child(card_title("织法与工艺快选"))
                    .child(weave_seg)
                    .child(subtle_label("纱线工艺快捷预设（悬停查看说明）"))
                    .child(craft_grid)
                    .child(subtle_label("参考质感样板（一键复现）"))
                    .child(ref_grid),
            )
            .child(
                card()
                    .child(card_title("织物组织与提花"))
                    .child(pattern_grid)
                    .child(when(
                        move || r_pat_vis.get().textile.pattern != PatternType::None,
                        move || {
                            let c_ps = c_pat_s.clone();
                            let c_po = c_pat_o.clone();
                            let ctx_pc = ctx_pat_col.clone();
                            view()
                                .flex_col()
                                .gap(px(6.0))
                                .child(components::compact_pair_row(
                                    components::stepper_slider(
                                        "花型缩放",
                                        "提花/镂空花型的平铺密度比例",
                                        0.25,
                                        4.0,
                                        0.1,
                                        move || r_pat_s.get().textile.pattern_scale,
                                        |v| format!("{v:.2}×"),
                                        move |v| c_ps.mutate(|rc| rc.textile.pattern_scale = v),
                                    ),
                                    components::stepper_slider(
                                        "花型强度",
                                        "控制提花浮雕深度或镂空开孔混入比例",
                                        0.0,
                                        1.0,
                                        0.02,
                                        move || r_pat_o.get().textile.pattern_opacity,
                                        |v| format!("{:.0}%", v * 100.0),
                                        move |v| c_po.mutate(|rc| rc.textile.pattern_opacity = v),
                                    ),
                                ))
                                .child(optional_color(
                                    ctx_pc,
                                    "自定义花型纱线色",
                                    |rc| rc.textile.pattern_color,
                                    StudioController::toggle_pattern_color,
                                    StudioController::set_pattern_color,
                                    crate::controller::DEFAULT_PATTERN_COLOR,
                                ))
                        },
                    )),
            )
            .child(
                card()
                    .child(card_title("色彩与肤色"))
                    .child(subtle_label("纱线颜色"))
                    .child(yarn_row)
                    .child(rgb_editor(
                        ctx.clone(),
                        |rc| rc.textile.base_color,
                        |c, color| c.mutate(|rc| rc.textile.base_color = color),
                    ))
                    .child(optional_color(
                        ctx.clone(),
                        "渐变至袜口颜色",
                        |rc| rc.textile.top_color,
                        StudioController::toggle_top_color,
                        StudioController::set_top_color,
                        crate::controller::DEFAULT_TOP_COLOR,
                    ))
                    .child(subtle_label("人台肤色"))
                    .child(skin_row),
            )
            .child(
                card()
                    .child(card_title("光学外观"))
                    .child(switch_row(
                        "旦数随纱线联动",
                        move || d_linked.get(),
                        move || {
                            let next = !d_linked.get();
                            c_link.exec(|ctrl| ctrl.set_denier_linked(next));
                        },
                    ))
                    .child(components::stepper_slider(
                        "光学等效旦数",
                        "控制透肤吸收与厚度（手动拖动将切换为覆盖模式）",
                        5.0,
                        180.0,
                        1.0,
                        move || r_d.get().textile.denier,
                        format_denier,
                        move |v| c_d.exec(|ctrl| ctrl.set_manual_denier(v)),
                    ))
                    .child(
                        text(move || {
                            if d_linked_hint.get() {
                                "已联动 · 随组分/包覆结构实时更新成纱估算 D".to_owned()
                            } else {
                                "手动覆盖 · 拖动纱线参数不再改写光学旦数".to_owned()
                            }
                        })
                        .text_color(text_muted())
                        .text_size(px(10.0)),
                    )
                    .child(components::compact_pair_row(
                        components::stepper_slider(
                            "油光亮泽",
                            "控制涂层权重与高光锐度",
                            0.0,
                            1.0,
                            0.02,
                            move || r_o.get().textile.oiliness,
                            |v| format!("{:.0}%", v * 100.0),
                            move |v| c_o.mutate(|rc| rc.textile.oiliness = v),
                        ),
                        components::stepper_slider(
                            "微纤维丝光",
                            "控制 Charlie 绒光权重与掠射柔亮",
                            0.0,
                            1.0,
                            0.02,
                            move || r_sh.get().textile.sheen,
                            |v| format!("{:.0}%", v * 100.0),
                            move |v| c_sh.mutate(|rc| rc.textile.sheen = v),
                        ),
                    ))
                    .child(components::compact_pair_row(
                        components::stepper_slider(
                            "透肤敏感度",
                            "拉伸率对透肤指数的幂次敏感度",
                            0.2,
                            3.0,
                            0.05,
                            move || r_d.get().textile.stretch_power,
                            |v| format!("{v:.2}"),
                            move |v| transmission.mutate(|rc| rc.textile.stretch_power = v),
                        ),
                        components::stepper_slider(
                            "纤维起伏",
                            "微结构法线与高度凹凸强度",
                            0.0,
                            2.0,
                            0.05,
                            move || r_m.get().textile.fiber_relief,
                            |v| format!("{v:.2}×"),
                            move |v| relief.mutate(|rc| rc.textile.fiber_relief = v),
                        ),
                    ))
                    .child(components::stepper_slider(
                        "纱线不均度",
                        "沿线圈与周向的自然染色/捻度波动",
                        0.0,
                        1.0,
                        0.02,
                        move || r_m.get().textile.yarn_variation,
                        |v| format!("{:.0}%", v * 100.0),
                        move |v| variation.mutate(|rc| rc.textile.yarn_variation = v),
                    ))
                    .child(subtle_label("写实模式下默认启用单丝方向散射与聚合物光学耦合")),
            )
    };

    // ── Sub-tab 4: Render & OpenPBR 1.39 IR ──
    let ctx_render = ctx.clone();
    let render_body = move || {
        let ctx = ctx_render.clone();
        let preview = ctx.bundle_ui;
        let scattering = ctx.clone();
        let filtering = ctx.clone();
        let mut style_seg = segmented_well().w_full();
        for st in StyleProfile::ALL {
            let c1 = ctx.clone();
            let c2 = ctx.clone();
            style_seg = style_seg.child(seg_item(
                style_label(st),
                move || c1.recipe.get().style.profile == st,
                move || c2.mutate(|rc| rc.style.profile = st),
            ));
        }
        let mut debug_seg = segmented_well().w_full();
        let mut strain_seg = segmented_well().w_full();
        for dv in DebugViewMode::ALL {
            let c1 = ctx.clone();
            let c2 = ctx.clone();
            let button = seg_item(
                debug_label(dv),
                move || c1.recipe.get().style.debug_view == dv,
                move || c2.mutate(|rc| rc.style.debug_view = dv),
            );
            if dv.as_u32() >= 4 && dv.as_u32() <= 7 {
                strain_seg = strain_seg.child(button);
            } else {
                debug_seg = debug_seg.child(button);
            }
        }
        let r_npr_check = ctx.recipe;
        let c_npr = ctx.clone();
        let r_npr = ctx.recipe;
        let c_rim = ctx.clone();
        let r_rim = ctx.recipe;
        let c_dof = ctx.clone();
        let r_dof = ctx.recipe;
        let c_bloom = ctx.clone();
        let r_bloom = ctx.recipe;
        let c_fly = ctx.clone();
        let r_fly = ctx.recipe;
        let c_hdri_load = ctx.clone();
        let c_hdri_clear = ctx.clone();
        let r_hdri = ctx.hdri_name;
        let r_hdri_lbl = ctx.hdri_name;
        let r_hdri_rot = ctx.recipe;
        let c_hdri_rot = ctx.clone();
        let r_hdri_exp = ctx.recipe;
        let c_hdri_exp = ctx.clone();
        let c_fx_on = ctx.clone();
        let c_fx_off = ctx.clone();
        let c_coat_mode = ctx.clone();
        let c_coat_weight = ctx.clone();
        let r_coat = ctx.recipe;
        let c_coat_roughness_mode = ctx.clone();
        let c_coat_roughness = ctx.clone();
        let c_roughness_mode = ctx.clone();
        let c_roughness_value = ctx.clone();
        let r_roughness = ctx.recipe;
        let c_specular_mode = ctx.clone();
        let c_specular_weight = ctx.clone();
        let r_specular = ctx.recipe;
        let r1 = ctx.recipe;
        let r2 = ctx.recipe;
        let r3 = ctx.recipe;
        let r4 = ctx.recipe;
        let r5 = ctx.recipe;
        let r6 = ctx.recipe;
        let r7 = ctx.recipe;

        view()
            .flex_col()
            .gap(px(9.0))
            .child(
                card()
                    .child(card_title("纤维束散射 · 实验预览"))
                    .child(switch_row("分层反射与透射", move || preview.get().enabled,
                        move || scattering.toggle_bundle(false)))
                    .child(when(move || preview.get().enabled, move || {
                        let edit = filtering.clone();
                        switch_row("方向分布过滤", move || preview.get().filter,
                            move || edit.toggle_bundle(true))
                    }))
                    .child(text(move || preview.get().label()).text_size(px(11.0)).text_color(text_muted()))
                    .child(subtle_label("仅影响当前视口。需有效针织坐标，首次构建可能稍慢。")),
            )
            .child(
                card()
                    .child(card_title("渲染风格与调试"))
                    .child(style_seg)
                    .child(when(
                        move || r_npr_check.get().style.profile == StyleProfile::AnimeNpr,
                        move || {
                            let cn = c_npr.clone();
                            let rn = r_npr;
                            components::stepper_slider(
                                "色阶数 (NPR)",
                                "二次元透肤量化色阶",
                                2.0,
                                8.0,
                                1.0,
                                move || rn.get().style.npr_steps,
                                |v| format!("{:.0}", v.round()),
                                move |v| cn.mutate(|rc| rc.style.npr_steps = v.round()),
                            )
                        },
                    ))
                    .child(components::stepper_slider(
                        "轮廓光强度",
                        "掠射边缘逆光强化",
                        0.0,
                        1.0,
                        0.02,
                        move || r_rim.get().style.rim_strength,
                        |v| format!("{:.0}%", v * 100.0),
                        move |v| c_rim.mutate(|rc| rc.style.rim_strength = v),
                    ))
                    .child(subtle_label("调试视图"))
                    .child(debug_seg)
                    .child(subtle_label("织物应变 · 蓝 → 红  0.5× 至 2×  ·  剪切 −1 至 +1"))
                    .child(strain_seg),
            )
            .child(
                card()
                    .child(
                        view()
                            .flex_row()
                            .items_center()
                            .justify_between()
                            .child(card_title("影棚光学与后处理"))
                            .child(
                                view()
                                    .flex_row()
                                    .gap(px(4.0))
                                    .child(action_button("开启电影棚效", || false, move || {
                                        c_fx_on.exec(|ctrl| ctrl.set_movie_post_fx(true));
                                    }))
                                    .child(action_button("关闭后处理", || false, move || {
                                        c_fx_off.exec(|ctrl| ctrl.set_movie_post_fx(false));
                                    })),
                            ),
                    )
                    .child(components::stepper_slider(
                        "微距浅景深",
                        "仅在微距相机距离下生效（16 采样 Vogel 散景与前景防溢色）",
                        0.0,
                        1.0,
                        0.05,
                        move || r_dof.get().style.macro_dof,
                        |v| format!("{:.0}%", v * 100.0),
                        move |v| c_dof.mutate(|rc| rc.style.macro_dof = v),
                    ))
                    .child(components::compact_pair_row(
                        components::stepper_slider(
                            "高光柔辉",
                            "线性 HDR 软高光溢出（Bloom）",
                            0.0,
                            1.0,
                            0.05,
                            move || r_bloom.get().style.bloom_strength,
                            |v| format!("{:.0}%", v * 100.0),
                            move |v| c_bloom.mutate(|rc| rc.style.bloom_strength = v),
                        ),
                        components::stepper_slider(
                            "轮廓飞毛",
                            "双层外扩壳层微纤维剪影绒丝",
                            0.0,
                            1.0,
                            0.05,
                            move || r_fly.get().style.flyaway_fuzz,
                            |v| format!("{:.0}%", v * 100.0),
                            move |v| c_fly.mutate(|rc| rc.style.flyaway_fuzz = v),
                        ),
                    ))
                    .child(
                        view()
                            .flex_row()
                            .items_center()
                            .justify_between()
                            .child(
                                view()
                                    .flex_row()
                                    .gap(px(4.0))
                                    .child(action_button("加载 HDRI", || false, move || {
                                        c_hdri_load.open_hdri_dialog();
                                    }))
                                    .child(action_button("恢复内置", || false, move || {
                                        c_hdri_clear.clear_local_hdri();
                                    })),
                            )
                            .child(
                                text(move || r_hdri_lbl.get()
                                    .unwrap_or_else(|| "内置程序化影棚 IBL".to_owned()))
                                .text_size(px(10.5))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(text_muted()),
                            ),
                    )
                    .child(when(
                        move || r_hdri.get().is_some(),
                        move || {
                            let r_rot = r_hdri_rot;
                            let c_rot = c_hdri_rot.clone();
                            let r_exp = r_hdri_exp;
                            let c_exp = c_hdri_exp.clone();
                            components::compact_pair_row(
                                components::stepper_slider(
                                    "HDRI 旋转",
                                    "水平旋转外部影棚环境贴图",
                                    0.0,
                                    360.0,
                                    15.0,
                                    move || r_rot.get().style.env_hdri_rotation_deg,
                                    |v| format!("{v:.0}°"),
                                    move |v| c_rot.mutate(|rc| rc.style.env_hdri_rotation_deg = v),
                                ),
                                components::stepper_slider(
                                    "HDRI 曝光",
                                    "外部影棚环境光强度倍率",
                                    0.25,
                                    3.0,
                                    0.05,
                                    move || r_exp.get().style.env_hdri_exposure,
                                    |v| format!("{v:.2}x"),
                                    move |v| c_exp.mutate(|rc| rc.style.env_hdri_exposure = v),
                                ),
                            )
                        },
                    ))
                    .child(subtle_label("HDRI 为本地预览，不随配方导出；支持 8MP、128MiB 以内 RGBE/PFM"))
                    .child(subtle_label("HDR 双层透射、2048px PCSS 软阴影、RGB 次表面散射与 GGX 影棚 IBL 已默认启用")),
            )
            .child(
                card()
                    .child(card_title("基础涂层覆写"))
                    .child(switch_row(
                        "独立基础 PBR 涂层",
                        move || r_coat.get().textile.coat_weight_override.is_some(),
                        move || {
                            c_coat_mode.exec(|ctrl| {
                                ctrl.toggle_openpbr_override(OpenPbrOverrideField::CoatWeight)
                            });
                        },
                    ))
                    .child(subtle_label("关闭时随油光和织法；独立时仅调基础涂层权重"))
                    .child(when(
                        move || r_coat.get().textile.coat_weight_override.is_some(),
                        move || {
                            let edit = c_coat_weight.clone();
                            components::stepper_slider(
                                "基础涂层权重",
                                "",
                                0.0,
                                1.0,
                                0.02,
                                move || r_coat.get().textile.coat_weight_override.unwrap_or_default(),
                                |v| format!("{:.0}%", v * 100.0),
                                move |v| {
                                    edit.exec(|ctrl| {
                                        ctrl.set_openpbr_override(
                                            OpenPbrOverrideField::CoatWeight,
                                            v,
                                        )
                                    });
                                },
                            )
                        },
                    ))
                    .child(switch_row(
                        "独立涂层粗糙度",
                        move || r_coat.get().textile.coat_roughness_override.is_some(),
                        move || {
                            c_coat_roughness_mode.exec(|ctrl| {
                                ctrl.toggle_openpbr_override(OpenPbrOverrideField::CoatRoughness)
                            });
                        },
                    ))
                    .child(when(
                        move || r_coat.get().textile.coat_roughness_override.is_some(),
                        move || {
                            let edit = c_coat_roughness.clone();
                            components::stepper_slider(
                                "涂层粗糙度",
                                "",
                                0.0,
                                1.0,
                                0.02,
                                move || r_coat.get().textile.coat_roughness_override.unwrap_or_default(),
                                |v| format!("{v:.2}"),
                                move |v| {
                                    edit.exec(|ctrl| {
                                        ctrl.set_openpbr_override(
                                            OpenPbrOverrideField::CoatRoughness,
                                            v,
                                        )
                                    });
                                },
                            )
                        },
                    )),
            )
            .child(
                card()
                    .child(card_title("主高光粗糙度覆写"))
                    .child(switch_row(
                        "独立主高光粗糙度",
                        move || r_roughness.get().textile.specular_roughness_override.is_some(),
                        move || {
                            c_roughness_mode.exec(|ctrl| {
                                ctrl.toggle_openpbr_override(
                                    OpenPbrOverrideField::SpecularRoughness,
                                )
                            });
                        },
                    ))
                    .child(subtle_label("关闭时自动推导；开启后保留织纹和张力的局部调制"))
                    .child(when(
                        move || r_roughness.get().textile.specular_roughness_override.is_some(),
                        move || {
                            let edit = c_roughness_value.clone();
                            components::stepper_slider(
                                "主高光粗糙度",
                                "仅覆盖基础镜面反射粗糙度，不改变涂层、绒光或透肤",
                                0.0,
                                1.0,
                                0.02,
                                move || {
                                    r_roughness
                                        .get()
                                        .textile
                                        .specular_roughness_override
                                        .unwrap_or_default()
                                },
                                |v| format!("{v:.2}"),
                                move |v| {
                                    edit.exec(|ctrl| {
                                        ctrl.set_openpbr_override(
                                            OpenPbrOverrideField::SpecularRoughness,
                                            v,
                                        )
                                    });
                                },
                            )
                        },
                    )),
            )
            .child(
                card()
                    .child(card_title("主镜面反射权重"))
                    .child(switch_row(
                        "独立主镜面反射权重",
                        move || r_specular.get().textile.specular_weight_override.is_some(),
                        move || {
                            c_specular_mode.exec(|ctrl| {
                                ctrl.toggle_openpbr_override(OpenPbrOverrideField::SpecularWeight)
                            });
                        },
                    ))
                    .child(subtle_label("不改变透肤或涂层、绒光；NPR 人工高光不受此控制"))
                    .child(when(
                        move || r_specular.get().textile.specular_weight_override.is_some(),
                        move || {
                            let edit = c_specular_weight.clone();
                            components::stepper_slider(
                                "主镜面反射权重",
                                "",
                                0.0,
                                1.0,
                                0.02,
                                move || r_specular.get().textile.specular_weight_override.unwrap_or(1.0),
                                |v| format!("{:.0}%", v * 100.0),
                                move |v| {
                                    edit.exec(|ctrl| {
                                        ctrl.set_openpbr_override(
                                            OpenPbrOverrideField::SpecularWeight,
                                            v,
                                        )
                                    });
                                },
                            )
                        },
                    )),
            )
            .child(
                card()
                    .child(card_title("主高光与微结构"))
                    .child(highlight_control(
                        &ctx,
                        "各向异性",
                        OpenPbrOverrideField::Anisotropy,
                        |r| r.textile.anisotropy_override,
                        false,
                    ))
                    .child(highlight_control(
                        &ctx,
                        "纤维轴旋转",
                        OpenPbrOverrideField::AxisRotation,
                        |r| r.textile.axis_rotation_override,
                        true,
                    ))
                    .child(highlight_control(
                        &ctx,
                        "微法线强度",
                        OpenPbrOverrideField::MicroNormal,
                        |r| r.textile.micro_normal_override,
                        false,
                    ))
                    .child(highlight_control(
                        &ctx,
                        "粗糙度变化",
                        OpenPbrOverrideField::RoughnessVariation,
                        |r| r.textile.roughness_variation_override,
                        false,
                    ))
                    .child(subtle_label("关闭恢复自动值。Blender 旋转需开启针织方向并提供有效切线。")),
            )
            .child(
                card()
                    .child(card_title("OpenPBR 1.39 只读 IR"))
                    .child(openpbr_row("Base Roughness", move || {
                        format!(
                            "{:.2}",
                            OpenPbrSnapshot::from_recipe(&r1.get()).base_diffuse_roughness
                        )
                    }))
                    .child(openpbr_row("Spec Rough / Aniso", move || {
                        let m = OpenPbrSnapshot::from_recipe(&r2.get());
                        format!("{:.2} / {:.2}", m.specular_roughness, m.specular_roughness_anisotropy)
                    }))
                    .child(openpbr_row("Coat / Darkening", move || {
                        let m = OpenPbrSnapshot::from_recipe(&r3.get());
                        format!("{:.2} / {:.2}", m.coat_weight, m.coat_darkening)
                    }))
                    .child(openpbr_row("Fuzz / Roughness", move || {
                        let m = OpenPbrSnapshot::from_recipe(&r4.get());
                        format!("{:.2} / {:.2}", m.fuzz_weight, m.fuzz_roughness)
                    }))
                    .child(openpbr_row("Yarn IOR / Thin-Walled", move || {
                        let m = OpenPbrSnapshot::from_recipe(&r5.get());
                        format!(
                            "{:.2} / {}",
                            m.specular_ior,
                            if m.geometry_thin_walled { "ON" } else { "OFF" }
                        )
                    }))
                    .child(openpbr_row("Opacity", move || {
                        format!(
                            "{:.0}%",
                            OpenPbrSnapshot::from_recipe(&r6.get()).geometry_opacity * 100.0
                        )
                    }))
                    .child(openpbr_row("Beer-Lambert k / β", move || {
                        let m = OpenPbrSnapshot::from_recipe(&r7.get());
                        format!("{:.3} / {:.2}", m.absorption_k, m.fresnel_beta)
                    })),
            )
    };

    let ctx_yarn = ctx.clone();
    let ctx_mech = ctx.clone();

    view()
        .flex_col()
        .gap(px(9.0))
        .child(
            view()
                .flex_row()
                .items_center()
                .gap(px(6.0))
                .child(sub_seg)
                .child(mode_toggle),
        )
        .child(components::metric_kpi_strip(ctx))
        .child(when(move || subtab.get() == MaterialSubTab::Look, look_body))
        .child(when(
            move || subtab.get() == MaterialSubTab::Yarn,
            move || industrial_panel::build_yarn_subtab(ctx_yarn.clone(), active_comp, expert_mode),
        ))
        .child(when(
            move || subtab.get() == MaterialSubTab::Mechanics,
            move || industrial_panel::build_mechanics_subtab(ctx_mech.clone(), expert_mode),
        ))
        .child(when(
            move || subtab.get() == MaterialSubTab::Render,
            render_body,
        ))
}
