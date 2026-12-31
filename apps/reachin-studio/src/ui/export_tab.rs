#[allow(unused_imports)]
use super::*;
#[allow(unused_imports)]
use super::{labels::*, widgets::*, ctx::*};

fn build_render_budget_controls(ctx: StudioCtx) -> impl IntoElement {
    let recipe = ctx.recipe;
    let mut modes = segmented_well().w_full();
    for (name, request) in [
        ("关闭", None),
        ("原始", Some(RenderTriangleBudget::Original {})),
        ("4×", Some(RenderTriangleBudget::Fourfold {})),
        ("16×", Some(RenderTriangleBudget::Sixteenfold {})),
    ] {
        let select = ctx.clone();
        modes = modes.child(seg_item(
            name,
            move || recipe.get().export.render_triangle_budget == request,
            move || select.set_render_budget(request),
        ));
    }
    let target = ctx.render_budget_target;
    let error = ctx.render_budget_error;
    let change = ctx.clone();
    let submit = ctx.clone();
    let apply = ctx.clone();

    view()
        .flex_col()
        .gap(px(5.0))
        .child(subtle_label("静态 LOD0 面数预算"))
        .child(modes)
        .child(
            view()
                .flex_row()
                .items_center()
                .gap(px(5.0))
                .child(
                    view()
                        .flex_1()
                        .child(
                            input()
                                .w(px(118.0))
                                .h(px(26.0))
                                .px(px(5.0))
                                .rounded(px(5.0))
                                .bg(bg_well())
                                .border(px(1.0))
                                .border_color(border_subtle())
                                .text_size(px(11.0))
                                .text_color(text_primary())
                                .value(move || target.get())
                                .on_change(move |txt: &str| {
                                    change.set_render_budget_target(txt.to_owned());
                                })
                                .on_submit(move |txt: &str| submit.apply_custom_render_budget(txt)),
                        ),
                )
                .child(action_button(
                    "应用自定义",
                    move || matches!(
                        recipe.get().export.render_triangle_budget,
                        Some(RenderTriangleBudget::Custom { .. })
                    ),
                    move || apply.apply_custom_render_budget(&target.get()),
                )),
        )
        .child(
            text(move || format!(
                "当前已应用：{}",
                export_budget::selection_label(recipe.get().export.render_triangle_budget)
            ))
            .text_size(px(10.5))
            .text_color(text_secondary()),
        )
        .child(when(
            move || error.get().is_some(),
            move || text(move || error.get().unwrap_or_default())
                .text_size(px(10.5))
                .text_color(rgb(0xe3b36f)),
        ))
        .child(
            text("仅导出整套袜体的 LOD0 三角面（不含人台与配饰）。自定义输入 1–131072；是否可达以实际导出网格及回执为准。")
                .text_size(px(10.5))
                .text_color(text_muted()),
        )
        .child(
            text("实时预览、原始拟合、贴图、低阶 LOD 与动态解算不变；线性细分不恢复曲率或保证拟真质量。")
                .text_size(px(10.5))
                .text_color(text_muted()),
        )
}

