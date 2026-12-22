mod controls;
mod dashboard;
mod motion;
mod palette;
mod preferences;
pub(crate) mod quick;
mod releases;
mod theme;
use super::settings::mix;
use super::*;
use gpui::{
    Animation, AnimationExt, Context, DispatchPhase, Div, Entity, FontWeight, KeyUpEvent,
    ModifiersChangedEvent, MouseMoveEvent, Render, SharedString, Stateful, Subscription,
    WeakEntity, Window, canvas, div, rgb,
};
use std::time::Duration;
use theme::{accent, px, theme};

fn transition(ms: u64) -> Animation {
    Animation::new(Duration::from_millis(ms)).with_easing(|t| 1. - (1. - t).powi(3))
}

const SIDEBAR_WIDTH: f32 = 268.;
const GUTTER: f32 = 16.;
use motion::Caption;

fn row() -> Div {
    div().flex().items_center().gap_2()
}
fn column() -> Div {
    div().flex().flex_col().gap_3()
}
fn panel() -> Div {
    column()
        .gap_2()
        .rounded_lg()
        .bg(rgb(theme().panel))
        .p(px(GUTTER))
        .flex_shrink_0()
}
// The canvas travels with the body; the clip starts at the fixed section title.
fn section_edge() -> impl IntoElement {
    canvas(
        |_, _, _| (),
        |body, _, window, _| {
            let mut edge = window.content_mask().bounds;
            let scrolled = edge.origin.y - body.origin.y;
            if scrolled <= px(0.) {
                return;
            }
            edge.size.height = scrolled.min(px(24.));
            let color = rgb(theme().bg);
            let mut header = edge;
            header.origin.y -= edge.size.height;
            window.paint_drop_shadows(
                header,
                Default::default(),
                &[
                    gpui::BoxShadow::new(px(0.), px(0.), color.opacity(0.65).into())
                        .blur_radius(edge.size.height * 0.8),
                ],
            );
            window.paint_quad(gpui::fill(
                edge,
                gpui::linear_gradient(
                    180.,
                    gpui::linear_color_stop(color, 0.),
                    gpui::linear_color_stop(color.opacity(0.), 1.),
                ),
            ));
        },
    )
    .absolute()
    .inset_0()
}

fn note(text: impl Into<SharedString>) -> Div {
    div()
        .text_sm()
        .text_color(rgb(theme().muted))
        .child(text.into())
}
fn title(text: impl Into<SharedString>) -> Div {
    div()
        .text_xl()
        .font_weight(FontWeight::SEMIBOLD)
        .child(text.into())
}
fn space() -> Div {
    div().flex_1()
}

fn clickable(
    cx: &Context<Hub>,
    id: impl Into<SharedString>,
    primary: bool,
    action: Action,
) -> Stateful<Div> {
    div()
        .id(id.into())
        .px_3()
        .py_2()
        .cursor_pointer()
        .flex_shrink_0()
        .text_sm()
        .font_weight(FontWeight::MEDIUM)
        .bg(rgb(if primary { accent() } else { theme().button }))
        .text_color(rgb(if primary { theme().bg } else { theme().ink }))
        .active(move |d| {
            d.bg(rgb(if primary {
                mix(accent(), theme().bg, 15)
            } else {
                theme().hover
            }))
        })
        .on_click(cx.listener(move |hub, _, window, cx| {
            hub.focus.focus(window, cx);
            if let Err(e) = hub.handle(action.clone(), cx) {
                hub.fail(e);
            }
            cx.notify();
        }))
}

fn control(
    cx: &Context<Hub>,
    id: impl Into<SharedString>,
    primary: bool,
    action: Action,
) -> Stateful<Div> {
    clickable(cx, id, primary, action)
        .rounded_md()
        .child(motion::Hover { round: false })
}

fn pill(
    cx: &Context<Hub>,
    id: impl Into<SharedString>,
    primary: bool,
    action: Action,
) -> Stateful<Div> {
    clickable(cx, id, primary, action)
        .rounded_full()
        .child(motion::Hover { round: true })
}

fn button(
    cx: &Context<Hub>,
    id: impl Into<SharedString>,
    text: impl Into<SharedString>,
    primary: bool,
    action: Action,
) -> Stateful<Div> {
    control(cx, id, primary, action).child(text.into())
}

fn optional_button(
    cx: &Context<Hub>,
    id: impl Into<SharedString>,
    text: impl Into<SharedString>,
    action: Option<Action>,
) -> Stateful<Div> {
    match action {
        Some(action) => button(cx, id, text, false, action),
        None => div()
            .id(id.into())
            .rounded_md()
            .bg(rgb(theme().button))
            .text_sm()
            .font_weight(FontWeight::MEDIUM)
            .px_3()
            .py_2()
            .flex_shrink_0()
            .opacity(0.45)
            .child(text.into()),
    }
}

