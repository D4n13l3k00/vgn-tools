use super::*;
use gpui::{Interpolate, MouseButton, Rgba, Role, SpringAnimation, SpringConfig, relative};
use std::{cell::Cell, rc::Rc};

pub(super) fn brand() -> Div {
    row()
        .child(
            div()
                .size(px(28.))
                .rounded_full()
                .bg(rgb(settings::accent()))
                .child(gpui::svg().path("vgn-mark").size_full().text_color(rgb(0))),
        )
        .child(
            gpui::svg()
                .path("wordmark")
                .w(px(65.))
                .h(px(20.))
                .text_color(rgb(theme().ink)),
        )
        .child(
            div()
                .mt(px(1.))
                .text_sm()
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(rgb(theme().muted))
                .child("TOOLS"),
        )
}

pub(super) fn menu_icon(page: Page, active: bool) -> gpui::Svg {
    let name = match page {
        Page::Dpi => "dpi",
        Page::Sensor => "sensor",
        Page::Buttons => "buttons",
        Page::Lighting => "lighting",
        Page::Device => "device",
        Page::Profiles => "profiles",
        Page::Macros => "macros",
        Page::Battery => "battery",
        Page::App => "settings",
    };
    gpui::svg()
        .path(name)
        .text_color(rgb(if active { accent() } else { theme().ink }))
        .size_5()
        .flex_shrink_0()
}

// Rotate the path itself: sampling a rotated SVG tile can pick up adjacent glyphs.
fn refresh_arrow(turn: f32) -> impl IntoElement {
    gpui::canvas(
        |_, _, _| (),
        move |bounds, _, window, _| {
            let (sin, cos) = (turn * std::f32::consts::TAU).sin_cos();
            let unit = bounds.size.width / 24.;
            let at = |x: f32, y: f32| {
                bounds.center()
                    + gpui::point(unit * (x * cos - y * sin), unit * (x * sin + y * cos))
            };
            let mut arrow = gpui::PathBuilder::stroke(unit * 1.65);
            arrow.move_to(at(8., -7.));
            arrow.line_to(at(8., -1.));
            arrow.line_to(at(2., -1.));
            arrow.move_to(at(8., -1.));
            arrow.arc_to(
                gpui::point(unit * 8., unit * 8.),
                gpui::px(0.),
                true,
                false,
                at(6.4, 5.),
            );
            if let Ok(path) = arrow.build() {
                window.paint_path(path, rgb(theme().ink));
            }
        },
    )
    .size_full()
}

