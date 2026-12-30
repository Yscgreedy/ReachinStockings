#[allow(unused_imports)]
use super::*;
#[allow(unused_imports)]
use super::{labels::*, ctx::*};

// ── Reusable Studio UI Primitives ─────────────────────────────────────────────

pub(crate) fn card() -> View {
    view()
        .flex_col()
        .gap(px(9.0))
        .p(px(11.0))
        .rounded(px(9.0))
        .bg(bg_card())
        .border(px(1.0))
        .border_color(border_subtle())
}

pub(crate) fn card_title(label: &'static str) -> impl IntoElement {
    text(label)
        .text_size(px(11.5))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(text_secondary())
}

pub(crate) fn subtle_label(label: &'static str) -> impl IntoElement {
    text(label)
        .text_size(px(10.5))
        .font_weight(FontWeight::MEDIUM)
        .text_color(text_muted())
}

pub(crate) fn segmented_well() -> View {
    view()
        .flex_row()
        .items_center()
        .gap(px(2.0))
        .p(px(2.5))
        .rounded(px(7.0))
        .bg(bg_well())
        .border(px(1.0))
        .border_color(border_subtle())
}

pub(crate) fn seg_item(
    label: impl Into<SharedString>,
    active: impl Fn() -> bool + 'static,
    on_click: impl Fn() + 'static,
) -> impl IntoElement {
    let label = label.into();
    let active = Rc::new(active);
    let a1 = active.clone();
    let a2 = active;
    view()
        .flex_1()
        .items_center()
        .justify_center()
        .px(px(6.0))
        .py(px(4.5))
        .rounded(px(5.0))
        .bg(move || if a1() { bg_accent() } else { rgba(0x00000000) })
        .cursor_pointer()
        .on_press(move |_: &PressEvent| on_click())
        .child(
            text(label)
                .text_size(px(11.0))
                .font_weight(FontWeight::MEDIUM)
                .text_color(move || if a2() { rgb(0xffffff) } else { text_secondary() }),
        )
}

pub(crate) fn compact_seg_item(
    label: impl Into<SharedString>,
    active: impl Fn() -> bool + 'static,
    on_click: impl Fn() + 'static,
) -> impl IntoElement {
    let label = label.into();
    let active = Rc::new(active);
    let a1 = active.clone();
    let a2 = active;
    view()
        .items_center()
        .justify_center()
        .px(px(8.0))
        .py(px(3.5))
        .rounded(px(5.0))
        .bg(move || if a1() { bg_accent() } else { rgba(0x00000000) })
        .cursor_pointer()
        .on_press(move |_: &PressEvent| on_click())
        .child(
            text(label)
                .text_size(px(11.0))
                .font_weight(FontWeight::MEDIUM)
                .text_color(move || if a2() { rgb(0xffffff) } else { text_secondary() }),
        )
}

pub(crate) fn action_button(
    label: impl Into<SharedString>,
    active: impl Fn() -> bool + 'static,
    on_click: impl Fn() + 'static,
) -> impl IntoElement {
    let label = label.into();
    let active = Rc::new(active);
    let a1 = active.clone();
    let a2 = active.clone();
    let a3 = active;
    view()
        .px(px(9.0))
        .py(px(4.5))
        .rounded(px(6.0))
        .border(px(1.0))
        .border_color(move || if a1() { bg_accent() } else { border_subtle() })
        .bg(move || if a2() { bg_accent_soft() } else { bg_hover() })
        .cursor_pointer()
        .on_press(move |_: &PressEvent| on_click())
        .child(
            text(label)
                .text_size(px(11.0))
                .font_weight(FontWeight::MEDIUM)
                .text_color(move || if a3() { rgb(0xffffff) } else { text_primary() }),
        )
}