fn label(key: Key) -> SharedString {
    if key == APP_ACCENT {
        return t!("Акцентный цвет", "Accent color").into();
    }
    match key.label() {
        std::borrow::Cow::Borrowed(s) => s.into(),
        std::borrow::Cow::Owned(s) => s.into(),
    }
}
fn value(key: Key, v: i32) -> String {
    match key {
        osd::OPACITY | osd::BACKGROUND | osd::SCALE | osd::ANIMATION_SPEED => format!("{v}%"),
        osd::RADIUS => tf!("{} пикс.", "{} px", v),
        osd::DURATION => tf!("{} мс", "{} ms", v),
        Key::Profile | Key::ActiveDpi => format!("{}", v + 1),
        Key::Extra("Цвет подсветки приёмника") | Key::Color(_) => {
            format!("#{v:06X}")
        }
        Key::LongRange => if v == 0 {
            t!("Авто", "Auto")
        } else {
            t!("Максимальная", "Maximum")
        }
        .into(),
        Key::Extra("Режим подсветки приёмника") => match v {
            2 => t!("Дыхание", "Breathing"),
            3 => t!("Постоянный", "Solid"),
            4 => t!("Неон", "Neon"),
            5 => t!("Цветное дыхание", "Color breathing"),
            6 => t!("Радуга", "Rainbow"),
            _ => t!("Выкл.", "Off"),
        }
        .into(),
        Key::Extra("Режим подсветки DPI") => if v == 1 {
            t!("Постоянный", "Solid")
        } else {
            t!("Дыхание", "Breathing")
        }
        .into(),
        Key::Extra("Скорость подсветки DPI" | "Скорость подсветки приёмника") => {
            match v {
                1 => t!("Медленно", "Slow"),
                3 if key == Key::Extra("Скорость подсветки DPI") => {
                    t!("Средне", "Medium")
                }
                5 if key == Key::Extra("Скорость подсветки приёмника") => {
                    t!("Средне", "Medium")
                }
                _ => t!("Быстро", "Fast"),
            }
            .into()
        }
        Key::Rate => tf!("{v} Гц", "{v} Hz"),
        Key::Debounce => tf!("{v} мс", "{v} ms"),
        Key::Sleep => tf!("{v} с", "{v} s"),
        Key::Lod => tf!("{:.1} мм", "{:.1} mm", v as f32 / 10.),
        Key::Rotation => format!("{v}°"),
        Key::MotionSync | Key::AngleSnap | Key::Ripple | Key::ScrollReverse
            if matches!(v, 0 | 1) =>
        {
            if v == 0 {
                t!("Выкл.", "Off")
            } else {
                t!("Вкл.", "On")
            }
            .into()
        }
        _ => v.to_string(),
    }
}
fn button_name(i: usize) -> String {
    [
        t!("Левая", "Left"),
        t!("Правая", "Right"),
        t!("Колесо", "Wheel"),
        t!("Назад", "Back"),
        t!("Вперёд", "Forward"),
        "DPI",
    ]
    .get(i)
    .map(|&name| name.to_owned())
    .unwrap_or_else(|| tf!("Кнопка {}", "Button {}", i + 1))
}
fn page_name(page: Page) -> &'static str {
    match page {
        Page::Dpi => t!("Чувствительность", "Sensitivity"),
        Page::Sensor => t!("Сенсор и отклик", "Sensor and response"),
        Page::Buttons => t!("Кнопки", "Buttons"),
        Page::Macros => t!("Макросы", "Macros"),
        Page::Profiles => t!("Профили", "Profiles"),
        Page::Device => t!("Устройство", "Device"),
        Page::Lighting => t!("Подсветка", "Lighting"),
        Page::Battery => t!("Заряд и оповещения", "Battery and alerts"),
        Page::App => t!("Настройки", "Settings"),
    }
}
fn summary(change: &Change) -> String {
    match change {
        Change::Set(key, v) => format!("{}: {}", key.label(), value(*key, *v)),
        Change::Bind(i, b) => format!("{}: {}", button_name(*i), keys::describe(b)),
        Change::Reset => t!(
            "Сбросить мышь до заводских настроек? Текущие настройки будут потеряны.",
            "Reset the mouse to factory settings? Your current settings will be lost."
        )
        .into(),
        Change::Pair => t!(
            "Начать сопряжение? Переведите мышь в режим сопряжения.",
            "Start pairing? Put the mouse in pairing mode."
        )
        .into(),
    }
}

