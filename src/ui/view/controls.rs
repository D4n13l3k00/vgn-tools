use super::*;
use gpui::{
    Image, ImageFormat, Interpolate, MouseButton, Rgba, SpringAnimation, SpringConfig, img,
    relative,
};
use std::{
    cell::Cell,
    rc::Rc,
    sync::{Arc, LazyLock},
};

macro_rules! png {
    ($path:literal) => {{
        static IMAGE: LazyLock<Arc<Image>> = LazyLock::new(|| {
            Arc::new(Image::from_bytes(
                ImageFormat::Png,
                include_bytes!(concat!("../../../assets/", $path, ".png")).to_vec(),
            ))
        });
        img(IMAGE.clone())
    }};
}

pub(super) fn brand() -> Div {
    row()
        .child(png!("vgn").size(px(28.)))
        .child(png!("wordmark").w(px(65.)).h(px(20.)))
        .child(
            div()
                .mt(px(1.))
                .text_sm()
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(rgb(MUTED))
                .child("TOOLS"),
        )
}

pub(super) fn menu_icon(page: Page) -> impl IntoElement {
    match page {
        Page::Dpi => png!("nav/dpi"),
        Page::Sensor => png!("nav/sensor"),
        Page::Buttons => png!("nav/buttons"),
        Page::Lighting => png!("nav/light"),
        Page::Device => png!("nav/device"),
        Page::Profiles => png!("nav/profiles"),
        Page::Macros => png!("nav/macros"),
        Page::Battery => png!("nav/battery"),
    }
    .size(px(20.))
    .flex_shrink_0()
}

