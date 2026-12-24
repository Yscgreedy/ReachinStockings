//! Studio `配饰` inspector tab: preset-decoupled free-form accessory authoring UI.

use nsh_core::prelude::*;
use reachin_core::{
    ACCESSORY_KITS, AccessoryAnchor, AccessoryItem, AccessoryKind, AccessoryMaterial,
    AccessoryMaterialPreset, CharmShape, HardwareShape, ParentSocket, StrapProfile, SymmetryMode,
    find_accessory_kit,
};

use super::ui::{
    StudioCtx, action_button, bg_accent, bg_accent_soft, bg_card, bg_hover, bg_well, border_subtle,
    card, card_title, seg_item, segmented_well, srgb_byte, studio_slider, subtle_label,
    switch_row, text_muted, text_primary, text_secondary,
};

fn sym_label(s: SymmetryMode) -> &'static str {
    match s {
        SymmetryMode::BothMirrored => "双腿",
        SymmetryMode::LeftOnly => "左腿",
        SymmetryMode::RightOnly => "右腿",
        SymmetryMode::WaistGlobal => "腰部",
    }
}

fn socket_label(s: ParentSocket) -> &'static str {
    match s {
        ParentSocket::Front => "前中",
        ParentSocket::Outer => "外侧",
        ParentSocket::Inner => "内侧",
        ParentSocket::Back => "后缝",
        ParentSocket::Bottom => "底部",
        ParentSocket::ClipFront => "前袜夹",
        ParentSocket::ClipBack => "后袜夹",
    }
}

fn strap_profile_label(p: StrapProfile) -> &'static str {
    match p {
        StrapProfile::Flat => "平带",
        StrapProfile::Rolled => "圆绳",
        StrapProfile::Piped => "滚边",
    }
}

fn hw_shape_label(s: HardwareShape) -> &'static str {
    match s {
        HardwareShape::ORing => "O 环",
        HardwareShape::DRing => "D 环",
        HardwareShape::HeartRing => "心形环",
        HardwareShape::PinBuckle => "针扣",
        HardwareShape::RivetStud => "铆钉",
    }
}

fn charm_label(c: CharmShape) -> &'static str {
    match c {
        CharmShape::PearlDrop => "珍珠",
        CharmShape::Heart => "爱心",
        CharmShape::Cross => "十字",
        CharmShape::Bell => "铃铛",
        CharmShape::Star => "五角星",
        CharmShape::Diamond => "菱钻",
    }
}

fn mat_preset_label(p: AccessoryMaterialPreset) -> &'static str {
    match p {
        AccessoryMaterialPreset::SilkSatin => "丝缎",
        AccessoryMaterialPreset::Velvet => "丝绒",
        AccessoryMaterialPreset::MatteLeather => "哑光皮",
        AccessoryMaterialPreset::PatentLeather => "漆皮",
        AccessoryMaterialPreset::LaceRibbon => "蕾丝",
        AccessoryMaterialPreset::Gold => "鎏金",
        AccessoryMaterialPreset::Silver => "亮银",
        AccessoryMaterialPreset::RoseGold => "玫瑰金",
        AccessoryMaterialPreset::Gunmetal => "枪灰",
        AccessoryMaterialPreset::PearlGem => "珍珠",
    }
}

fn kit_label(id: &str) -> &'static str {
    match id {
        "french_garter" => "法式吊袜带",
        "tech_harness_chain" => "机能腿环链",
        "lolita_frill_bow" => "洛丽塔花边结",
        "ballet_lacing" => "芭蕾交叉系带",
        _ => "配饰方案",
    }
}

const ACC_COLORS: [(&str, [f32; 3]); 7] = [
    ("黑", [0.05, 0.045, 0.055]),
    ("白", [0.89, 0.87, 0.90]),
    ("酒红", [0.24, 0.045, 0.075]),
    ("樱粉", [0.82, 0.50, 0.56]),
    ("鎏金", [0.94, 0.72, 0.34]),
    ("亮银", [0.88, 0.89, 0.92]),
    ("玫瑰金", [0.92, 0.62, 0.52]),
];

fn next_accessory_id(items: &[AccessoryItem]) -> String {
    let mut n = items.len() + 1;
    loop {
        let cand = format!("acc_{n}");
        if !items.iter().any(|i| i.id == cand) {
            return cand;
        }
        n += 1;
    }
}

fn update_selected(
    ctx: &StudioCtx,
    sel_id: &str,
    mut f: impl FnMut(&mut AccessoryItem) + 'static,
) {
    let target = sel_id.to_string();
    ctx.mutate(move |rc| {
        if let Some(item) = rc.accessories.iter_mut().find(|a| a.id == target) {
            f(item);
        }
    });
}

fn color_hex(linear: [f32; 3]) -> u32 {
    let [r, g, b] = linear.map(srgb_byte);
    u32::from_be_bytes([0, r, g, b])
}