impl Hub {
    pub(super) fn refresh_button(&self, cx: &Context<Self>) -> impl IntoElement {
        let icon = div().size_5();
        let icon = if self.refresh_click != 0 {
            icon.with_animation(
                ("refresh-click", self.refresh_click),
                transition(580),
                |icon, t| icon.child(refresh_arrow(t)),
            )
            .into_any_element()
        } else {
            icon.child(refresh_arrow(0.)).into_any_element()
        };
        control(cx, "scan", false, Action::Scan)
            .size_10()
            .p_0()
            .flex()
            .items_center()
            .justify_center()
            .bg(rgb(theme().header))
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
    pill(cx, id, checked, action)
        .flex()
        .items_center()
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
                    .bg(Rgba::interpolate(rgb(theme().ink), rgb(theme().bg), t))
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
            .bg(rgb(theme().panel))
            .text_color(rgb(if active { accent() } else { theme().ink }))
            .child(
                div().relative().w_full().h(px(8. + i as f32 * 6.)).child(
                    div()
                        .absolute()
                        .bottom_0()
                        .w_full()
                        .rounded_sm()
                        .bg(rgb(theme().track))
                        .child(
                            div()
                                .absolute()
                                .bottom_0()
                                .left_0()
                                .w_full()
                                .rounded_sm()
                                .bg(rgb(accent()))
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
    column()
        .gap_1()
        .child(
            row()
                .id("rate-hint")
                .child(title(label(Key::Rate)))
                .child(note("?"))
                .tooltip(|_, cx| {
                    cx.new(|_| LevelLabel(sensor_hint(Key::Rate).unwrap().into()))
                        .into()
                }),
        )
        .child(bars)
}

struct LevelDrag(u8);

pub(super) struct LevelLabel(pub(super) SharedString);

pub(super) fn sensor_hint(key: Key) -> Option<&'static str> {
    Some(match key {
        Key::Lod => t!(
            "На какой высоте мышь перестаёт отслеживать движение.",
            "How far you can lift the mouse before tracking stops."
        ),
        Key::MotionSync => t!(
            "Синхронизирует показания сенсора с опросом мыши.",
            "Aligns sensor readings with mouse polling."
        ),
        Key::Ripple => t!(
            "Уменьшает дрожание курсора на высоких DPI.",
            "Reduces cursor jitter at high DPI."
        ),
        Key::AngleSnap => t!(
            "Сглаживает отклонения от прямой при движении мыши.",
            "Straightens small deviations when moving in a line."
        ),
        Key::Debounce => t!(
            "Отсекает повторные сигналы после клика. При двойных срабатываниях увеличьте время.",
            "Filters repeated signals after a click. Increase if clicks register twice."
        ),
        Key::Sleep => t!(
            "Через сколько времени без движения мышь засыпает.",
            "How long the mouse stays idle before sleeping."
        ),
        Key::Rotation => t!(
            "Меняет направление движения курсора под угол хвата.",
            "Rotates cursor movement to match your grip."
        ),
        Key::Performance | Key::SensorMode => t!(
            "Более быстрый отклик может сократить время работы от батареи.",
            "Faster response may reduce battery life."
        ),
        Key::Rate => t!(
            "Сколько раз в секунду мышь передаёт данные компьютеру.",
            "How often the mouse reports to the computer each second."
        ),
        _ => return None,
    })
}

impl Render for LevelLabel {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .rounded_md()
            .border_1()
            .border_color(rgb(theme().button))
            .bg(rgb(theme().panel))
            .text_sm()
            .text_color(rgb(theme().ink))
            .px_3()
            .py_2()
            .max_w(px(330.))
            .child(self.0.clone())
    }
}

fn order_button(
    cx: &Context<Hub>,
    id: &'static str,
    icon: &'static str,
    label: &'static str,
    action: Action,
) -> Stateful<Div> {
    control(cx, id, false, action)
        .role(Role::Button)
        .aria_label(label)
        .tab_index(0)
        .focus_visible(|d| d.border_color(rgb(accent())))
        .border_1()
        .border_color(rgb(theme().button))
        .tooltip(move |_, cx| cx.new(|_| LevelLabel(label.into())).into())
        .flex()
        .items_center()
        .justify_center()
        .size_8()
        .p_0()
        .child(gpui::svg().path(icon).size_5().text_color(rgb(theme().ink)))
}

impl Hub {
    pub(super) fn slider(&self, s: &Setting, cx: &Context<Self>) -> Div {
        let key = s.key;
        let (min, max) = self.settings.limits(s);
        let mut group = column().gap_1().child(self.field(s, cx));
        if s.value > max && matches!(key, Key::DpiX(_) | Key::DpiY(_)) {
            group = group.child(
                note(tf!(
                    "На мыши {} DPI, лимит — {max}.",
                    "Mouse: {} DPI. Limit: {max}.",
                    s.value
                ))
                .text_color(rgb(theme().red)),
            );
        }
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
                    .bg(rgb(theme().track))
                    .child(
                        div()
                            .absolute()
                            .left(relative(progress))
                            .rounded_full()
                            .bg(rgb(accent()).opacity(0.20))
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
                            .bg(rgb(accent())),
                    )
                    .child(
                        div()
                            .absolute()
                            .left(relative(progress))
                            .top(px(-5.))
                            .ml(px(-7.))
                            .size(px(15.))
                            .rounded_full()
                            .bg(rgb(if dragging { accent() } else { theme().ink }))
                            .border_2()
                            .border_color(rgb(accent()))
                            .group_hover("dpi-slider", |d| {
                                d.border_color(rgb(mix(accent(), theme().ink, 24)))
                            }),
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
        let slots: Rc<[u8]> = dpi::visible_levels(state).collect();
        let mut heading = row()
            .child(title(t!("Уровни DPI", "DPI levels")))
            .child(space());
        if let Some(n) = count {
            heading = heading.child(note(format!("{} / {}", n.value, n.max)));
        }
        const LEVEL_HEIGHT: f32 = 48.;
        const LEVEL_GAP: f32 = 8.;
        let mut levels = panel().w(px(230.)).child(heading);
        let mut list = column().relative().gap(px(LEVEL_GAP)).tab_group();
        let mut target = None;
        let mut index = None;
        for (position, &i) in slots.iter().enumerate() {
            let s = state.setting(Key::DpiX(i)).unwrap();
            let selected = active.map_or(self.local_level == i, |a| a.value == i32::from(i));
            if selected {
                index = Some((position, i));
                target = Some(position as f32 * (LEVEL_HEIGHT + LEVEL_GAP));
            }
            let color = state
                .setting(Key::Color(i))
                .map_or_else(accent, |s| s.value as u32);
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
            let slot_label = format!("DPI {}", u16::from(i) + 1);
            let label = SharedString::from(format!("{slot_label} · {numbers}"));
            let draggable = slots.iter().any(|&to| dpi::can_move(state, &slots, i, to));
            let mut item = control(cx, format!("level{i}"), false, action)
                .role(Role::Button)
                .aria_label(label.clone())
                .tab_index(0)
                .focus_visible(|d| d.border_color(rgb(accent())))
                .relative()
                .flex()
                .items_center()
                .gap(px(6.))
                .h(px(LEVEL_HEIGHT))
                .px_2()
                .border_1()
                .border_color(rgb(theme().border))
                .when(draggable, |item| {
                    item.aria_description(t!("Перетащите для перемещения", "Drag to move"))
                        .child(
                            gpui::svg()
                                .path("grip")
                                .size_4()
                                .mx(px(-4.))
                                .text_color(rgb(theme().muted)),
                        )
                })
                .child(div().size_3().flex_shrink_0().rounded_full().bg(rgb(color)))
                .child(note(slot_label))
                .child(space())
                .child(div().font_weight(FontWeight::SEMIBOLD).child(numbers));
            if !self.busy && slots.len() > 1 {
                let slots = slots.clone();
                let hub = cx.entity().downgrade();
                item = item
                    .can_drop(move |data, _, cx| {
                        data.downcast_ref::<LevelDrag>().is_some_and(|drag| {
                            hub.upgrade().is_some_and(|hub| {
                                let hub = hub.read(cx);
                                !hub.busy
                                    && hub
                                        .state()
                                        .is_ok_and(|state| dpi::can_move(state, &slots, drag.0, i))
                            })
                        })
                    })
                    .drag_over::<LevelDrag>(|d, _, _, _| {
                        d.border_color(rgb(accent()))
                            .bg(rgb(mix(theme().panel, accent(), 19)))
                    })
                    .on_drop(cx.listener(move |hub, drag: &LevelDrag, _, cx| {
                        if let Err(e) = hub.handle(Action::MoveLevel(drag.0, i), cx) {
                            hub.fail(e);
                        }
                        cx.notify();
                    }));
                if draggable {
                    item = item
                        .cursor_grab()
                        .on_drag(LevelDrag(i), move |_, _, _, cx| {
                            cx.new(|_| LevelLabel(label.clone()))
                        });
                }
            }
            list = list.child(item.with_spring(
                ("dpi-level-selection", usize::from(i)),
                selection_spring(selected),
                |level, t| {
                    let t = t.clamp(0., 1.);
                    level
                        .bg(Rgba::interpolate(
                            rgb(theme().hover),
                            rgb(mix(theme().panel, accent(), 11)),
                            t,
                        ))
                        .text_color(Rgba::interpolate(rgb(theme().ink), rgb(accent()), t))
                },
            ));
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
                    .border_color(rgb(accent()))
                    .bg(rgb(accent()).opacity(0.045))
                    .child(
                        div()
                            .absolute()
                            .left(px(4.))
                            .top_2()
                            .bottom_2()
                            .w(px(2.))
                            .rounded_full()
                            .bg(rgb(accent())),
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
        let [ascending, descending] = dpi::sort_options(state, &slots);
        let neighbor = |offset| {
            let (position, from) = index?;
            let to = *slots.get(position.checked_add_signed(offset)?)?;
            dpi::can_move(state, &slots, from, to).then_some((from, to))
        };
        let up = neighbor(-1);
        let down = neighbor(1);
        if ascending || descending || up.is_some() || down.is_some() {
            levels = levels.child(
                row()
                    .tab_group()
                    .when(ascending, |r| {
                        r.child(order_button(
                            cx,
                            "sort-dpi-asc",
                            "sort-up",
                            t!("Сортировать по возрастанию DPI", "Sort DPI ascending"),
                            Action::SortLevels(false),
                        ))
                    })
                    .when(descending, |r| {
                        r.child(order_button(
                            cx,
                            "sort-dpi-desc",
                            "sort-down",
                            t!("Сортировать по убыванию DPI", "Sort DPI descending"),
                            Action::SortLevels(true),
                        ))
                    })
                    .child(space())
                    .when_some(up, |r, (from, to)| {
                        r.child(order_button(
                            cx,
                            "move-dpi-up",
                            "up",
                            t!(
                                "Переместить выбранный уровень выше",
                                "Move selected level up"
                            ),
                            Action::MoveLevel(from, to),
                        ))
                    })
                    .when_some(down, |r, (from, to)| {
                        r.child(order_button(
                            cx,
                            "move-dpi-down",
                            "down",
                            t!(
                                "Переместить выбранный уровень ниже",
                                "Move selected level down"
                            ),
                            Action::MoveLevel(from, to),
                        ))
                    }),
            );
        }
        if let Some(n) = count {
            let add = n.accepts(n.value + 1);
            let remove = n.accepts(n.value - 1) && active.is_none_or(|a| a.value < n.value - 1);
            if n.min < n.max {
                levels = levels.child(
                    row()
                        .child(
                            optional_button(
                                cx,
                                "add-dpi",
                                t!("+ Уровень", "+ Level"),
                                add.then_some(Action::Choose(n.key, n.value + 1)),
                            )
                            .flex_1()
                            .px_1()
                            .text_center(),
                        )
                        .child(
                            optional_button(
                                cx,
                                "less-dpi",
                                format!("− DPI {}", n.value),
                                remove.then_some(Action::Choose(n.key, n.value - 1)),
                            )
                            .flex_1()
                            .px_1()
                            .text_center(),
                        ),
                );
            }
        }
        if color::can_gradient(state) {
            levels = levels.child(
                button(
                    cx,
                    "dpi-gradient",
                    t!("Градиент DPI", "DPI gradient"),
                    false,
                    Action::Gradient,
                )
                .w_full()
                .text_center(),
            );
        }
        let Some((_, i)) = index else {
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
        if self.settings.limit_dpi {
            settings = settings.child(row().child(button(
                cx,
                "open-limit",
                tf!("Лимит: {} DPI", "Limit: {} DPI", self.settings.dpi_limit),
                false,
                Action::OpenDpiLimit,
            )));
        }
        if let Some(color) = state.setting(Key::Color(i)) {
            settings = settings
                .child(div().h(px(1.)).bg(rgb(theme().button)))
                .child(self.field(color, cx));
        }
        row().items_start().gap_3().child(levels).child(settings)
    }
}
