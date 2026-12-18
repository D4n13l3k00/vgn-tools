use super::*;
use crate::ui::color::{Gradient, Picker, Track};
use gpui::{MouseButton, linear_color_stop as stop, linear_gradient as gradient, relative, rgba};
use std::{cell::Cell, rc::Rc};

const COLORS: [u32; 15] = [
    0xfff005, 0x00d70f, 0x3153ff, 0x5e01d2, 0x3defff, 0xffa800, 0x004891, 0xee00f1, 0xff7200,
    0x8dff8d, 0xff008a, 0x0099ff, 0xf62f25, 0xffffff, 0x000000,
];

fn swatches(cx: &Context<Hub>, selected: u32, key: Option<Key>) -> Div {
    row().gap_1().flex_wrap().children(COLORS.map(|color| {
        let action = key.map_or(Action::Swatch(color), |k| Action::Choose(k, color as i32));
        pill(cx, format!("chip{color}"), false, action)
            .size_6()
            .p(px(2.))
            .border_1()
            .border_color(rgb(if color == selected {
                theme().ink
            } else {
                theme().button
            }))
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
        .border_color(rgb(theme().bg))
        .child(
            div()
                .size_full()
                .rounded_full()
                .border_2()
                .border_color(rgb(theme().ink))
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

fn picker_tracks(picker: &Picker, height: f32, cx: &Context<Hub>) -> [Div; 2] {
    const HUES: [u32; 7] = [
        0xff0000, 0xffff00, 0x00ff00, 0x00ffff, 0x0000ff, 0xff00ff, 0xff0000,
    ];
    let hue = Picker::rgb(picker.hue, 1., 1.);
    let color = picker.current();
    let square = div()
        .relative()
        .h(px(height))
        .bg(gradient(
            90.,
            stop(rgb(theme().ink), 0.),
            stop(rgb(hue), 1.),
        ))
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
        .children(HUES.windows(2).map(|pair| {
            div().flex_1().h_full().bg(gradient(
                90.,
                stop(rgb(pair[0]), 0.),
                stop(rgb(pair[1]), 1.),
            ))
        }))
        .child(marker(picker.hue, 0.5, hue));
    [
        track(Track::Field, square, cx),
        track(Track::Hue, spectrum, cx),
    ]
}

fn hex_input(edit: &Edit, color: u32, cx: &Context<Hub>) -> Stateful<Div> {
    button(
        cx,
        "hex",
        format!("#{}│", edit.input),
        false,
        Action::Swatch(color),
    )
    .min_w(px(112.))
    .border_1()
    .border_color(rgb(if edit.hex().is_some() {
        accent()
    } else {
        theme().red
    }))
}

fn color_preview(color: u32) -> Div {
    div()
        .w(px(30.))
        .h(px(32.))
        .rounded_md()
        .bg(rgb(color))
        .border_1()
        .border_color(rgb(theme().button))
}

fn card(id: &'static str, width: f32) -> Stateful<Div> {
    panel()
        .id(id)
        .occlude()
        .w(px(width))
        .bg(rgb(theme().hover))
        .border_1()
        .border_color(rgb(theme().border))
        .shadow_lg()
}

fn footer(cx: &Context<Hub>) -> Div {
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
        ))
}

pub(super) fn editor(edit: &Edit, picker: &Picker, original: u32, cx: &Context<Hub>) -> Div {
    let color = picker.current();
    let [_, r, g, b] = color.to_be_bytes();
    let card = card("color-popup", 454.)
        .child(title(label(edit.key)))
        .children(picker_tracks(picker, 156., cx))
        .child(
            row()
                .flex_wrap()
                .child(color_preview(original))
                .child(note("→"))
                .child(color_preview(color))
                .child(note(format!("RGB  {r}, {g}, {b}")))
                .child(space())
                .child(note("HEX"))
                .child(hex_input(edit, color, cx)),
        )
        .child(swatches(cx, color, None))
        .child(footer(cx));
    popup("palette-in", card, cx)
}

pub(super) fn gradient_editor(
    edit: &Edit,
    picker: &Picker,
    draft: &Gradient,
    cx: &Context<Hub>,
) -> Div {
    let color = picker.current();
    let ends = draft.ends(edit);
    let colors = ends.map(|endpoint| endpoint.picker.as_ref().unwrap().current());
    let endpoints = row().children(ends.into_iter().zip(colors).enumerate().map(
        |(index, (endpoint, color))| {
            let Key::Color(level) = endpoint.key else {
                unreachable!()
            };
            let level = usize::from(level) + 1;
            let last = index == 1;
            let selected = endpoint.key == edit.key;
            let text = if last {
                tf!("Конец · DPI {level}", "End · DPI {level}")
            } else {
                tf!("Начало · DPI {level}", "Start · DPI {level}")
            };
            let id = if last {
                "gradient-last"
            } else {
                "gradient-first"
            };
            control(cx, id, selected, Action::GradientEnd(last))
                .flex()
                .flex_1()
                .items_center()
                .gap_2()
                .border_1()
                .border_color(rgb(if endpoint.hex().is_none() {
                    theme().red
                } else if selected {
                    accent()
                } else {
                    theme().button
                }))
                .child(div().size_4().rounded_sm().bg(rgb(color)))
                .child(text)
        },
    ));
    let strip = div()
        .flex()
        .h(px(16.))
        .gap(px(1.))
        .rounded_sm()
        .overflow_hidden()
        .border_1()
        .border_color(rgb(theme().button))
        .children(
            draft
                .colors(colors[0], colors[1])
                .map(|(_, color)| div().flex_1().h_full().bg(rgb(color))),
        );
    let card = card("gradient-popup", 454.)
        .gap_2()
        .child(title(t!("Градиент DPI", "DPI gradient")))
        .child(endpoints)
        .child(strip)
        .children(picker_tracks(picker, 112., cx))
        .child(
            row()
                .justify_end()
                .child(note("HEX"))
                .child(hex_input(edit, color, cx)),
        )
        .child(swatches(cx, color, None))
        .child(footer(cx));
    popup("gradient-in", card, cx)
}

fn popup(id: &'static str, card: Stateful<Div>, cx: &Context<Hub>) -> Div {
    let backdrop = div().bg(rgba(0x00000066)).on_mouse_down(
        MouseButton::Left,
        cx.listener(|hub, _, _, cx| {
            hub.cancel();
            cx.stop_propagation();
            cx.notify();
        }),
    );
    motion::popup(id, card, backdrop, SIDEBAR_WIDTH)
}