impl Hub {
    fn field(&self, s: &Setting, cx: &Context<Self>) -> Div {
        let key = s.key;
        let selected = s.value;
        let mut line = row()
            .flex_wrap()
            .justify_between()
            .min_h(px(40.))
            .gap_3()
            .flex_shrink_0();
        if key == Key::Rate && !s.choices.is_empty() {
            return controls::rates(s, cx);
        }
        let caption = match key {
            settings::DPI_LIMIT => t!("Максимальный DPI", "Maximum DPI").into(),
            settings::DPI_STEP => t!("Шаг кнопок − и +", "Button step (− / +)").into(),
            osd::OPACITY => t!("Весь индикатор", "Entire indicator").into(),
            osd::BACKGROUND => t!("Фон", "Background").into(),
            osd::DURATION => t!("Длительность", "Duration").into(),
            osd::SCALE => t!("Размер индикатора", "Indicator size").into(),
            osd::RADIUS => t!("Радиус углов", "Corner radius").into(),
            osd::ANIMATION_SPEED => t!("Скорость анимации", "Animation speed").into(),
            Key::DpiX(i)
                if !self.split_axes
                    && self
                        .state
                        .as_ref()
                        .and_then(|state| state.setting(Key::DpiY(i)))
                        .is_none_or(|y| y.value == selected) =>
            {
                page_name(Page::Dpi).into()
            }
            Key::DpiX(_) => t!("Ось X", "X axis").into(),
            Key::DpiY(_) => t!("Ось Y", "Y axis").into(),
            Key::Color(_) => t!("Цвет уровня", "Level color").into(),
            Key::LongRange if !s.choices.is_empty() => {
                t!("Мощность радиосигнала", "Wireless signal strength").into()
            }
            _ => label(key),
        };
        if is_color(key) {
            return palette::field(s, caption, cx);
        }
        let mut name = if matches!(key, Key::DpiX(_)) {
            row().child(Caption("dpi-axis", caption))
        } else {
            row().child(caption)
        };
        if let Some(hint) = controls::sensor_hint(key) {
            name = row().child(
                name.id(format!("hint-{key:?}"))
                    .child(note("?"))
                    .tooltip(move |_, cx| cx.new(|_| controls::LevelLabel(hint.into())).into()),
            );
        }
        let editing = self.edit.as_ref().filter(|e| e.key == key);
        let mut controls = row().flex_wrap();
        let small = s.step > 0
            && (s.max - s.min) / s.step <= 11
            && !matches!(key, Key::DpiX(_) | Key::DpiY(_));
        if s.min == 0 && s.max == 1 && s.step == 1 && !matches!(key, Key::ActiveDpi | Key::Profile)
        {
            if key == Key::LongRange {
                name = column().gap_1().child(name).child(note(t!(
                    "Улучшает связь на расстоянии, но быстрее расходует заряд.",
                    "Improves the connection at longer distances, but drains the battery faster."
                )));
            }
            return line.child(name).child(controls::toggle(
                cx,
                format!("toggle{key:?}"),
                selected != 0,
                Action::Choose(key, 1 - selected),
            ));
        }
        if small
            || (!s.choices.is_empty()
                && s.choices.len() <= 12
                && !matches!(key, Key::DpiX(_) | Key::DpiY(_)))
        {
            let options = if !s.choices.is_empty() {
                s.choices.clone()
            } else {
                (s.min..=s.max).step_by(s.step as usize).collect()
            };
            for v in options {
                let caption = value(key, v);
                controls = controls.child(button(
                    cx,
                    format!("{key:?}/{v}"),
                    caption,
                    v == selected,
                    Action::Choose(key, v),
                ));
            }
        } else {
            let text = editing
                .map(|e| format!("{}│", e.input))
                .unwrap_or_else(|| value(key, selected));
            let (min, max) = self.settings.limits(s);
            let current = editing
                .and_then(|e| e.input.parse().ok())
                .unwrap_or(selected);
            let step = |up| {
                self.settings
                    .adjacent(s, current, up)
                    .map(|v| Action::Choose(key, v))
            };
            controls = controls.child(optional_button(
                cx,
                format!("minus{key:?}"),
                "−",
                step(false),
            ));
            let input = control(
                cx,
                format!("edit{key:?}"),
                editing.is_some(),
                Action::Edit(key),
            )
            .min_w(px(84.))
            .text_center();
            controls = controls.child(match key {
                Key::DpiX(_) if editing.is_none() => {
                    input.child(Caption("dpi-x-value", text.into()))
                }
                Key::DpiY(_) if editing.is_none() => {
                    input.child(Caption("dpi-y-value", text.into()))
                }
                _ => input.child(text),
            });
            controls = controls.child(optional_button(cx, format!("plus{key:?}"), "+", step(true)));
            if editing.is_none()
                && self.page == Page::App
                && let Some(default) = Settings::reset_value(key)
                && selected != default
            {
                controls = controls.child(button(
                    cx,
                    format!("reset{key:?}"),
                    t!("Сбросить", "Reset"),
                    false,
                    Action::Choose(key, default),
                ));
            }
            if editing.is_some() && self.drag.is_none() {
                controls = controls
                    .child(button(
                        cx,
                        "accept",
                        t!("Применить", "Apply"),
                        true,
                        Action::Accept,
                    ))
                    .child(button(
                        cx,
                        "cancel-edit",
                        t!("Отмена", "Cancel"),
                        false,
                        Action::Cancel,
                    ));
                let hint = if s.choices.is_empty() {
                    tf!("{}–{}, шаг {}", "{}–{}, step {}", min, max, s.step)
                } else if matches!(key, Key::DpiX(_) | Key::DpiY(_)) {
                    format!("{min}–{max}")
                } else {
                    format!("{:?}", s.choices)
                };
                name = name.child(note(hint));
            }
        }
        line = line.child(name).child(controls);
        line
    }
    fn fields(&self, state: &State, cx: &Context<Self>) -> Div {
        if self.page == Page::Dpi && state.settings.iter().any(|s| matches!(s.key, Key::DpiX(_))) {
            return self.dpi(state, cx);
        }
        let mut body = column();
        let mut settings = panel();
        let mut count = 0;
        for s in &state.settings {
            if self.page != Page::for_key(s.key) {
                continue;
            }
            if let Key::Extra(name) = s.key
                && self.page == Page::Lighting
            {
                let switch = if name.ends_with("приёмника") {
                    Key::ReceiverLed
                } else {
                    Key::Extra("Подсветка DPI")
                };
                if switch != s.key && state.setting(switch).is_some_and(|s| s.value == 0) {
                    continue;
                }
            }
            if s.key == Key::Rotation
                && state
                    .setting(Key::Extra("Коррекция угла сенсора"))
                    .is_some_and(|s| s.value == 0)
            {
                continue;
            }
            count += 1;
            settings = settings.child(self.field(s, cx));
        }
        if count > 0 {
            body = body.child(settings);
        }
        if self.page == Page::Profiles {
            body = body.child(
                panel()
                    .child(title(t!("Профили на компьютере", "Local profiles")))
                    .child(note(t!(
                        "Профиль хранит настройки и назначения кнопок. В него попадут только те макросы, которые удалось прочитать из памяти мыши.",
                        "A profile stores settings and button assignments. It includes only macros that could be read from the mouse."
                    )))
                    .child(
                        row().flex_wrap()
                            .child(button(cx, "save", t!("Сохранить", "Save"), true, Action::Save))
                            .child(button(cx, "copy", t!("Копировать JSON", "Copy JSON"), false, Action::Copy))
                            .child(button(cx, "paste", t!("Из буфера обмена", "Paste from clipboard"), false, Action::Paste)),
                    )
                    .child(self.library(cx)),
            );
        }
        body
    }
    fn library(&self, cx: &Context<Self>) -> Div {
        let mut list = column();
        for (i, path) in self.files.iter().enumerate() {
            let action = if self.page == Page::Macros {
                Action::LoadMacro(path.clone())
            } else {
                Action::Load(path.clone())
            };
            list = list.child(
                row()
                    .child(note(
                        path.file_name()
                            .unwrap_or_default()
                            .to_string_lossy()
                            .to_string(),
                    ))
                    .child(space())
                    .child(button(
                        cx,
                        format!("load{i}"),
                        t!("Загрузить", "Load"),
                        false,
                        action,
                    )),
            );
        }
        list
    }
    fn buttons(&self, state: &State, cx: &Context<Self>) -> Div {
        let family = self.devices[self.selected].product.family;
        let mut actions = row().flex_wrap();
        for (i, (text, binding)) in keys::ACTIONS.iter().enumerate() {
            if !drivers::supports_action(family, state, self.button, binding) {
                continue;
            }
            actions = actions.child(button(
                cx,
                format!("assign{i}"),
                *text,
                false,
                Action::Assign(binding.clone()),
            ));
        }
        column()
            .child(self.button_layout(&state.buttons, cx))
            .child(
                panel()
                    .child(title(tf!(
                        "Назначить: {}",
                        "Assign to: {}",
                        button_name(self.button)
                    )))
                    .child(actions)
                    .when(matches!(family, "vgn-f1-pm" | "vgn-y2" | "vgn-ldMs"), |p| {
                        p.child(
                            row()
                                .flex_wrap()
                                .child(note(t!("Серия кликов", "Click burst")))
                                .child(button(cx, "slower", "−", false, Action::Interval(-1)))
                                .child(tf!("{} мс", "{} ms", self.interval))
                                .child(button(cx, "faster", "+", false, Action::Interval(1)))
                                .children(
                                    [
                                        t!("Пока держу", "While held"),
                                        t!("1 клик", "1 click"),
                                        t!("2 клика", "2 clicks"),
                                        t!("3 клика", "3 clicks"),
                                    ]
                                    .into_iter()
                                    .enumerate()
                                    .map(|(i, name)| {
                                        button(
                                            cx,
                                            format!("burst{i}"),
                                            name,
                                            false,
                                            Action::Assign(Binding::Burst {
                                                interval_ms: self.interval,
                                                count: i as u8,
                                            }),
                                        )
                                    }),
                                ),
                        )
                    })
                    .child(
                        row()
                            .flex_wrap()
                            .child(button(
                                cx,
                                "shortcut",
                                if self.shortcut {
                                    t!(
                                        "Нажмите сочетание · Esc для отмены",
                                        "Press a shortcut · Esc to cancel"
                                    )
                                } else {
                                    t!("Клавиша или сочетание", "Key or shortcut")
                                },
                                true,
                                Action::Shortcut,
                            ))
                            .when(state.macros, |r| {
                                r.child(button(
                                    cx,
                                    "macro",
                                    t!("Выбрать макрос", "Choose a macro"),
                                    false,
                                    Action::Page(Page::Macros),
                                ))
                            }),
                    ),
            )
    }
    fn macros(&self, state: &State, cx: &Context<Self>) -> Div {
        let r = &self.recorder;
        let mut body = column().child(
            panel()
                .child(
                    row().flex_wrap()
                        .child(button(
                            cx,
                            "record",
                            if r.active { t!("Остановить", "Stop") } else { t!("Записать клавиши", "Record keystrokes") },
                            true,
                            Action::Record,
                        ))
                        .child(button(cx, "clear", t!("Очистить", "Clear"), false, Action::Clear))
                        .child(space())
                        .child(note(t!("Повторы", "Repeats")))
                        .child(button(cx, "less", "−", false, Action::Repeat(-1)))
                        .child(r.data.repeats.to_string())
                        .child(button(cx, "more", "+", false, Action::Repeat(1))),
                )
                .child(note(t!(
                    "Запись работает только в этом окне. Esc останавливает запись. Задержка отсчитывается после события.",
                    "Recording works only in this window. Press Esc to stop. Each delay follows its event."
                )))
                .child(
                    row().flex_wrap()
                        .child(note(t!("Добавить клик", "Add a click")))
                        .children((1..=5).map(|n| button(cx, format!("mouse{n}"), button_name(n - 1), false, Action::Mouse(n as u8)))),
                ),
        );
        let family = self.devices[self.selected].product.family;
        let modes = [
            (
                Playback::Count,
                t!("По числу повторов", "Repeat a set number of times"),
            ),
            (Playback::Held, t!("Пока держу", "While held")),
            (
                Playback::SameKey,
                t!("До повторного нажатия", "Until pressed again"),
            ),
            (
                Playback::AnyKey,
                t!("До любой кнопки", "Until any button is pressed"),
            ),
        ];
        body = body.child(
            row().flex_wrap().children(
                modes
                    .into_iter()
                    .filter(|(mode, _)| drivers::supports_playback(family, &state.firmware, *mode))
                    .map(|(mode, name)| {
                        button(
                            cx,
                            format!("mode{mode:?}"),
                            name,
                            mode == r.data.playback,
                            Action::Playback(mode),
                        )
                    }),
            ),
        );
        if !r.data.events.is_empty() {
            let mut events = panel();
            for (i, e) in r.data.events.iter().enumerate() {
                let name = if e.mouse {
                    button_name(e.code as usize - 1)
                } else {
                    keys::label(e.code)
                };
                events = events.child(
                    row()
                        .child(note(format!("{:02}", i + 1)))
                        .child(if e.down {
                            t!("Нажать", "Press")
                        } else {
                            t!("Отпустить", "Release")
                        })
                        .child(name)
                        .child(space())
                        .child(button(
                            cx,
                            format!("delay-{i}"),
                            "−10",
                            false,
                            Action::Delay(i, -10),
                        ))
                        .child(tf!("{} мс", "{} ms", e.delay_ms))
                        .child(button(
                            cx,
                            format!("delay+{i}"),
                            "+10",
                            false,
                            Action::Delay(i, 10),
                        ))
                        .child(button(
                            cx,
                            format!("remove{i}"),
                            t!("Удалить", "Remove"),
                            false,
                            Action::Remove(i),
                        )),
                );
            }
            body = body.child(events);
        }
        body = body.child(
            panel()
                .child(note(t!(
                    "Назначить макрос на кнопку",
                    "Assign macro to a button"
                )))
                .child(
                    row()
                        .flex_wrap()
                        .children((0..state.buttons.len()).map(|i| {
                            button(
                                cx,
                                format!("target{i}"),
                                button_name(i),
                                i == self.button,
                                Action::Button(i),
                            )
                        })),
                )
                .child(button(
                    cx,
                    "bind",
                    t!("Назначить", "Assign"),
                    true,
                    Action::BindMacro,
                )),
        );
        body.child(
            panel()
                .child(
                    row()
                        .child(title(t!("На компьютере", "Local macros")))
                        .child(space())
                        .child(button(
                            cx,
                            "save-macro",
                            t!("Сохранить макрос", "Save macro"),
                            false,
                            Action::SaveMacro,
                        )),
                )
                .child(self.library(cx)),
        )
    }
    fn content(&self, cx: &Context<Self>) -> Div {
        if self.page == Page::App {
            return self.preferences(cx);
        }
        if let [Change::Set(Key::DpiCount, n)] = self.pending.as_slice()
            && let Some(count) = self.state.as_ref().and_then(|s| s.setting(Key::DpiCount))
            && *n == count.value - 1
        {
            return panel()
                .child(title(tf!(
                    "Убрать DPI {} из списка?",
                    "Remove DPI {} from the list?",
                    count.value
                )))
                .child(
                    row()
                        .child(button(
                            cx,
                            "confirm",
                            t!("Убрать", "Remove"),
                            true,
                            Action::Confirm,
                        ))
                        .child(button(
                            cx,
                            "cancel",
                            t!("Отмена", "Cancel"),
                            false,
                            Action::Cancel,
                        )),
                );
        }
        if !self.pending.is_empty() {
            return panel()
                .child(title(t!("Записать в память мыши?", "Save to the mouse?")))
                .children(self.pending.iter().map(|c| div().child(summary(c))))
                .when(self.pending.len() > 1, |p| {
                    p.child(note(t!(
                        "Настройки записываются по очереди. Если запись прервётся, мышь сохранит уже внесённые изменения.",
                        "Settings are written one at a time. If the write is interrupted, the mouse keeps the changes that were already saved."
                    )))
                })
                .child(
                    row()
                        .child(button(cx, "confirm", t!("Записать", "Save"), true, Action::Confirm))
                        .child(button(cx, "cancel", t!("Отмена", "Cancel"), false, Action::Cancel)),
                );
        }
        if self.page == Page::Battery {
            return self.power_page(cx);
        }
        let Some(state) = &self.state else {
            if self.busy {
                return panel().child(title(t!("Подключение…", "Connecting…")));
            }
            let mut card = panel()
                .child(title(if self.devices.is_empty() {
                    t!("Мышь не найдена", "No mouse found")
                } else {
                    t!("Не удалось прочитать настройки", "Could not read settings")
                }))
                .child(note(t!(
                    "Подключите мышь по кабелю или через USB-приёмник, пошевелите её и нажмите «Обновить». Закройте VGN Hub, если он открыт.",
                    "Connect the mouse by cable or USB receiver, move it, then click Refresh. Close VGN Hub if it’s open."
                )));
            if cfg!(target_os = "linux") {
                card = card.child(note(t!(
                    "Для доступа к hidraw установите правило linux/70-vgn-tools.rules в /etc/udev/rules.d/ и переподключите мышь.",
                    "For hidraw access, install linux/70-vgn-tools.rules in /etc/udev/rules.d/ and reconnect the mouse."
                )));
            }
            return card.child(row().child(button(
                cx,
                "again",
                t!("Обновить", "Refresh"),
                true,
                Action::Scan,
            )));
        };
        match self.page {
            Page::Macros => self.macros(state, cx),
            Page::Buttons => self.buttons(state, cx),
            Page::Device => {
                let d = &self.devices[self.selected];
                panel()
                    .child(title(model_label(if state.model.is_empty() {
                        d.product.name
                    } else {
                        &state.model
                    }).to_owned()))
                    .child(self.gallery(cx))
                    .when(state.pair && state.settings.is_empty(), |p| {
                        p.child(note(t!(
                            "Приёмник подключён. Включите мышь или пошевелите ей — настройки появятся автоматически.",
                            "Receiver connected. Turn on or move the mouse and the settings will appear automatically."
                        )))
                    })
                    .child(note(format!(
                        "USB {:04X}:{:04X}   /   {}",
                        d.vid, d.pid, d.product.family
                    )))
                    .when(!state.firmware.is_empty(), |p| {
                        p.child(tf!("Прошивка: {}", "Firmware: {}", state.firmware))
                    })
                    .child(
                        row()
                            .flex_wrap()
                            .when(state.pair, |r| {
                                r.child(button(cx, "pair", t!("Сопряжение", "Pair"), false, Action::Pair))
                            })
                            .when(state.reset, |r| {
                                r.child(button(
                                    cx,
                                    "reset",
                                    t!("Сбросить настройки", "Reset settings"),
                                    false,
                                    Action::Reset,
                                ))
                            }),
                    )
                    .child(note(t!("Для обновления прошивки откройте VGN Hub в браузере.", "To update the firmware, open VGN Hub in your browser.")))
                    .child(row().child(button(cx, "hub", t!("Открыть VGN Hub", "Open VGN Hub"), false, Action::Hub)))
            }
            _ => self.fields(state, cx),
        }
    }
}