/// Entry point for the 5th Inspector Tab (`配饰`).
pub(super) fn build_accessories_tab(
    ctx: StudioCtx,
    mat_slot_hardware: Signal<bool>,
) -> impl IntoElement {
    let mut panel = view().flex_col().gap(px(10.0));

    // 1. Preset Decoupling & Standalone Accessory Kits
    let keep_sig = ctx.keep_accessories_on_preset;
    let c_load = ctx.clone();
    let c_save = ctx.clone();
    let c_clear = ctx.clone();
    let mut kit_grid = view().flex_row().flex_wrap().gap(px(5.0));
    for info in ACCESSORY_KITS {
        let c = ctx.clone();
        let id = info.id;
        kit_grid = kit_grid.child(action_button(
            kit_label(id),
            || false,
            move || {
                if let Some(kit) = find_accessory_kit(id) {
                    let first = kit.accessories.first().map(|a| a.id.clone());
                    c.mutate(move |rc| rc.accessories = kit.accessories.clone());
                    c.select_accessory(first);
                    c.export_status
                        .set(format!("已应用配饰方案：{}", kit_label(id)));
                }
            },
        ));
    }
    panel = panel.child(
        card()
            .child(card_title("预设解耦与配饰方案"))
            .child(switch_row(
                "切换款式预设保留配饰",
                move || keep_sig.get(),
                move || keep_sig.set(!keep_sig.get()),
            ))
            .child(
                view()
                    .flex_row()
                    .gap(px(5.0))
                    .child(action_button("加载方案…", || false, move || {
                        c_load.open_accessory_kit_dialog();
                    }))
                    .child(action_button("保存方案…", || false, move || {
                        c_save.save_accessory_kit_dialog();
                    }))
                    .child(action_button("清空", || false, move || {
                        c_clear.mutate(|rc| rc.accessories.clear());
                        c_clear.select_accessory(None);
                    })),
            )
            .child(subtle_label("快捷起步包（仅替换配饰，不改丝袜）"))
            .child(kit_grid),
    );

    // 2. Quick-Add Free-Form Component Palette (All 8 primitives)
    let mut add_grid = view().flex_row().flex_wrap().gap(px(5.0));
    type PaletteEntry = (&'static str, fn() -> AccessoryKind, &'static str);
    let palette: [PaletteEntry; 8] = [
        ("+ 腿环", AccessoryKind::default_leg_strap, "腿环"),
        ("+ 吊袜带", AccessoryKind::default_garter_belt, "吊袜带"),
        ("+ 交叉系带", AccessoryKind::default_cross_lacing, "交叉系带"),
        ("+ 蝴蝶结", AccessoryKind::default_bow_ribbon, "蝴蝶结"),
        ("+ 金属扣", AccessoryKind::default_hardware, "金属扣"),
        ("+ 链条", AccessoryKind::default_chain_drape, "链条"),
        ("+ 荷叶边", AccessoryKind::default_lace_frill, "荷叶边"),
        ("+ 挂坠", AccessoryKind::default_charm, "挂坠"),
    ];
    for (btn_label, make_kind, item_name) in palette {
        let c = ctx.clone();
        add_grid = add_grid.child(action_button(btn_label, || false, move || {
            let new_id = next_accessory_id(&c.recipe.get().accessories);
            let id_clone = new_id.clone();
            let mut item = AccessoryItem::new(new_id, item_name, make_kind());
            // Auto-attach a fresh ornament to the currently selected accessory when helpful.
            if matches!(
                item.kind,
                AccessoryKind::BowRibbon { .. }
                    | AccessoryKind::Hardware { .. }
                    | AccessoryKind::Charm { .. }
            ) && let Some(sel) = c.selected_accessory.get()
                && c.recipe.get().accessories.iter().any(|a| a.id == sel)
            {
                let sock = match c
                    .recipe
                    .get()
                    .accessories
                    .iter()
                    .find(|a| a.id == sel)
                    .map(|a| &a.kind)
                {
                    Some(AccessoryKind::GarterBelt { .. }) => ParentSocket::ClipFront,
                    Some(AccessoryKind::Hardware { .. }) | Some(AccessoryKind::BowRibbon { .. }) => {
                        ParentSocket::Bottom
                    }
                    _ => ParentSocket::Front,
                };
                item.anchor = AccessoryAnchor::AttachTo {
                    parent_id: sel,
                    socket: sock,
                    offset_s: 0.0,
                    offset_theta_deg: 0.0,
                    normal_offset: 0.002,
                };
            }
            c.mutate(move |rc| rc.accessories.push(item.clone()));
            c.select_accessory(Some(id_clone));
            mat_slot_hardware.set(false);
        }));
    }
    panel = panel.child(
        card()
            .child(card_title("添加配饰组件"))
            .child(add_grid),
    );

    // 3. Reactive Layer Stack (`each`)
    let r_list = ctx.recipe;
    let sel_sig = ctx.selected_accessory;
    let ctx_row = ctx.clone();
    let count_recipe = ctx.recipe;
    panel = panel.child(
        card()
            .child(
                view()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .child(card_title("配饰图层"))
                    .child(
                        text(move || format!("{} 项", count_recipe.get().accessories.len()))
                            .text_size(px(10.0))
                            .text_color(text_muted()),
                    ),
            )
            .child(when(
                move || r_list.get().accessories.is_empty(),
                move || {
                    text("尚未添加配饰，点击上方按钮自由搭配。")
                        .text_size(px(10.5))
                        .text_color(text_muted())
                },
            ))
            .child(each(
                move || r_list.get().accessories,
                |item| item.id.clone(),
                move |item_sig, _idx_sig| {
                    let c_sel = ctx_row.clone();
                    let c_vis = ctx_row.clone();
                    let c_dup = ctx_row.clone();
                    let c_del = ctx_row.clone();
                    let is_child = move || {
                        matches!(item_sig.get().anchor, AccessoryAnchor::AttachTo { .. })
                    };
                    let is_active = move || sel_sig.get().as_deref() == Some(item_sig.get().id.as_str());
                    view()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .gap(px(5.0))
                        .px(px(7.0))
                        .py(px(5.0))
                        .rounded(px(6.0))
                        .bg(move || {
                            if is_active() {
                                bg_accent_soft()
                            } else {
                                bg_well()
                            }
                        })
                        .border(px(1.0))
                        .border_color(move || {
                            if is_active() {
                                bg_accent()
                            } else {
                                border_subtle()
                            }
                        })
                        .child(
                            view()
                                .flex_1()
                                .flex_row()
                                .items_center()
                                .gap(px(5.0))
                                .cursor_pointer()
                                .on_press(move |_: &PressEvent| {
                                    c_sel.select_accessory(Some(item_sig.get().id));
                                    mat_slot_hardware.set(false);
                                })
                                .child(
                                    text(move || if is_child() { "↳" } else { "" })
                                        .text_size(px(10.0))
                                        .text_color(text_muted()),
                                )
                                .child(
                                    view()
                                        .w(px(9.0))
                                        .h(px(9.0))
                                        .rounded(px(4.5))
                                        .bg(move || rgb(color_hex(item_sig.get().material.base_color)))
                                        .border(px(1.0))
                                        .border_color(border_subtle()),
                                )
                                .child(
                                    text(move || {
                                        let it = item_sig.get();
                                        format!("{} · {}", it.name, sym_label(it.symmetry))
                                    })
                                    .text_size(px(11.0))
                                    .text_color(move || {
                                        if item_sig.get().enabled {
                                            text_primary()
                                        } else {
                                            text_muted()
                                        }
                                    }),
                                ),
                        )
                        .child(
                            view()
                                .flex_row()
                                .items_center()
                                .gap(px(3.0))
                                .child(action_button(
                                    "显",
                                    move || item_sig.get().enabled,
                                    move || {
                                        let id = item_sig.get().id;
                                        update_selected(&c_vis, &id, |it| it.enabled = !it.enabled);
                                    },
                                ))
                                .child(action_button("复", || false, move || {
                                    let orig = item_sig.get();
                                    let new_id = next_accessory_id(&c_dup.recipe.get().accessories);
                                    let mut copy = orig;
                                    copy.id = new_id.clone();
                                    copy.name = format!("{} 副本", copy.name);
                                    c_dup.mutate(move |rc| rc.accessories.push(copy.clone()));
                                    c_dup.select_accessory(Some(new_id));
                                }))
                                .child(action_button("删", || false, move || {
                                    let id = item_sig.get().id;
                                    let id_cmp = id.clone();
                                    c_del.mutate(move |rc| rc.accessories.retain(|a| a.id != id));
                                    if c_del.selected_accessory.get().as_deref() == Some(id_cmp.as_str()) {
                                        let fallback = c_del.recipe.get().accessories.first().map(|a| a.id.clone());
                                        c_del.select_accessory(fallback);
                                    }
                                })),
                        )
                },
            )),
    );

    // 4. Contextual Inspector for the Currently Selected Accessory
    let sel_check = ctx.selected_accessory;
    let r_check = ctx.recipe;
    let ctx_insp = ctx.clone();
    panel = panel.child(when(
        move || {
            sel_check
                .get()
                .is_some_and(|id| r_check.get().accessories.iter().any(|a| a.id == id))
        },
        move || {
            let sid = sel_check.get().unwrap_or_default();
            build_selected_inspector(ctx_insp.clone(), sid, mat_slot_hardware)
        },
    ));

    panel
}