pub(super) fn build_export_tab(ctx: StudioCtx) -> impl IntoElement {
    let mut panel = view().flex_col().gap(px(10.0));

    let c_n1 = ctx.clone();
    let c_n2 = ctx.clone();
    let c_n3 = ctx.clone();
    let c_n4 = ctx.clone();
    let c_fit_preview = ctx.clone();
    let c_fit_preview_change = ctx.clone();
    let c_fit_neutral = ctx.clone();
    let c_fit_neutral_change = ctx.clone();
    let mut res_seg = segmented_well().w_full();
    for res in EXPORT_RESOLUTIONS {
        let c1 = ctx.clone();
        let c2 = ctx.clone();
        res_seg = res_seg.child(seg_item(
            format!("{res}"),
            move || c1.recipe.get().export.macro_resolution == res,
            move || c2.mutate(|rc| rc.export.macro_resolution = res),
        ));
    }

    let c_optics_static_label = ctx.clone();
    let c_optics_static_change = ctx.clone();
    let c_optics_dynamic_label = ctx.clone();
    let c_optics_dynamic_change = ctx.clone();
    let optics_hint_recipe = ctx.recipe;
    let optics_hint_color = ctx.recipe;
    let c_sheen_label = ctx.clone();
    let c_sheen_toggle = ctx.clone();

    let c_topology_warn1 = ctx.clone();
    let c_topology_warn2 = ctx.clone();
    let c_topology_strict1 = ctx.clone();
    let c_topology_strict2 = ctx.clone();
    let c_display_label = ctx.clone();
    let c_display_toggle = ctx.clone();
    let c_exp = ctx.clone();
    let exporting = ctx.exporting;
    let status = ctx.export_status;

    panel = panel.child(
        card()
            .child(card_title("工程资产导出"))
            .child(
                text("包含蒙皮 GLB、SubD OBJ、OpenPBR 1.39 (.mtlx)、全套 PBR 贴图及 UE5 / Blender / Unity / Godot 模板。")
                    .text_size(px(10.5))
                    .text_color(text_muted()),
            )
            .child(subtle_label("法线规范"))
            .child(
                segmented_well()
                    .w_full()
                    .child(seg_item(
                        "DirectX (UE5)",
                        move || {
                            c_n1.recipe.get().export.normal_convention == NormalConvention::DirectX
                        },
                        move || {
                            c_n2.mutate(|rc| {
                                rc.export.normal_convention = NormalConvention::DirectX
                            })
                        },
                    ))
                    .child(seg_item(
                        "OpenGL (Blender)",
                        move || {
                            c_n3.recipe.get().export.normal_convention == NormalConvention::OpenGL
                        },
                        move || {
                            c_n4.mutate(|rc| {
                                rc.export.normal_convention = NormalConvention::OpenGL
                            })
                        },
                    )),
            )
            .child(subtle_label("导出贴合基准"))
            .child(
                segmented_well()
                    .w_full()
                    .child(seg_item(
                        "按预览形状",
                        move || {
                            c_fit_preview.recipe.get().export.fit_basis
                                == ExportFitBasis::PreviewShape
                        },
                        move || c_fit_preview_change.mutate(|rc| {
                            rc.export.fit_basis = ExportFitBasis::PreviewShape
                        }),
                    ))
                    .child(seg_item(
                        "匹配原人台",
                        move || {
                            c_fit_neutral.recipe.get().export.fit_basis
                                == ExportFitBasis::TargetNeutral
                        },
                        move || c_fit_neutral_change.mutate(|rc| {
                            rc.export.fit_basis = ExportFitBasis::TargetNeutral
                        }),
                    )),
            )
            .child(text("匹配原人台：导出时关闭解析压痕，预览和设计配方不变。仍需在目标体与姿态中检查穿插。").text_size(px(10.5)).text_color(text_muted()))
            .child(subtle_label("贴图分辨率"))
            .child(res_seg)
            .child(subtle_label("透明度方案"))
            .child(
                segmented_well()
                    .w_full()
                    .child(seg_item(
                        "静态（默认）",
                        move || !c_optics_static_label.recipe.get().export.optics_v1,
                        move || c_optics_static_change.mutate(|rc| rc.export.optics_v1 = false),
                    ))
                    .child(seg_item(
                        "Optics V1",
                        move || c_optics_dynamic_label.recipe.get().export.optics_v1,
                        move || c_optics_dynamic_change.mutate(|rc| rc.export.optics_v1 = true),
                    )),
            )
            .child(
                text(move || optics_export_hint(&optics_hint_recipe.get().export))
                    .text_size(px(10.5))
                    .text_color(move || {
                        if validate_optics_v1_resolution(&optics_hint_color.get().export).is_err() {
                            rgb(0xe3b36f)
                        } else {
                            text_muted()
                        }
                    }),
            )
            .child(switch_row(
                "GLB 绒光按权重",
                move || c_sheen_label.recipe.get().export.gltf_weighted_sheen,
                move || c_sheen_toggle.mutate(|rc| {
                    rc.export.gltf_weighted_sheen = !rc.export.gltf_weighted_sheen;
                }),
            ))
            .child(
                text("关闭沿用旧版 GLB；开启时将纱线丝光权重计入 glTF 绒光颜色。贴图、MaterialX 和 Blender 配套导入脚本不变。")
                    .text_size(px(10.5))
                    .text_color(text_muted()),
            )
            .child(build_render_budget_controls(ctx.clone()))
            .child(subtle_label("版型拓扑校验"))
            .child(
                segmented_well()
                    .w_full()
                    .child(seg_item(
                        "保留选定几何 / 提示",
                        move || !c_topology_warn1.recipe.get().export.require_style_topology,
                        move || c_topology_warn2.mutate(|rc| rc.export.require_style_topology = false),
                    ))
                    .child(seg_item(
                        "严格（不符拒绝）",
                        move || c_topology_strict1.recipe.get().export.require_style_topology,
                        move || c_topology_strict2.mutate(|rc| rc.export.require_style_topology = true),
                    )),
            )
            .child(switch_row(
                "附导出展示姿势与镜头",
                move || c_display_label.recipe.get().export.display_scene,
                move || c_display_toggle.mutate(|rc| {
                    rc.export.display_scene = !rc.export.display_scene;
                }),
            ))
            .child(text("另存静态姿势与当前镜头，不改变工程 GLB。人台不随包导出，布光仅作记录，不含动态解算。")
                .text_size(px(10.5))
                .text_color(text_muted()))
            .child(
                view()
                    .h(px(36.0))
                    .w_full()
                    .rounded(px(7.0))
                    .bg(move || {
                        if exporting.get() {
                            rgb(0x4d457c)
                        } else {
                            bg_accent()
                        }
                    })
                    .items_center()
                    .justify_center()
                    .cursor_pointer()
                    .on_press(move |_: &PressEvent| c_exp.open_export_dialog())
                    .child(
                        text(move || {
                            if exporting.get() {
                                "正在导出…"
                            } else {
                                "导出 GLB + PBR 资产包…"
                            }
                        })
                        .text_size(px(12.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(white()),
                    ),
            )
            .child(
                text(move || status.get())
                    .text_size(px(10.5))
                    .text_color(text_secondary()),
            ),
    );

    // 2. Recipe Load / Save
    let c_open = ctx.clone();
    let c_save = ctx.clone();
    let c_frozen = ctx.clone();
    panel = panel.child(
        card()
            .child(card_title("配方文件 (.rsk.json)"))
            .child(
                view()
                    .flex_row()
                    .gap(px(6.0))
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
                            .on_press(move |_: &PressEvent| c_open.open_recipe_dialog())
                            .child(
                                text("打开配方…")
                                    .text_size(px(11.0))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(text_primary()),
                            ),
                    )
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
                            .on_press(move |_: &PressEvent| c_save.save_recipe_dialog())
                            .child(
                                text("保存配方…")
                                    .text_size(px(11.0))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(text_primary()),
                            ),
                    ),
            )
            .child(
                view()
                    .items_center()
                    .justify_center()
                    .py(px(6.0))
                    .rounded(px(6.0))
                    .bg(bg_hover())
                    .border(px(1.0))
                    .border_color(border_subtle())
                    .cursor_pointer()
                    .on_press(move |_: &PressEvent| c_frozen.open_frozen_product_dialog())
                    .child(
                        text("导入冻结产品为编辑副本…")
                            .text_size(px(11.0))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(text_primary()),
                    ),
            )
            .child(
                text("冻结快照只读；保存为新配方，再打开配方即可恢复普通保存。")
                    .text_size(px(10.5))
                    .text_color(text_secondary()),
            ),
    );

    // 3. Mesh Budget Summary
    let detail = ctx.stats_detail;
    panel = panel.child(
        card()
            .child(
                view()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .child(card_title("模型面数预算"))
                    .child(
                        text("OpenPBR 1.39")
                            .text_size(px(10.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(bg_accent()),
                    ),
            )
            .child(
                text(move || detail.get())
                    .text_size(px(10.5))
                    .text_color(text_secondary()),
            ),
    );

    panel
}