fn quit_dialog(cx: &Context<Hub>) -> Div {
    let card = panel()
        .child(title(t!("Выйти из VGN Tools?", "Quit VGN Tools?")))
        .child(note(t!(
            "Уведомления о низком заряде перестанут приходить.",
            "You’ll stop receiving low battery alerts."
        )))
        .child(
            row()
                .justify_end()
                .child(button(
                    cx,
                    "cancel-quit",
                    t!("Отмена", "Cancel"),
                    true,
                    Action::CancelQuit,
                ))
                .child(button(
                    cx,
                    "confirm-quit",
                    t!("Выйти", "Quit"),
                    false,
                    Action::ConfirmQuit,
                )),
        );
    modal("quit-dialog", card, 380.)
}

fn modal(id: &'static str, card: Div, width: f32) -> Div {
    let card = card
        .id(id)
        .occlude()
        .w(px(width))
        .border_1()
        .border_color(rgb(theme().border))
        .shadow_lg();
    motion::popup(id, card, div().bg(gpui::rgba(0x00000088)), 0.)
}

pub(super) struct Parts {
    surface: Entity<Surface>,
    palette: Entity<ColorPopup>,
}

impl Parts {
    fn new(cx: &mut Context<Hub>) -> Self {
        let hub = cx.entity();
        let surface = cx.new(|cx| Surface {
            hub: hub.downgrade(),
            _watch: cx.observe(&hub, |_, _, cx| cx.notify()),
        });
        let palette = cx.new(|_| ColorPopup(hub.downgrade()));
        Self { surface, palette }
    }