fn build_selected_inspector(
    ctx: StudioCtx,
    sel_id: String,
    mat_slot_hardware: Signal<bool>,
) -> impl IntoElement {
    let r = ctx.recipe;
    let sid_name = sel_id.clone();
    let get_item = {
        let sid = sel_id.clone();
        move || {
            r.get()
                .accessories
                .into_iter()
                .find(|a| a.id == sid)
                .unwrap_or_else(|| {
                    AccessoryItem::new(sid.clone(), "配饰", AccessoryKind::default_bow_ribbon())
                })
        }
    };

    // Anchor Mode Segmented Bar
    let g_anc = get_item.clone();
    let g_anc1 = g_anc.clone();
    let g_anc2 = g_anc.clone();
    let c_a0 = ctx.clone();
    let c_a1 = ctx.clone();
    let c_a2 = ctx.clone();
    let s_a0 = sel_id.clone();
    let s_a1 = sel_id.clone();
    let s_a2 = sel_id.clone();
    let anchor_seg = segmented_well()
        .w_full()
        .child(seg_item(
            "追踪袜口",
            move || matches!(g_anc().anchor, AccessoryAnchor::TrackWelt { .. }),
            move || {
                update_selected(&c_a0, &s_a0, |it| {
                    it.anchor = AccessoryAnchor::TrackWelt {
                        offset_s: -0.03,
                        theta_deg: 0.0,
                        normal_offset: 0.0,
                    };
                });
            },
        ))
        .child(seg_item(
            "自由位置",
            move || matches!(g_anc1().anchor, AccessoryAnchor::Surface { .. }),
            move || {
                update_selected(&c_a1, &s_a1, |it| {
                    it.anchor = AccessoryAnchor::Surface {
                        s: 0.60,
                        theta_deg: 0.0,
                        normal_offset: 0.0,
                    };
                });
            },
        ))
        .child(seg_item(
            "挂载父级",
            move || matches!(g_anc2().anchor, AccessoryAnchor::AttachTo { .. }),
            move || {
                let first_parent = c_a2
                    .recipe
                    .get()
                    .accessories
                    .iter()
                    .find(|a| a.id != s_a2)
                    .map(|a| a.id.clone());
                if let Some(pid) = first_parent {
                    update_selected(&c_a2, &s_a2, move |it| {
                        it.anchor = AccessoryAnchor::AttachTo {
                            parent_id: pid.clone(),
                            socket: ParentSocket::Front,
                            offset_s: 0.0,
                            offset_theta_deg: 0.0,
                            normal_offset: 0.002,
                        };
                    });
                }
            },
        ));

    // Symmetry Segmented Bar
    let mut sym_seg = segmented_well().w_full();
    for sym in SymmetryMode::ALL {
        let g = get_item.clone();
        let c = ctx.clone();
        let s = sel_id.clone();
        sym_seg = sym_seg.child(seg_item(
            sym_label(sym),
            move || g().symmetry == sym,
            move || update_selected(&c, &s, move |it| it.symmetry = sym),
        ));
    }

    // Anchor coordinates sliders
    let g_s = get_item.clone();
    let g_th = get_item.clone();
    let g_off = get_item.clone();
    let c_s = ctx.clone();
    let c_th = ctx.clone();
    let c_off = ctx.clone();
    let s_s = sel_id.clone();
    let s_th = sel_id.clone();
    let s_off = sel_id.clone();

    let g_sock_check = get_item.clone();
    let g_parent_item = get_item.clone();
    let r_parents = ctx.recipe;
    let c_parent_pick = ctx.clone();
    let s_parent_pick = sel_id.clone();
    let c_sock_when = ctx.clone();
    let s_sock_when = sel_id.clone();
    let g_sock_when = get_item.clone();

    let anchor_card = card()
        .child(
            text(move || {
                let it = r.get().accessories.into_iter().find(|a| a.id == sid_name);
                match it {
                    Some(a) => format!("定位与对称 · {}", a.name),
                    None => "定位与对称".to_string(),
                }
            })
            .text_size(px(11.5))
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(text_secondary()),
        )
        .child(anchor_seg)
        .child(when(
            move || matches!(g_sock_check().anchor, AccessoryAnchor::AttachTo { .. }),
            move || {
                let self_id = s_parent_pick.clone();
                let cp = c_parent_pick.clone();
                let sp = s_parent_pick.clone();
                let gp = g_parent_item.clone();
                let mut sock_row = view().flex_row().flex_wrap().gap(px(4.0));
                for sock in ParentSocket::ALL {
                    let g = g_sock_when.clone();
                    let c = c_sock_when.clone();
                    let s = s_sock_when.clone();
                    sock_row = sock_row.child(action_button(
                        socket_label(sock),
                        move || matches!(g().anchor, AccessoryAnchor::AttachTo { socket, .. } if socket == sock),
                        move || {
                            update_selected(&c, &s, move |it| {
                                if let AccessoryAnchor::AttachTo { socket, .. } = &mut it.anchor {
                                    *socket = sock;
                                }
                            });
                        },
                    ));
                }
                view()
                    .flex_col()
                    .gap(px(4.0))
                    .child(subtle_label("选择父级配饰"))
                    .child(each(
                        move || {
                            r_parents
                                .get()
                                .accessories
                                .into_iter()
                                .filter(|a| a.id != self_id)
                                .collect::<Vec<_>>()
                        },
                        |a| a.id.clone(),
                        move |cand_sig, _| {
                            let cp = cp.clone();
                            let sp = sp.clone();
                            let gp = gp.clone();
                            let is_sel = move || {
                                matches!(gp().anchor, AccessoryAnchor::AttachTo { ref parent_id, .. } if parent_id == &cand_sig.get().id)
                            };
                            let is_sel_bg = is_sel.clone();
                            let is_sel_tc = is_sel.clone();
                            view()
                                .px(px(8.0))
                                .py(px(4.0))
                                .rounded(px(5.0))
                                .border(px(1.0))
                                .border_color(move || if is_sel() { bg_accent() } else { border_subtle() })
                                .bg(move || if is_sel_bg() { bg_accent_soft() } else { bg_well() })
                                .cursor_pointer()
                                .on_press(move |_: &PressEvent| {
                                    let pid = cand_sig.get().id;
                                    update_selected(&cp, &sp, move |it| {
                                        if let AccessoryAnchor::AttachTo { parent_id, .. } = &mut it.anchor {
                                            *parent_id = pid.clone();
                                        }
                                    });
                                })
                                .child(
                                    text(move || cand_sig.get().name)
                                        .text_size(px(10.5))
                                        .text_color(move || if is_sel_tc() { rgb(0xffffff) } else { text_secondary() }),
                                )
                        },
                    ))
                    .child(subtle_label("父级挂点"))
                    .child(sock_row)
            },
        ))
        .child(studio_slider(
            "高度 / 偏移 (s)",
            -0.30,
            0.96,
            move || match g_s().anchor {
                AccessoryAnchor::Surface { s, .. } => s,
                AccessoryAnchor::TrackWelt { offset_s, .. } => offset_s,
                AccessoryAnchor::AttachTo { offset_s, .. } => offset_s,
            },
            |v| format!("{v:+.2}"),
            move |v| {
                update_selected(&c_s, &s_s, move |it| match &mut it.anchor {
                    AccessoryAnchor::Surface { s, .. } => *s = v.clamp(0.03, 0.96),
                    AccessoryAnchor::TrackWelt { offset_s, .. } => *offset_s = v.clamp(-0.35, 0.25),
                    AccessoryAnchor::AttachTo { offset_s, .. } => *offset_s = v.clamp(-0.25, 0.25),
                });
            },
        ))
        .child(studio_slider(
            "环绕角度 (θ)",
            -180.0,
            180.0,
            move || match g_th().anchor {
                AccessoryAnchor::Surface { theta_deg, .. } => theta_deg,
                AccessoryAnchor::TrackWelt { theta_deg, .. } => theta_deg,
                AccessoryAnchor::AttachTo { offset_theta_deg, .. } => offset_theta_deg,
            },
            |v| format!("{v:.0}°"),
            move |v| {
                update_selected(&c_th, &s_th, move |it| match &mut it.anchor {
                    AccessoryAnchor::Surface { theta_deg, .. } => *theta_deg = v,
                    AccessoryAnchor::TrackWelt { theta_deg, .. } => *theta_deg = v,
                    AccessoryAnchor::AttachTo { offset_theta_deg, .. } => *offset_theta_deg = v,
                });
            },
        ))
        .child(studio_slider(
            "贴合微距",
            -0.004,
            0.020,
            move || match g_off().anchor {
                AccessoryAnchor::Surface { normal_offset, .. }
                | AccessoryAnchor::TrackWelt { normal_offset, .. }
                | AccessoryAnchor::AttachTo { normal_offset, .. } => normal_offset,
            },
            |v| format!("{:.1}mm", v * 1000.0),
            move |v| {
                update_selected(&c_off, &s_off, move |it| match &mut it.anchor {
                    AccessoryAnchor::Surface { normal_offset, .. }
                    | AccessoryAnchor::TrackWelt { normal_offset, .. }
                    | AccessoryAnchor::AttachTo { normal_offset, .. } => *normal_offset = v,
                });
            },
        ))
        .child(subtle_label("对称模式"))
        .child(sym_seg);

    // Shape Card (contextual parameters for the selected AccessoryKind)
    let shape_card = build_shape_card(ctx.clone(), sel_id.clone(), get_item.clone());

    // Material Card (OpenPBR 1.0 + primary/hardware slot toggle)
    let mat_card = build_material_card(ctx, sel_id, get_item, mat_slot_hardware);

    view()
        .flex_col()
        .gap(px(10.0))
        .child(anchor_card)
        .child(shape_card)
        .child(mat_card)
}

