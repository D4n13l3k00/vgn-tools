use super::*;
use crate::ui::color::{Picker, Track};
use gpui::{MouseButton, linear_color_stop as stop, linear_gradient as gradient, relative, rgba};
use std::{cell::Cell, rc::Rc};

const COLORS: [u32; 15] = [
    0xfff005, 0x00d70f, 0x3153ff, 0x5e01d2, 0x3defff, 0xffa800, 0x004891, 0xee00f1, 0xff7200,
    0x8dff8d, 0xff008a, 0x0099ff, 0xf62f25, 0xffffff, 0x000000,
];

fn swatches(cx: &Context<Hub>, selected: u32, key: Option<Key>) -> Div {
    row().gap_1().flex_wrap().children(COLORS.map(|color| {
        let action = key.map_or(Action::Swatch(color), |k| Action::Choose(k, color as i32));
        control(cx, format!("chip{color}"), false, action)
            .size_6()
            .p(px(2.))
            .rounded_full()
            .border_1()
            .border_color(rgb(if color == selected { INK } else { BUTTON }))
            .child(div().size_full().rounded_full().bg(rgb(color)))
    }))
}

pub(super) fn field(s: &Setting, name: SharedString, cx: &Context<Hub>) -> Div {
    let color = s.value as u32;
    column()
        .gap_2()
        .child(
            row().flex_wrap().child(name).child(space()).child(
                control(cx, format!("color{:?}", s.key), false, Action::Edit(s.key))
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(div().size_5().rounded_sm().bg(rgb(color)))
                    .child(format!("#{color:06X}"))
                    .child(note(t!("Изменить", "Edit"))),
            ),
        )
        .child(swatches(cx, color, Some(s.key)))
}

fn marker(x: f32, y: f32, color: u32) -> Div {
    div()
        .absolute()
        .left(relative(x))
        .top(relative(y))
        .ml(px(-8.))
        .mt(px(-8.))
        .size(px(16.))
        .rounded_full()
        .border_1()
        .border_color(rgb(BG))
        .child(
            div()
                .size_full()
                .rounded_full()
                .border_2()
                .border_color(rgb(INK))
                .bg(rgb(color)),
        )
}

fn track(kind: Track, inner: Div, cx: &Context<Hub>) -> Div {
    let bounds = Rc::new(Cell::new(gpui::Bounds::default()));
    let capture = bounds.clone();
    div()
        .cursor_pointer()
        .flex_shrink_0()
        .mx_2()
        .on_children_prepainted(move |children, _, _| capture.set(children[0]))
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(move |hub, event: &gpui::MouseDownEvent, window, cx| {
                hub.focus.focus(window, cx);
                if let Some(p) = hub.edit.as_mut().and_then(|edit| edit.picker.as_mut()) {
                    p.drag = Some((kind, bounds.get()));
                    hub.pick_color(event.position, false, cx);
                }
            }),
        )
        .child(inner)
}

pub(super) fn editor(edit: &Edit, picker: &Picker, original: u32, cx: &Context<Hub>) -> Div {
    let hue = Picker::rgb(picker.hue, 1., 1.);
    let color = picker.current();
    let square = div()
        .relative()
        .h(px(156.))
        .bg(gradient(90., stop(rgb(INK), 0.), stop(rgb(hue), 1.)))
        .child(
            div()
                .size_full()
                .bg(gradient(180., stop(rgba(0), 0.), stop(rgb(0), 1.))),
        )
        .child(marker(picker.saturation, 1. - picker.brightness, color));
    let spectrum = div()
        .relative()
        .flex()
        .h(px(20.))
        .children((0..6).map(|i| {
            let base = |idx: i32| rgb(Picker::rgb(idx as f32 / 6., 1., 1.));
            div()
                .flex_1()
                .h_full()
                .bg(gradient(90., stop(base(i), 0.), stop(base(i + 1), 1.)))
        }))
        .child(marker(picker.hue, 0.5, hue));
    let [_, r, g, b] = color.to_be_bytes();
    let preview = |color| {
        div()
            .w(px(30.))
            .h(px(32.))
            .rounded_md()
            .bg(rgb(color))
            .border_1()
            .border_color(rgb(BUTTON))
    };
    let card = panel()
        .id("color-popup")
        .occlude()
        .w(px(454.))
        .bg(rgb(0x282828))
        .border_1()
        .border_color(rgb(0x555555))
        .shadow_lg()
        .child(title(label(edit.key)))
        .child(track(Track::Field, square, cx))
        .child(track(Track::Hue, spectrum, cx))
        .child(
            row()
                .flex_wrap()
                .child(preview(original))
                .child(note("→"))
                .child(preview(color))
                .child(note(format!("RGB  {r}, {g}, {b}")))
                .child(space())
                .child(note("HEX"))
                .child(
                    button(
                        cx,
                        "hex",
                        format!("#{}│", edit.input),
                        false,
                        Action::Swatch(color),
                    )
                    .min_w(px(112.))
                    .border_1()
                    .border_color(rgb(if edit.hex().is_some() { ACCENT } else { RED })),
                ),
        )
        .child(swatches(cx, color, None))
        .child(
            row()
                .child(space())
                .child(button(
                    cx,
                    "cancel-color",
                    t!("Отмена", "Cancel"),
                    false,
                    Action::Cancel,
                ))
                .child(button(
                    cx,
                    "apply-color",
                    t!("Применить", "Apply"),
                    true,
                    Action::Accept,
                )),
        );
    let backdrop = div().bg(rgba(0x00000066)).on_mouse_down(
        MouseButton::Left,
        cx.listener(|hub, _, _, cx| {
            hub.cancel();
            cx.stop_propagation();
            cx.notify();
        }),
    );
    motion::popup("palette-in", card, backdrop, SIDEBAR_WIDTH)
}