impl Hub {
    pub(super) fn refresh_button(&self, cx: &Context<Self>) -> impl IntoElement {
        let icon = gpui::svg()
            .data(br#"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24"><path d="M20 5v6h-6 M20 11a8 8 0 1 0-1.6 6" fill="none" stroke="white" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"/></svg>"#)
            .size_5()
            .text_color(rgb(if self.busy { ACCENT } else { INK }));
        let icon = if self.busy || self.refresh_hovered {
            let animation = if self.busy {
                Animation::new(Duration::from_millis(850))
                    .repeat()
                    .with_max_fps(40.)
            } else {
                transition(580)
            };
            icon.with_animation(
                if self.busy {
                    "scanning"
                } else {
                    "refresh-hover"
                },
                animation,
                |icon, t| {
                    icon.with_transformation(gpui::Transformation::rotate(gpui::radians(
                        t * std::f32::consts::TAU,
                    )))
                },
            )
            .into_any_element()
        } else {
            icon.into_any_element()
        };
        control(cx, "scan", false, Action::Scan)
            .size_10()
            .p_0()
            .flex()
            .items_center()
            .justify_center()
            .bg(rgb(HEADER))
            .on_hover(cx.listener(|hub, over: &bool, _, cx| {
                hub.refresh_hovered = *over;
                cx.notify();
            }))
            .child(icon)
    }
}

// Leave the initial position at the target, so mounting a page never implies a change.
pub(super) fn selection_spring(selected: bool) -> SpringAnimation<f32> {
    SpringAnimation::new(SpringConfig::new(1444., 76., 1.))
        .to(if selected { 1. } else { 0. })
        .with_epsilon(0.005)
}

pub(super) fn toggle(
    cx: &Context<Hub>,
    id: impl Into<SharedString>,
    checked: bool,
    action: Action,
) -> Stateful<Div> {
    control(cx, id, checked, action)
        .flex()
        .items_center()
        .rounded_full()
        .p(px(3.))
        .w(px(42.))
        .h(px(24.))
        .child(div().rounded_full().h(px(18.)).with_spring(
            "thumb",
            selection_spring(checked),
            |thumb, t| {
                let t = t.clamp(0., 1.);
                let stretch = 18. * t * (1. - t);
                thumb
                    .ml(px((18. - stretch) * t))
                    .w(px(18. + stretch))
                    .bg(Rgba::interpolate(rgb(INK), rgb(BG), t))
            },
        ))
}

pub(super) fn rates(s: &Setting, cx: &Context<Hub>) -> Div {
    let mut bars = row().items_end().flex_wrap();
    for (i, &hz) in s.choices.iter().enumerate() {
        let active = hz == s.value;
        bars = bars.child(
            control(
                cx,
                format!("rate-{hz}"),
                false,
                Action::Choose(Key::Rate, hz),
            )
            .flex()
            .flex_col()
            .items_center()
            .gap_2()
            .flex_1()
            .min_w(px(70.))
            .px_1()
            .bg(rgb(PANEL))
            .text_color(rgb(if active { ACCENT } else { INK }))
            .child(
                div().relative().w_full().h(px(8. + i as f32 * 6.)).child(
                    div()
                        .absolute()
                        .bottom_0()
                        .w_full()
                        .rounded_sm()
                        .bg(rgb(0x484848))
                        .child(
                            div()
                                .absolute()
                                .bottom_0()
                                .left_0()
                                .w_full()
                                .rounded_sm()
                                .bg(rgb(ACCENT))
                                .with_spring("rate-fill", selection_spring(active), |bar, t| {
                                    let t = t.clamp(0., 1.);
                                    bar.h(relative(t)).opacity(t)
                                }),
                        )
                        .with_animation(
                            "bar-entry",
                            Animation::new(Duration::from_millis(440)),
                            move |bar, t| {
                                let t = ((t - i.min(6) as f32 * 0.066) / 0.58).clamp(0., 1.);
                                bar.h(relative(1. - (1. - t).powi(3)))
                            },
                        ),
                ),
            )
            .child(value(Key::Rate, hz)),
        );
    }
    column().gap_1().child(title(label(Key::Rate))).child(bars)
}

impl Hub {
    fn slider(&self, s: &Setting, cx: &Context<Self>) -> Div {
        let key = s.key;
        let (min, max) = dpi::limits(s);
        let mut group = column().gap_1().child(self.field(s, cx));
        if max == min {
            return group;
        }
        let value = self
            .edit
            .as_ref()
            .filter(|e| e.key == key)
            .and_then(|e| e.input.parse().ok())
            .unwrap_or(s.value);
        let progress = (value.clamp(min, max) - min) as f32 / (max - min) as f32;
        let track = Rc::new(Cell::new(gpui::Bounds::default()));
        let capture = track.clone();
        let dragging = self.drag.is_some_and(|(active, _)| active == key);
        let slider = div()
            .py_2()
            .mx_2()
            .group("dpi-slider")
            .cursor_pointer()
            .on_children_prepainted(move |children, _, _| capture.set(children[0]))
            .id(format!("slider-{key:?}"))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |hub, event: &gpui::MouseDownEvent, window, cx| {
                    hub.focus.focus(window, cx);
                    hub.begin_drag(key, track.get(), event.position.x, cx);
                }),
            )
            .child(
                div()
                    .relative()
                    .h(px(5.))
                    .rounded_full()
                    .bg(rgb(0x464646))
                    .child(
                        div()
                            .absolute()
                            .left(relative(progress))
                            .rounded_full()
                            .bg(rgb(ACCENT).opacity(0.20))
                            .with_spring("slider-halo", selection_spring(dragging), |halo, t| {
                                let r = 7. + t * 10.;
                                halo.size(px(r * 2.)).ml(px(-r)).top(px(2.5 - r)).opacity(t)
                            }),
                    )
                    .child(
                        div()
                            .h_full()
                            .rounded_full()
                            .w(relative(progress))
                            .bg(rgb(ACCENT)),
                    )
                    .child(
                        div()
                            .absolute()
                            .left(relative(progress))
                            .top(px(-5.))
                            .ml(px(-7.))
                            .size(px(15.))
                            .rounded_full()
                            .bg(rgb(if dragging { ACCENT } else { INK }))
                            .border_2()
                            .border_color(rgb(ACCENT))
                            .group_hover("dpi-slider", |d| d.border_color(rgb(0xd8f54c))),
                    ),
            );
        group = group.child(slider).child(
            row()
                .justify_between()
                .child(note(min.to_string()))
                .child(note(max.to_string())),
        );
        group
    }

    pub(super) fn levels(&self, state: &State, cx: &Context<Self>) -> Div {
        let active = state.setting(Key::ActiveDpi);
        let count = state.setting(Key::DpiCount);
        let mut heading = row()
            .child(title(t!("Уровни DPI", "DPI levels")))
            .child(space());
        if let Some(n) = count {
            heading = heading.child(note(format!("{} / {}", n.value, n.max)));
        }
        const LEVEL_HEIGHT: f32 = 48.;
        const LEVEL_GAP: f32 = 8.;
        let mut levels = panel().w(px(230.)).child(heading);
        let mut list = column().relative().gap(px(LEVEL_GAP));
        let mut position = 0.;
        let mut target = None;
        let mut index = None;
        for s in &state.settings {
            let Key::DpiX(i) = s.key else { continue };
            if count.is_some_and(|c| i as i32 >= c.value) {
                continue;
            }
            let selected = active.map_or(self.local_level == i, |a| a.value == i32::from(i));
            if selected {
                index = Some(i);
                target = Some(position);
            }
            position += LEVEL_HEIGHT + LEVEL_GAP;
            let color = state
                .setting(Key::Color(i))
                .map_or(ACCENT, |s| s.value as u32);
            let y = state.setting(Key::DpiY(i)).filter(|y| y.value != s.value);
            let numbers = y.map_or_else(
                || s.value.to_string(),
                |y| format!("{} × {}", s.value, y.value),
            );
            let action = if let Some(a) = active {
                Action::Choose(a.key, i32::from(i))
            } else {
                Action::LocalLevel(i)
            };
            list = list.child(
                control(cx, format!("level{i}"), false, action)
                    .relative()
                    .flex()
                    .items_center()
                    .gap_2()
                    .h(px(LEVEL_HEIGHT))
                    .border_1()
                    .border_color(rgb(0x393939))
                    .child(div().size_3().rounded_full().bg(rgb(color)))
                    .child(note(format!("DPI {}", i + 1)))
                    .child(space())
                    .child(div().font_weight(FontWeight::SEMIBOLD).child(numbers))
                    .with_spring(
                        ("dpi-level-selection", usize::from(i)),
                        selection_spring(selected),
                        |level, t| {
                            let t = t.clamp(0., 1.);
                            level
                                .bg(Rgba::interpolate(rgb(0x2a2a2a), rgb(0x30351e), t))
                                .text_color(Rgba::interpolate(rgb(INK), rgb(ACCENT), t))
                        },
                    ),
            );
        }
        if let Some(top) = target {
            list = list.child(
                div()
                    .absolute()
                    .left_0()
                    .w_full()
                    .h(px(LEVEL_HEIGHT))
                    .rounded_md()
                    .border_1()
                    .border_color(rgb(ACCENT))
                    .bg(rgb(ACCENT).opacity(0.045))
                    .child(
                        div()
                            .absolute()
                            .left(px(4.))
                            .top_2()
                            .bottom_2()
                            .w(px(2.))
                            .rounded_full()
                            .bg(rgb(ACCENT)),
                    )
                    .with_spring(
                        "active-level",
                        SpringAnimation::new(SpringConfig::new(700., 49., 1.))
                            .to(top)
                            .with_epsilon(0.1),
                        |outline, y| outline.top(px(y)),
                    ),
            );
        }
        levels = levels.child(list);
        if let Some(n) = count {
            let mut actions = row();
            if n.accepts(n.value + 1) {
                actions = actions.child(button(
                    cx,
                    "add-dpi",
                    t!("+ Уровень", "+ Level"),
                    false,
                    Action::Choose(n.key, n.value + 1),
                ));
            }
            if n.accepts(n.value - 1) && active.is_none_or(|a| a.value < n.value - 1) {
                actions = actions.child(button(
                    cx,
                    "less-dpi",
                    format!("− DPI {}", n.value),
                    false,
                    Action::Choose(n.key, n.value - 1),
                ));
            }
            levels = levels.child(actions.flex_wrap());
        }
        let Some(i) = index else {
            return levels.child(note(t!("Выберите уровень DPI.", "Select a DPI level.")));
        };
        let x = state.setting(Key::DpiX(i)).unwrap();
        let y = state.setting(Key::DpiY(i));
        let separate = self.split_axes || y.is_some_and(|y| x.value != y.value);
        let mut header = row()
            .flex_wrap()
            .child(
                div()
                    .text_xl()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(Caption("level-name", format!("DPI {}", i + 1).into())),
            )
            .child(space());
        if y.is_some() {
            header = header
                .child(note(t!("Раздельно по X и Y", "Separate X and Y")))
                .child(toggle(
                    cx,
                    format!("split-axes-{i}"),
                    separate,
                    Action::SplitAxes(i, !separate),
                ));
        }
        let mut axes = column().gap_0().child(self.slider(x, cx));
        if let Some(y) = y {
            let slider = self.slider(y, cx).flex_shrink_0().pt_3();
            axes = axes.child(
                div().overflow_hidden().with_spring(
                    "axis-reveal",
                    SpringAnimation::new(SpringConfig::new(540., 46., 1.))
                        .to(if separate { 1. } else { 0. })
                        .with_epsilon(0.002),
                    move |container, t| {
                        let t = t.clamp(0., 1.);
                        if t == 0. {
                            return container.h_0();
                        }
                        // Keep the natural height when expanded: editing may wrap at narrow widths.
                        container
                            .when(t < 1., |d| d.max_h(px(108. * t)))
                            .opacity(t)
                            .child(slider.relative().top(px(-8. * (1. - t))))
                    },
                ),
            );
        }
        let mut settings = panel().flex_1().min_w_0().child(header).child(axes);
        if let Some(color) = state.setting(Key::Color(i)) {
            settings = settings
                .child(div().h(px(1.)).bg(rgb(BUTTON)))
                .child(self.field(color, cx));
        }
        row().items_start().gap_3().child(levels).child(settings)
    }
}