pub(crate) fn preset_chip(
    label: &'static str,
    dot_hex: u32,
    active: impl Fn() -> bool + 'static,
    on_click: impl Fn() + 'static,
) -> impl IntoElement {
    let active = Rc::new(active);
    let a1 = active.clone();
    let a2 = active.clone();
    let a3 = active;
    view()
        .flex_row()
        .items_center()
        .gap(px(5.0))
        .px(px(8.0))
        .py(px(5.0))
        .rounded(px(6.0))
        .border(px(1.0))
        .border_color(move || if a1() { bg_accent() } else { border_subtle() })
        .bg(move || if a2() { bg_accent_soft() } else { bg_well() })
        .cursor_pointer()
        .on_press(move |_: &PressEvent| on_click())
        .child(
            view()
                .w(px(9.0))
                .h(px(9.0))
                .rounded(px(4.5))
                .bg(rgb(dot_hex))
                .border(px(1.0))
                .border_color(rgba(0xffffff38)),
        )
        .child(
            text(label)
                .text_size(px(11.0))
                .font_weight(FontWeight::MEDIUM)
                .text_color(move || if a3() { rgb(0xffffff) } else { text_primary() }),
        )
}

pub(crate) fn switch_row(
    label: &'static str,
    checked: impl Fn() -> bool + 'static,
    on_toggle: impl Fn() + 'static,
) -> impl IntoElement {
    let checked = Rc::new(checked);
    let c1 = checked.clone();
    let c2 = checked.clone();
    let c3 = checked;
    view()
        .flex_row()
        .items_center()
        .justify_between()
        .py(px(2.0))
        .cursor_pointer()
        .on_press(move |_: &PressEvent| on_toggle())
        .child(text(label).text_size(px(11.5)).text_color(text_primary()))
        .child(
            view()
                .w(px(34.0))
                .h(px(18.0))
                .px(px(2.0))
                .rounded(px(9.0))
                .flex_row()
                .items_center()
                .border(px(1.0))
                .border_color(move || if c1() { bg_accent() } else { border_subtle() })
                .bg(move || if c2() { bg_accent() } else { bg_well() })
                .child(view().w(move || if c3() { px(14.0) } else { px(0.0) }))
                .child(
                    view()
                        .w(px(14.0))
                        .h(px(14.0))
                        .rounded(px(7.0))
                        .bg(rgb(0xf6f7fb)),
                ),
        )
}

pub(crate) fn studio_slider_with_commit(
    label: &'static str,
    min: f32,
    max: f32,
    get_val: impl Fn() -> f32 + 'static,
    format_val: impl Fn(f32) -> String + 'static,
    set_val: impl Fn(f32) + 'static,
    on_commit: impl Fn() + 'static,
) -> impl IntoElement {
    let track_w = signal(260.0f32);
    let dragging = signal(false);
    let get_val = Rc::new(get_val);
    let g1 = get_val.clone();
    let g2 = get_val;
    let set_val = Rc::new(set_val);
    let s1 = set_val.clone();
    let s2 = set_val;
    let on_commit = Rc::new(on_commit);
    let c_up = on_commit.clone();
    let c_leave = on_commit;

    view()
        .flex_col()
        .gap(px(3.5))
        .child(
            view()
                .flex_row()
                .items_center()
                .justify_between()
                .child(text(label).text_size(px(11.5)).text_color(text_primary()))
                .child(
                    text(move || format_val(g1()))
                        .text_size(px(10.5))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(text_secondary()),
                ),
        )
        .child(
            view()
                .h(px(18.0))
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
                    s1(min + (max - min) * t);
                })
                .on_mouse_move(move |e: &MouseEvent| {
                    if dragging.get() || e.pressed_button.is_some() {
                        let w = track_w.get().max(1.0);
                        let t = (e.position.x.0 / w).clamp(0.0, 1.0);
                        s2(min + (max - min) * t);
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
                            let t = ((g2() - min) / (max - min)).clamp(0.0, 1.0);
                            let usable = (track_w.get() - 12.0).max(0.0);
                            px(t * usable)
                        }),
                )
                .child(
                    view()
                        .w(px(12.0))
                        .h(px(12.0))
                        .rounded(px(6.0))
                        .bg(rgb(0xf6f7fb))
                        .border(px(2.0))
                        .border_color(bg_accent()),
                )
                .child(view().flex_1().h(px(4.0)).rounded(px(2.0)).bg(bg_well())),
        )
}