    pub(super) fn refresh_palette(&self, cx: &mut Context<Hub>) {
        self.palette.update(cx, |_, cx| cx.notify());
    }
}

struct Surface {
    hub: WeakEntity<Hub>,
    _watch: Subscription,
}

impl Render for Surface {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.hub.update(cx, |hub, cx| hub.surface(cx)).unwrap()
    }
}

struct ColorPopup(WeakEntity<Hub>);

impl Render for ColorPopup {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.0
            .update(cx, |hub, cx| {
                let Some(popup) = hub.color_popup(cx) else {
                    return div();
                };
                let hub = cx.weak_entity();
                // The card and backdrop occlude the root hitbox. Capture without
                // a hitbox so dragging also works outside the card.
                popup.child(
                    canvas(
                        |_, _, _| (),
                        move |_, _, window, _| {
                            window.on_mouse_event(move |e: &MouseMoveEvent, phase, _, cx| {
                                if phase == DispatchPhase::Capture && e.dragging() {
                                    let _ = hub.update(cx, |hub, cx| {
                                        if hub.pick_color(e.position, false, cx) {
                                            cx.stop_propagation();
                                        }
                                    });
                                }
                            });
                        },
                    )
                    .absolute()
                    .size_full(),
                )
            })
            .unwrap()
    }
}