fn build_shape_card(
    ctx: StudioCtx,
    sel_id: String,
    get_item: impl Fn() -> AccessoryItem + Clone + 'static,
) -> impl IntoElement {
    let g_kind = get_item.clone();
    let kind_body = move || {
        let cur = g_kind().kind;
        let g = get_item.clone();
        let c = ctx.clone();
        let s = sel_id.clone();
        match cur {
            AccessoryKind::LegStrap { .. } => {
                let (g1, g2, g3, g4) = (g.clone(), g.clone(), g.clone(), g.clone());
                let (c1, c2, c3, c4) = (c.clone(), c.clone(), c.clone(), c.clone());
                let (s1, s2, s3, s4) = (s.clone(), s.clone(), s.clone(), s.clone());
                let mut prof_seg = segmented_well().w_full();
                for p in StrapProfile::ALL {
                    let gp = g.clone();
                    let cp = c.clone();
                    let sp = s.clone();
                    prof_seg = prof_seg.child(seg_item(
                        strap_profile_label(p),
                        move || matches!(gp().kind, AccessoryKind::LegStrap { profile, .. } if profile == p),
                        move || update_selected(&cp, &sp, move |it| {
                            if let AccessoryKind::LegStrap { profile, .. } = &mut it.kind {
                                *profile = p;
                            }
                        }),
                    ));
                }
                view()
                    .flex_col()
                    .gap(px(7.0))
                    .child(prof_seg)
                    .child(studio_slider(
                        "带宽",
                        0.006,
                        0.055,
                        move || match g1().kind { AccessoryKind::LegStrap { width, .. } => width, _ => 0.018 },
                        |v| format!("{:.0}mm", v * 1000.0),
                        move |v| update_selected(&c1, &s1, move |it| {
                            if let AccessoryKind::LegStrap { width, .. } = &mut it.kind { *width = v; }
                        }),
                    ))
                    .child(studio_slider(
                        "厚度",
                        0.001,
                        0.008,
                        move || match g2().kind { AccessoryKind::LegStrap { thickness, .. } => thickness, _ => 0.0028 },
                        |v| format!("{:.1}mm", v * 1000.0),
                        move |v| update_selected(&c2, &s2, move |it| {
                            if let AccessoryKind::LegStrap { thickness, .. } = &mut it.kind { *thickness = v; }
                        }),
                    ))
                    .child(studio_slider(
                        "叠戴层数",
                        1.0,
                        3.0,
                        move || match g3().kind { AccessoryKind::LegStrap { layers, .. } => layers as f32, _ => 1.0 },
                        |v| format!("{:.0} 层", v.round()),
                        move |v| update_selected(&c3, &s3, move |it| {
                            if let AccessoryKind::LegStrap { layers, .. } = &mut it.kind { *layers = v.round() as u8; }
                        }),
                    ))
                    .child(studio_slider(
                        "勒肉强度",
                        0.0,
                        1.0,
                        move || match g4().kind { AccessoryKind::LegStrap { squish, .. } => squish, _ => 0.25 },
                        |v| format!("{:.0}%", v * 100.0),
                        move |v| update_selected(&c4, &s4, move |it| {
                            if let AccessoryKind::LegStrap { squish, .. } = &mut it.kind { *squish = v; }
                        }),
                    ))
            }
            AccessoryKind::GarterBelt { .. } => {
                let (g1, g2, g3, g4) = (g.clone(), g.clone(), g.clone(), g.clone());
                let (c1, c2, c3, c4) = (c.clone(), c.clone(), c.clone(), c.clone());
                let (s1, s2, s3, s4) = (s.clone(), s.clone(), s.clone(), s.clone());
                let mut cnt_seg = segmented_well().w_full();
                for n in [2u8, 4, 6] {
                    let gn = g.clone();
                    let cn = c.clone();
                    let sn = s.clone();
                    cnt_seg = cnt_seg.child(seg_item(
                        format!("{n} 条"),
                        move || matches!(gn().kind, AccessoryKind::GarterBelt { strap_count, .. } if strap_count == n),
                        move || update_selected(&cn, &sn, move |it| {
                            if let AccessoryKind::GarterBelt { strap_count, .. } = &mut it.kind { *strap_count = n; }
                        }),
                    ));
                }
                view()
                    .flex_col()
                    .gap(px(7.0))
                    .child(subtle_label("吊带数量"))
                    .child(cnt_seg)
                    .child(studio_slider(
                        "腰带高度",
                        0.80,
                        0.95,
                        move || match g1().kind { AccessoryKind::GarterBelt { waist_s, .. } => waist_s, _ => 0.87 },
                        |v| format!("{:.0}%", v * 100.0),
                        move |v| update_selected(&c1, &s1, move |it| {
                            if let AccessoryKind::GarterBelt { waist_s, .. } = &mut it.kind { *waist_s = v; }
                        }),
                    ))
                    .child(studio_slider(
                        "吊带宽度",
                        0.005,
                        0.024,
                        move || match g2().kind { AccessoryKind::GarterBelt { strap_width, .. } => strap_width, _ => 0.011 },
                        |v| format!("{:.0}mm", v * 1000.0),
                        move |v| update_selected(&c2, &s2, move |it| {
                            if let AccessoryKind::GarterBelt { strap_width, .. } = &mut it.kind { *strap_width = v; }
                        }),
                    ))
                    .child(switch_row(
                        "自动追踪袜口",
                        move || matches!(g3().kind, AccessoryKind::GarterBelt { track_welt: true, .. }),
                        move || update_selected(&c3, &s3, |it| {
                            if let AccessoryKind::GarterBelt { track_welt, .. } = &mut it.kind { *track_welt = !*track_welt; }
                        }),
                    ))
                    .child(switch_row(
                        "包含金属调节扣与袜夹",
                        move || matches!(g4().kind, AccessoryKind::GarterBelt { include_hardware: true, .. }),
                        move || update_selected(&c4, &s4, |it| {
                            if let AccessoryKind::GarterBelt { include_hardware, .. } = &mut it.kind { *include_hardware = !*include_hardware; }
                        }),
                    ))
            }
            AccessoryKind::CrossLacing { .. } => {
                let (g1, g2, g3, g4) = (g.clone(), g.clone(), g.clone(), g.clone());
                let (c1, c2, c3, c4) = (c.clone(), c.clone(), c.clone(), c.clone());
                let (s1, s2, s3, s4) = (s.clone(), s.clone(), s.clone(), s.clone());
                view()
                    .flex_col()
                    .gap(px(7.0))
                    .child(studio_slider(
                        "交叉圈数",
                        2.0,
                        10.0,
                        move || match g1().kind { AccessoryKind::CrossLacing { crossings, .. } => crossings as f32, _ => 5.0 },
                        |v| format!("{:.0} 组", v.round()),
                        move |v| update_selected(&c1, &s1, move |it| {
                            if let AccessoryKind::CrossLacing { crossings, .. } = &mut it.kind { *crossings = v.round() as u8; }
                        }),
                    ))
                    .child(studio_slider(
                        "展开角度",
                        20.0,
                        120.0,
                        move || match g2().kind { AccessoryKind::CrossLacing { span_deg, .. } => span_deg, _ => 58.0 },
                        |v| format!("{v:.0}°"),
                        move |v| update_selected(&c2, &s2, move |it| {
                            if let AccessoryKind::CrossLacing { span_deg, .. } = &mut it.kind { *span_deg = v; }
                        }),
                    ))
                    .child(studio_slider(
                        "丝带宽度",
                        0.004,
                        0.020,
                        move || match g3().kind { AccessoryKind::CrossLacing { ribbon_width, .. } => ribbon_width, _ => 0.009 },
                        |v| format!("{:.0}mm", v * 1000.0),
                        move |v| update_selected(&c3, &s3, move |it| {
                            if let AccessoryKind::CrossLacing { ribbon_width, .. } = &mut it.kind { *ribbon_width = v; }
                        }),
                    ))
                    .child(switch_row(
                        "包含金属气眼扣",
                        move || matches!(g4().kind, AccessoryKind::CrossLacing { include_eyelets: true, .. }),
                        move || update_selected(&c4, &s4, |it| {
                            if let AccessoryKind::CrossLacing { include_eyelets, .. } = &mut it.kind { *include_eyelets = !*include_eyelets; }
                        }),
                    ))
            }
            AccessoryKind::BowRibbon { .. } => {
                let (g1, g2, g3, g4) = (g.clone(), g.clone(), g.clone(), g.clone());
                let (c1, c2, c3, c4) = (c.clone(), c.clone(), c.clone(), c.clone());
                let (s1, s2, s3, s4) = (s.clone(), s.clone(), s.clone(), s.clone());
                view()
                    .flex_col()
                    .gap(px(7.0))
                    .child(studio_slider(
                        "蝶环宽度",
                        0.012,
                        0.068,
                        move || match g1().kind { AccessoryKind::BowRibbon { loop_width, .. } => loop_width, _ => 0.028 },
                        |v| format!("{:.0}mm", v * 1000.0),
                        move |v| update_selected(&c1, &s1, move |it| {
                            if let AccessoryKind::BowRibbon { loop_width, .. } = &mut it.kind { *loop_width = v; }
                        }),
                    ))
                    .child(studio_slider(
                        "饱满度",
                        0.005,
                        0.028,
                        move || match g2().kind { AccessoryKind::BowRibbon { loop_puff, .. } => loop_puff, _ => 0.013 },
                        |v| format!("{:.0}mm", v * 1000.0),
                        move |v| update_selected(&c2, &s2, move |it| {
                            if let AccessoryKind::BowRibbon { loop_puff, .. } = &mut it.kind { *loop_puff = v; }
                        }),
                    ))
                    .child(studio_slider(
                        "飘带长度",
                        0.0,
                        0.12,
                        move || match g3().kind { AccessoryKind::BowRibbon { tail_length, .. } => tail_length, _ => 0.048 },
                        |v| format!("{:.0}mm", v * 1000.0),
                        move |v| update_selected(&c3, &s3, move |it| {
                            if let AccessoryKind::BowRibbon { tail_length, .. } = &mut it.kind { *tail_length = v; }
                        }),
                    ))
                    .child(switch_row(
                        "双层蝶环",
                        move || matches!(g4().kind, AccessoryKind::BowRibbon { double_layer: true, .. }),
                        move || update_selected(&c4, &s4, |it| {
                            if let AccessoryKind::BowRibbon { double_layer, .. } = &mut it.kind { *double_layer = !*double_layer; }
                        }),
                    ))
            }
            AccessoryKind::Hardware { .. } => {
                let (g1, g2, g3) = (g.clone(), g.clone(), g.clone());
                let (c1, c2, c3) = (c.clone(), c.clone(), c.clone());
                let (s1, s2, s3) = (s.clone(), s.clone(), s.clone());
                let mut sh_row = view().flex_row().flex_wrap().gap(px(4.0));
                for sh in HardwareShape::ALL {
                    let gs = g.clone();
                    let cs = c.clone();
                    let ss = s.clone();
                    sh_row = sh_row.child(action_button(
                        hw_shape_label(sh),
                        move || matches!(gs().kind, AccessoryKind::Hardware { shape, .. } if shape == sh),
                        move || update_selected(&cs, &ss, move |it| {
                            if let AccessoryKind::Hardware { shape, .. } = &mut it.kind { *shape = sh; }
                        }),
                    ));
                }
                view()
                    .flex_col()
                    .gap(px(7.0))
                    .child(sh_row)
                    .child(studio_slider(
                        "尺寸半径",
                        0.006,
                        0.038,
                        move || match g1().kind { AccessoryKind::Hardware { radius, .. } => radius, _ => 0.015 },
                        |v| format!("{:.0}mm", v * 1000.0),
                        move |v| update_selected(&c1, &s1, move |it| {
                            if let AccessoryKind::Hardware { radius, .. } = &mut it.kind { *radius = v; }
                        }),
                    ))
                    .child(studio_slider(
                        "线材粗细",
                        0.001,
                        0.006,
                        move || match g2().kind { AccessoryKind::Hardware { tube_radius, .. } => tube_radius, _ => 0.0024 },
                        |v| format!("{:.1}mm", v * 1000.0),
                        move |v| update_selected(&c2, &s2, move |it| {
                            if let AccessoryKind::Hardware { tube_radius, .. } = &mut it.kind { *tube_radius = v; }
                        }),
                    ))
                    .child(studio_slider(
                        "旋转倾角",
                        -90.0,
                        90.0,
                        move || match g3().kind { AccessoryKind::Hardware { tilt_deg, .. } => tilt_deg, _ => 0.0 },
                        |v| format!("{v:.0}°"),
                        move |v| update_selected(&c3, &s3, move |it| {
                            if let AccessoryKind::Hardware { tilt_deg, .. } = &mut it.kind { *tilt_deg = v; }
                        }),
                    ))
            }
            AccessoryKind::ChainDrape { .. } => {
                let (g1, g2, g3, g4) = (g.clone(), g.clone(), g.clone(), g.clone());
                let (c1, c2, c3, c4) = (c.clone(), c.clone(), c.clone(), c.clone());
                let (s1, s2, s3, s4) = (s.clone(), s.clone(), s.clone(), s.clone());
                view()
                    .flex_col()
                    .gap(px(7.0))
                    .child(switch_row(
                        "环绕整周（脚链/腿链）",
                        move || matches!(g1().kind, AccessoryKind::ChainDrape { full_wrap: true, .. }),
                        move || update_selected(&c1, &s1, |it| {
                            if let AccessoryKind::ChainDrape { full_wrap, .. } = &mut it.kind { *full_wrap = !*full_wrap; }
                        }),
                    ))
                    .child(studio_slider(
                        "下垂弧度",
                        0.0,
                        0.10,
                        move || match g2().kind { AccessoryKind::ChainDrape { sag, .. } => sag, _ => 0.032 },
                        |v| format!("{:.0}mm", v * 1000.0),
                        move |v| update_selected(&c2, &s2, move |it| {
                            if let AccessoryKind::ChainDrape { sag, .. } = &mut it.kind { *sag = v; }
                        }),
                    ))
                    .child(studio_slider(
                        "链节数量",
                        8.0,
                        48.0,
                        move || match g3().kind { AccessoryKind::ChainDrape { link_count, .. } => link_count as f32, _ => 20.0 },
                        |v| format!("{:.0} 节", v.round()),
                        move |v| update_selected(&c3, &s3, move |it| {
                            if let AccessoryKind::ChainDrape { link_count, .. } = &mut it.kind { *link_count = v.round() as u16; }
                        }),
                    ))
                    .child(studio_slider(
                        "链条粗细",
                        0.001,
                        0.004,
                        move || match g4().kind { AccessoryKind::ChainDrape { thickness, .. } => thickness, _ => 0.0017 },
                        |v| format!("{:.1}mm", v * 1000.0),
                        move |v| update_selected(&c4, &s4, move |it| {
                            if let AccessoryKind::ChainDrape { thickness, .. } = &mut it.kind { *thickness = v; }
                        }),
                    ))
            }
            AccessoryKind::LaceFrill { .. } => {
                let (g1, g2, g3, g4) = (g.clone(), g.clone(), g.clone(), g.clone());
                let (c1, c2, c3, c4) = (c.clone(), c.clone(), c.clone(), c.clone());
                let (s1, s2, s3, s4) = (s.clone(), s.clone(), s.clone(), s.clone());
                view()
                    .flex_col()
                    .gap(px(7.0))
                    .child(studio_slider(
                        "花边宽度",
                        0.015,
                        0.085,
                        move || match g1().kind { AccessoryKind::LaceFrill { width, .. } => width, _ => 0.034 },
                        |v| format!("{:.0}mm", v * 1000.0),
                        move |v| update_selected(&c1, &s1, move |it| {
                            if let AccessoryKind::LaceFrill { width, .. } = &mut it.kind { *width = v; }
                        }),
                    ))
                    .child(studio_slider(
                        "褶皱波数",
                        8.0,
                        36.0,
                        move || match g2().kind { AccessoryKind::LaceFrill { pleats, .. } => pleats as f32, _ => 18.0 },
                        |v| format!("{:.0} 褶", v.round()),
                        move |v| update_selected(&c2, &s2, move |it| {
                            if let AccessoryKind::LaceFrill { pleats, .. } = &mut it.kind { *pleats = v.round() as u16; }
                        }),
                    ))
                    .child(studio_slider(
                        "外翻张角",
                        0.0,
                        60.0,
                        move || match g3().kind { AccessoryKind::LaceFrill { flare_deg, .. } => flare_deg, _ => 28.0 },
                        |v| format!("{v:.0}°"),
                        move |v| update_selected(&c3, &s3, move |it| {
                            if let AccessoryKind::LaceFrill { flare_deg, .. } = &mut it.kind { *flare_deg = v; }
                        }),
                    ))
                    .child(studio_slider(
                        "层数",
                        1.0,
                        2.0,
                        move || match g4().kind { AccessoryKind::LaceFrill { layers, .. } => layers as f32, _ => 1.0 },
                        |v| format!("{:.0} 层", v.round()),
                        move |v| update_selected(&c4, &s4, move |it| {
                            if let AccessoryKind::LaceFrill { layers, .. } = &mut it.kind { *layers = v.round() as u8; }
                        }),
                    ))
            }
            AccessoryKind::Charm { .. } => {
                let (g1, g2) = (g.clone(), g.clone());
                let (c1, c2) = (c.clone(), c.clone());
                let (s1, s2) = (s.clone(), s.clone());
                let mut ch_row = view().flex_row().flex_wrap().gap(px(4.0));
                for ch in CharmShape::ALL {
                    let gc = g.clone();
                    let cc = c.clone();
                    let sc = s.clone();
                    ch_row = ch_row.child(action_button(
                        charm_label(ch),
                        move || matches!(gc().kind, AccessoryKind::Charm { shape, .. } if shape == ch),
                        move || update_selected(&cc, &sc, move |it| {
                            if let AccessoryKind::Charm { shape, .. } = &mut it.kind { *shape = ch; }
                        }),
                    ));
                }
                view()
                    .flex_col()
                    .gap(px(7.0))
                    .child(ch_row)
                    .child(studio_slider(
                        "挂坠尺寸",
                        0.005,
                        0.028,
                        move || match g1().kind { AccessoryKind::Charm { size, .. } => size, _ => 0.011 },
                        |v| format!("{:.0}mm", v * 1000.0),
                        move |v| update_selected(&c1, &s1, move |it| {
                            if let AccessoryKind::Charm { size, .. } = &mut it.kind { *size = v; }
                        }),
                    ))
                    .child(studio_slider(
                        "垂挂长度",
                        0.005,
                        0.055,
                        move || match g2().kind { AccessoryKind::Charm { drop_length, .. } => drop_length, _ => 0.018 },
                        |v| format!("{:.0}mm", v * 1000.0),
                        move |v| update_selected(&c2, &s2, move |it| {
                            if let AccessoryKind::Charm { drop_length, .. } = &mut it.kind { *drop_length = v; }
                        }),
                    ))
            }
        }
    };

    card().child(card_title("形态参数")).child(kind_body())
}