pub(crate) fn studio_slider(
    label: &'static str,
    min: f32,
    max: f32,
    get_val: impl Fn() -> f32 + 'static,
    format_val: impl Fn(f32) -> String + 'static,
    set_val: impl Fn(f32) + 'static,
) -> impl IntoElement {
    studio_slider_with_commit(label, min, max, get_val, format_val, set_val, || {})
}

pub(crate) fn collapsible_card<E: IntoElement + 'static>(
    title: &'static str,
    badge: &'static str,
    open: Signal<bool>,
    body: impl Fn() -> E + 'static,
) -> impl IntoElement {
    view()
        .flex_col()
        .rounded(px(9.0))
        .bg(bg_card())
        .border(px(1.0))
        .border_color(border_subtle())
        .child(
            view()
                .flex_row()
                .items_center()
                .justify_between()
                .px(px(11.0))
                .py(px(9.0))
                .cursor_pointer()
                .on_press(move |_: &PressEvent| open.set(!open.get()))
                .child(
                    view()
                        .flex_row()
                        .items_center()
                        .gap(px(6.0))
                        .child(
                            text(move || if open.get() { "▾" } else { "▸" })
                                .text_size(px(11.0))
                                .text_color(text_muted()),
                        )
                        .child(card_title(title)),
                )
                .child(
                    text(badge)
                        .text_size(px(10.0))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(text_muted()),
                ),
        )
        .child(when(
            move || open.get(),
            move || {
                view()
                    .flex_col()
                    .gap(px(8.0))
                    .px(px(11.0))
                    .pb(px(11.0))
                    .pt(px(8.0))
                    .border_t(px(1.0))
                    .border_color(border_subtle())
                    .child(body())
            },
        ))
}

pub(crate) fn openpbr_row(label: &'static str, value: impl Fn() -> String + 'static) -> impl IntoElement {
    view()
        .flex_row()
        .items_center()
        .justify_between()
        .py(px(1.5))
        .child(text(label).text_size(px(10.5)).text_color(text_muted()))
        .child(
            text(value)
                .text_size(px(10.5))
                .font_weight(FontWeight::MEDIUM)
                .text_color(text_primary()),
        )
}

pub(crate) fn yarn_swatch(label: &'static str, linear: [f32; 3], ctx: StudioCtx) -> impl IntoElement {
    let r = ctx.recipe;
    let [red, green, blue] = linear.map(srgb_byte);
    let hex = u32::from_be_bytes([0, red, green, blue]);
    view()
        .flex_col()
        .items_center()
        .gap(px(2.5))
        .cursor_pointer()
        .on_press(move |_: &PressEvent| ctx.mutate(|rc| rc.textile.base_color = linear))
        .child(
            view()
                .w(px(24.0))
                .h(px(24.0))
                .rounded(px(12.0))
                .border(px(2.0))
                .border_color(move || {
                    if color_close(r.get().textile.base_color, linear) {
                        bg_accent()
                    } else {
                        border_subtle()
                    }
                })
                .bg(rgb(hex)),
        )
        .child(text(label).text_size(px(9.5)).text_color(text_muted()))
}

pub(crate) fn skin_swatch(label: &'static str, hex: u32, linear: [f32; 3], ctx: StudioCtx) -> impl IntoElement {
    let r = ctx.recipe;
    view()
        .flex_col()
        .items_center()
        .gap(px(2.5))
        .cursor_pointer()
        .on_press(move |_: &PressEvent| ctx.mutate(|rc| rc.textile.skin_color = linear))
        .child(
            view()
                .w(px(24.0))
                .h(px(24.0))
                .rounded(px(12.0))
                .border(px(2.0))
                .border_color(move || {
                    if color_close(r.get().textile.skin_color, linear) {
                        bg_accent()
                    } else {
                        border_subtle()
                    }
                })
                .bg(rgb(hex)),
        )
        .child(text(label).text_size(px(9.5)).text_color(text_muted()))
}