impl Hub {
    fn color_popup(&self, cx: &Context<Self>) -> Option<Div> {
        let edit = self.edit.as_ref()?;
        let picker = edit.picker.as_ref()?;
        if let Some(gradient) = &self.gradient {
            return Some(palette::gradient_editor(edit, picker, gradient, cx));
        }
        let original = if edit.key == APP_ACCENT {
            self.settings.accent
        } else {
            self.state.as_ref()?.setting(edit.key)?.value as u32
        };
        Some(palette::editor(edit, picker, original, cx))
    }

    fn surface(&self, cx: &Context<Self>) -> Div {
        let ready = self.state.is_some() && !self.waiting_for_mouse();
        let mut side = column()
            .w(px(SIDEBAR_WIDTH))
            .h_full()
            .flex_shrink_0()
            .bg(rgb(theme().side))
            .p(px(GUTTER))
            .gap_2()
            .child(
                self.device_card()
                    .min_h(px(78.))
                    .flex_shrink_0()
                    .with_animation("mouse-info", transition(320), |card, t| {
                        card.relative().left(px(-10. * (1. - t))).opacity(t)
                    }),
            )
            .child(div().h(px(1.)).bg(rgb(theme().button)).my_1());
        let mut nav = column().gap_1();
        let mut indicator = None;
        for (i, page) in Page::ALL
            .into_iter()
            .filter(|page| self.has_page(*page))
            .enumerate()
        {
            let active = self.page == page;
            if active {
                indicator = Some(i as f32 * 52.);
            }
            let hover = self.hovered_page == Some(page);
            nav = nav.child(
                clickable(cx, format!("nav{page:?}"), false, Action::Page(page))
                    .rounded_md()
                    .on_hover(cx.listener(move |hub, over: &bool, _, cx| {
                        if *over {
                            hub.hovered_page = Some(page);
                        } else if hub.hovered_page == Some(page) {
                            hub.hovered_page = None;
                        }
                        cx.notify();
                    }))
                    .flex()
                    .items_center()
                    .gap_3()
                    .child(controls::menu_icon(page, active))
                    .child(page_name(page))
                    .text_base()
                    .h(px(48.))
                    .with_spring(
                        ("nav-hover", page as usize),
                        controls::selection_spring(hover),
                        move |item, t| {
                            use gpui::{Interpolate, Rgba};
                            let t = t.clamp(0., 1.);
                            item.pl(px(GUTTER + t * 4.))
                                .bg(Rgba::interpolate(
                                    rgb(if active {
                                        mix(theme().button, accent(), 6)
                                    } else {
                                        theme().side
                                    }),
                                    rgb(if active {
                                        mix(theme().button, accent(), 12)
                                    } else {
                                        theme().hover
                                    }),
                                    t,
                                ))
                                .text_color(Rgba::interpolate(
                                    rgb(if active { theme().ink } else { theme().muted }),
                                    rgb(theme().ink),
                                    t,
                                ))
                        },
                    ),
            );
        }
        if let Some(top) = indicator {
            nav = nav.relative().child(
                div()
                    .absolute()
                    .left_0()
                    .w(px(3.))
                    .rounded_full()
                    .bg(rgb(accent()))
                    .with_spring(
                        "section-marker",
                        gpui::SpringAnimation::new(gpui::SpringConfig::new(740., 46., 1.))
                            .to(top)
                            .with_epsilon(0.1),
                        move |marker, y| {
                            let stretch = ((y - top).abs() * 0.13).min(14.);
                            marker.top(px(y + 10. - stretch * 0.5)).h(px(28. + stretch))
                        },
                    ),
            );
        }
        side = side.child(
            motion::Scroll {
                viewport: column().id("navigation").flex_1().min_h_0(),
                body: nav,
            }
            .with_animation("mouse-pages", transition(300), |mut nav, t| {
                nav.viewport = nav
                    .viewport
                    .relative()
                    .top(px(8. * (1. - t)))
                    .opacity(0.2 + 0.8 * t);
                nav
            }),
        );
        if let Err(e) = &self.tray {
            side = side.child(note(tf!(
                "Трей недоступен: {e}",
                "System tray unavailable: {e}"
            )));
        }
        side = side.child(button(cx, "quit", t!("Выйти", "Quit"), false, Action::Quit));
        let header = row()
            .flex_shrink_0()
            .h(px(52.))
            .px(px(GUTTER))
            .bg(rgb(theme().header))
            .child(controls::brand())
            .child(releases::badge(&self.updates, cx))
            .child(space())
            .child(self.refresh_button(cx));
        let mut main = column()
            .flex_1()
            .min_w_0()
            .h_full()
            .px(px(GUTTER))
            .pt(px(GUTTER))
            .child(
                row()
                    .items_center()
                    .flex_shrink_0()
                    .child(
                        div()
                            .text_xl()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(Caption(
                                "page-title",
                                if self.state.is_some()
                                    || matches!(self.page, Page::App | Page::Battery)
                                {
                                    page_name(self.page)
                                } else {
                                    page_name(Page::Device)
                                }
                                .into(),
                            )),
                    )
                    .child(space())
                    .when(!self.status.is_empty(), |r| {
                        r.child(
                            note(self.status.clone())
                                .min_w_0()
                                .flex_shrink_1()
                                .text_color(rgb(if self.error {
                                    theme().red
                                } else {
                                    theme().muted
                                })),
                        )
                    }),
            );
        if self.page == Page::App {
            main = main.child(self.settings_tabs(cx));
        }
        if self.devices.len() > 1 {
            main = main.child(
                row()
                    .flex_wrap()
                    .children(self.devices.iter().enumerate().map(|(i, d)| {
                        button(
                            cx,
                            format!("device{i}"),
                            format!("{} · {:04X}", model_label(d.product.name), d.pid),
                            self.selected == i,
                            Action::Select(i),
                        )
                    })),
            );
        }
        main = main.child(motion::Scroll {
            viewport: column()
                .id(SharedString::from(format!(
                    "scroll{:?}-{:?}-{}-{}",
                    self.page,
                    self.settings_tab,
                    self.selected,
                    self.pending.is_empty(),
                )))
                .flex_1()
                .min_h_0()
                .mt(px(-12.)),
            body: div()
                .relative()
                .pt(px(12.))
                .pb(px(GUTTER))
                .child(self.content(cx).with_animation(
                    ("enter", usize::from(ready && self.page == Page::Device)),
                    transition(250),
                    |body, t| body.opacity(0.18 + 0.82 * t).mt(px(12. * (1. - t))),
                ))
                .child(section_edge()),
        });
        div()
            .size_full()
            .flex()
            .flex_col()
            .child(header)
            .child(div().flex().flex_1().min_h_0().child(side).child(main))
    }
}