fn build_material_card(
    ctx: StudioCtx,
    sel_id: String,
    get_item: impl Fn() -> AccessoryItem + Clone + 'static,
    mat_slot_hardware: Signal<bool>,
) -> impl IntoElement {
    let g_comp = get_item.clone();
    let get_mat = {
        let g = get_item.clone();
        move || {
            let it = g();
            if mat_slot_hardware.get() && it.kind.is_compound() {
                it.effective_hardware_material()
            } else {
                it.material
            }
        }
    };

    let mut preset_row = view().flex_row().flex_wrap().gap(px(4.0));
    for mp in AccessoryMaterialPreset::ALL {
        let gm = get_mat.clone();
        let c = ctx.clone();
        let s = sel_id.clone();
        preset_row = preset_row.child(action_button(
            mat_preset_label(mp),
            move || gm().preset == mp,
            move || {
                let use_hw = mat_slot_hardware.get();
                update_selected(&c, &s, move |it| {
                    let m = AccessoryMaterial::from_preset(mp);
                    if use_hw && it.kind.is_compound() {
                        it.hardware_material = Some(m);
                    } else {
                        it.material = m;
                    }
                });
            },
        ));
    }

    let mut swatch_row = view().flex_row().flex_wrap().gap(px(6.0));
    for (label, col) in ACC_COLORS {
        let c = ctx.clone();
        let s = sel_id.clone();
        let hex = color_hex(col);
        swatch_row = swatch_row.child(
            view()
                .flex_col()
                .items_center()
                .gap(px(2.0))
                .cursor_pointer()
                .on_press(move |_: &PressEvent| {
                    let use_hw = mat_slot_hardware.get();
                    update_selected(&c, &s, move |it| {
                        if use_hw && it.kind.is_compound() {
                            let mut hw = it.effective_hardware_material();
                            hw.base_color = col;
                            it.hardware_material = Some(hw);
                        } else {
                            it.material.base_color = col;
                        }
                    });
                })
                .child(
                    view()
                        .w(px(20.0))
                        .h(px(20.0))
                        .rounded(px(10.0))
                        .bg(rgb(hex))
                        .border(px(1.5))
                        .border_color(border_subtle()),
                )
                .child(text(label).text_size(px(9.0)).text_color(text_muted())),
        );
    }

    let (gm1, gm2, gm3, gm4) = (get_mat.clone(), get_mat.clone(), get_mat.clone(), get_mat);
    let (c1, c2, c3, c4) = (ctx.clone(), ctx.clone(), ctx.clone(), ctx.clone());
    let (s1, s2, s3, s4) = (sel_id.clone(), sel_id.clone(), sel_id.clone(), sel_id.clone());

    view()
        .flex_col()
        .rounded(px(9.0))
        .bg(bg_card())
        .border(px(1.0))
        .border_color(border_subtle())
        .p(px(11.0))
        .gap(px(8.0))
        .child(card_title("独立 OpenPBR 材质"))
        .child(when(
            move || g_comp().kind.is_compound(),
            move || {
                segmented_well()
                    .w_full()
                    .child(seg_item(
                        "主体材质",
                        move || !mat_slot_hardware.get(),
                        move || mat_slot_hardware.set(false),
                    ))
                    .child(seg_item(
                        "五金辅材",
                        move || mat_slot_hardware.get(),
                        move || mat_slot_hardware.set(true),
                    ))
            },
        ))
        .child(preset_row)
        .child(swatch_row)
        .child(studio_slider(
            "金属度",
            0.0,
            1.0,
            move || gm1().metalness,
            |v| format!("{:.0}%", v * 100.0),
            move |v| {
                let use_hw = mat_slot_hardware.get();
                update_selected(&c1, &s1, move |it| {
                    if use_hw && it.kind.is_compound() {
                        let mut hw = it.effective_hardware_material();
                        hw.metalness = v;
                        it.hardware_material = Some(hw);
                    } else {
                        it.material.metalness = v;
                    }
                });
            },
        ))
        .child(studio_slider(
            "粗糙度",
            0.04,
            1.0,
            move || gm2().roughness,
            |v| format!("{:.2}", v),
            move |v| {
                let use_hw = mat_slot_hardware.get();
                update_selected(&c2, &s2, move |it| {
                    if use_hw && it.kind.is_compound() {
                        let mut hw = it.effective_hardware_material();
                        hw.roughness = v;
                        it.hardware_material = Some(hw);
                    } else {
                        it.material.roughness = v;
                    }
                });
            },
        ))
        .child(studio_slider(
            "清漆光泽",
            0.0,
            1.0,
            move || gm3().coat_weight,
            |v| format!("{:.0}%", v * 100.0),
            move |v| {
                let use_hw = mat_slot_hardware.get();
                update_selected(&c3, &s3, move |it| {
                    if use_hw && it.kind.is_compound() {
                        let mut hw = it.effective_hardware_material();
                        hw.coat_weight = v;
                        it.hardware_material = Some(hw);
                    } else {
                        it.material.coat_weight = v;
                    }
                });
            },
        ))
        .child(studio_slider(
            "丝绒柔光",
            0.0,
            1.0,
            move || gm4().fuzz_weight,
            |v| format!("{:.0}%", v * 100.0),
            move |v| {
                let use_hw = mat_slot_hardware.get();
                update_selected(&c4, &s4, move |it| {
                    if use_hw && it.kind.is_compound() {
                        let mut hw = it.effective_hardware_material();
                        hw.fuzz_weight = v;
                        it.hardware_material = Some(hw);
                    } else {
                        it.material.fuzz_weight = v;
                    }
                });
            },
        ))
        .child(
            view()
                .flex_row()
                .items_center()
                .justify_between()
                .bg(bg_hover())
                .px(px(7.0))
                .py(px(3.5))
                .rounded(px(5.0))
                .child(text("改色 / 改光泽即时生效，无需重建网格").text_size(px(9.5)).text_color(text_muted())),
        )
}