impl Render for Hub {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        theme::scale_window(window, self.settings.scale);
        self.geometry.foreground = window.is_window_active() && window.is_visible();
        let closing = self.update_dialog.exit_progress(window, cx);
        self.window_icon.sync(window, settings::accent());
        self.power.track_dpi(
            (self.page == Page::Dpi
                || self.settings.osd.enabled
                || self.quick_open
                || self.settings.dpi_accent)
                && self
                    .state
                    .as_ref()
                    .is_some_and(|s| s.setting(Key::ActiveDpi).is_some()),
        );
        let show_palette = self.exit != Exit::Confirm
            && self.update_dialog == UpdateDialog::Closed
            && self.edit.as_ref().is_some_and(|edit| edit.picker.is_some());
        let parts = self.parts.get_or_insert_with(|| Parts::new(cx));
        let surface = parts.surface.clone();
        let surface = if show_palette {
            // Only palette pointer motion invalidates the popup; replay the unchanged
            // window behind it instead of rebuilding the DPI controls for each sample.
            surface
                .cached(div().size_full().style().clone())
                .into_any_element()
        } else {
            surface.into_any_element()
        };
        let popup = if show_palette {
            Some(parts.palette.clone().into_any_element())
        } else if self.exit == Exit::Confirm {
            Some(quit_dialog(cx).into_any_element())
        } else if self.update_dialog != UpdateDialog::Closed {
            Some(
                releases::dialog(&self.updates, cx)
                    .pt(px(36. * closing))
                    .opacity(1. - closing)
                    .into_any_element(),
            )
        } else {
            None
        };
        div()
            .image_cache(gpui::retain_all("mouse-art"))
            .relative()
            .size_full()
            .flex()
            .flex_col()
            .bg(rgb(theme().bg))
            .text_color(rgb(theme().ink))
            .text_base()
            .track_focus(&self.focus)
            .on_mouse_move(cx.listener(|hub, e: &MouseMoveEvent, _, cx| {
                if e.dragging() && hub.drag.is_some() {
                    hub.preview(e.position.x, cx);
                }
            }))
            .on_mouse_up(gpui::MouseButton::Left, cx.listener(Self::finish_drag))
            .on_mouse_up_out(gpui::MouseButton::Left, cx.listener(Self::finish_drag))
            .on_key_down(cx.listener(Self::key_down))
            .on_key_up(cx.listener(|hub, e: &KeyUpEvent, _, cx| {
                if hub.recorder.active
                    && let Some(code) = keys::hid(&e.keystroke.key)
                {
                    hub.recorder.push(code, false);
                    cx.notify();
                }
            }))
            .on_modifiers_changed(cx.listener(|hub, e: &ModifiersChangedEvent, _, cx| {
                if hub.recorder.active {
                    hub.recorder.update_modifiers(keys::modifiers(e.modifiers));
                    cx.notify();
                }
            }))
            .child(surface)
            .when_some(popup, |window, popup| window.child(popup))
    }
}
