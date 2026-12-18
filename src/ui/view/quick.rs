use super::*;
use crate::desktop::overlay;
use gpui::{
    App, Bounds, Pixels, Point, WindowBackgroundAppearance, WindowBounds, WindowKind,
    WindowOptions, point, px, relative, size,
};
use std::rc::Rc;

const FAVORITES: &[(&str, Key)] = &[
    ("dpi", Key::ActiveDpi),
    ("profile", Key::Profile),
    ("rate", Key::Rate),
    ("lod", Key::Lod),
    ("sleep", Key::Sleep),
    ("debounce", Key::Debounce),
    ("motion-sync", Key::MotionSync),
    ("ripple", Key::Ripple),
    ("angle-snap", Key::AngleSnap),
    ("rotation", Key::Rotation),
    ("performance", Key::Performance),
    ("sensor-mode", Key::SensorMode),
    ("long-range", Key::LongRange),
    ("scroll-reverse", Key::ScrollReverse),
    ("receiver-led", Key::ReceiverLed),
    ("delay-mode", Key::DelayMode),
];

pub(in crate::ui) fn default_favorites() -> Vec<String> {
    ["dpi", "profile", "rate"]
        .into_iter()
        .map(String::from)
        .collect()
}

fn favorite_label(key: Key) -> SharedString {
    match key {
        Key::ActiveDpi => t!("Чувствительность · DPI", "Sensitivity · DPI").into(),
        Key::Profile => t!("Профиль", "Profile").into(),
        _ => label(key),
    }
}

impl Hub {
    pub(super) fn quick_preferences(&self, cx: &Context<Self>) -> Option<Div> {
        let state = self.state.as_ref()?;
        let mut supported = FAVORITES
            .iter()
            .filter(|&&(_, key)| favorite_setting(state, key).is_some())
            .peekable();
        supported.peek()?;
        Some(
            panel()
                .gap_1()
                .child(title(t!(
                    "Избранное в быстрых настройках",
                    "Quick settings favorites"
                )))
                .child(note(t!(
                    "Выберите, какие параметры показывать в трее.",
                    "Choose which controls to show in the tray."
                )))
                .child(
                    row()
                        .mt_1()
                        .flex_wrap()
                        .children(supported.map(|&(id, key)| {
                            button(
                                cx,
                                id,
                                favorite_label(key),
                                is_favorite(self, id),
                                Action::Favorite(id.to_owned()),
                            )
                        })),
                ),
        )
    }
}

pub(super) fn supported(_cx: &App) -> bool {
    #[cfg(target_os = "linux")]
    if _cx.compositor_name() == "Wayland" {
        return false;
    }
    true
}

struct Quick {
    hub: Entity<Hub>,
    focus: FocusHandle,
    area: Bounds<Pixels>,
    anchor: Point<Pixels>,
    applied: Option<Bounds<Pixels>>,
    drag: Option<(Rc<overlay::Popup>, Point<Pixels>)>,
    moved_to: Option<Point<Pixels>>,
    move_task: Option<gpui::Task<()>>,
}

pub(crate) fn close_quick(cx: &mut App) -> bool {
    let Some(panel) = cx.windows().into_iter().find_map(|w| w.downcast::<Quick>()) else {
        return false;
    };
    panel.update(cx, |_, w, _| w.remove_window()).is_ok()
}

fn click_anchor(screen: &overlay::Screen, x: f32, y: f32) -> Point<Pixels> {
    if (x, y) == (0., 0.) {
        return screen.bounds.bottom_right();
    }
    #[cfg(windows)]
    {
        let scale = screen.map_bounds.size.width / screen.bounds.size.width;
        return point(px(x / scale), px(y / scale));
    }
    #[cfg(target_os = "linux")]
    point(px(x), px(y))
}

#[cfg(target_os = "linux")]
fn x11_work_area(area: Bounds<Pixels>, cx: &App) -> Option<Bounds<Pixels>> {
    use x11rb::{
        connection::Connection as _,
        protocol::xproto::{AtomEnum, ConnectionExt as _},
    };

    let (conn, index) = x11rb::connect(None).ok()?;
    let screen = &conn.setup().roots[index];
    let desktop = conn.intern_atom(true, b"_NET_CURRENT_DESKTOP").ok()?;
    let work_area = conn.intern_atom(true, b"_NET_WORKAREA").ok()?;
    let desktop = conn
        .get_property(
            false,
            screen.root,
            desktop.reply().ok()?.atom,
            AtomEnum::CARDINAL,
            0,
            1,
        )
        .ok()?
        .reply()
        .ok()?
        .value32()?
        .next()?;
    let work_area = conn
        .get_property(
            false,
            screen.root,
            work_area.reply().ok()?.atom,
            AtomEnum::CARDINAL,
            desktop.checked_mul(4)?,
            4,
        )
        .ok()?
        .reply()
        .ok()?;
    let mut values = work_area.value32()?;
    let scale = cx.primary_display()?.bounds().size.width / f32::from(screen.width_in_pixels);
    let x = scale * values.next()? as i32 as f32;
    let y = scale * values.next()? as i32 as f32;
    let right = (x + scale * values.next()? as f32).min(area.right());
    let bottom = (y + scale * values.next()? as f32).min(area.bottom());
    let left = x.max(area.left());
    let top = y.max(area.top());
    (left < right && top < bottom)
        .then(|| Bounds::new(point(left, top), size(right - left, bottom - top)))
}

fn placement(
    area: Bounds<Pixels>,
    anchor: Point<Pixels>,
    moved: Option<Point<Pixels>>,
    height: f32,
) -> Bounds<Pixels> {
    let margin = px(10.).min(area.size.width / 4.).min(area.size.height / 4.);
    let dimensions = size(
        px(374.).min(area.size.width - margin * 2.),
        px(height).min(area.size.height - margin * 2.),
    );
    let left = anchor.x - dimensions.width / 2.;
    let top = if anchor.y < area.center().y {
        anchor.y + margin
    } else {
        anchor.y - dimensions.height - margin
    };
    let min_left = area.left() + margin;
    let min_top = area.top() + margin;
    let desired = moved.unwrap_or_else(|| point(left, top));
    Bounds::new(
        point(
            desired.x.clamp(
                min_left,
                (area.right() - margin - dimensions.width).max(min_left),
            ),
            desired.y.clamp(
                min_top,
                (area.bottom() - margin - dimensions.height).max(min_top),
            ),
        ),
        dimensions,
    )
}

fn cursor_screen(cx: &App) -> Option<overlay::Screen> {
    let screen = overlay::select(overlay::screens(cx), "cursor")?;
    #[cfg(target_os = "linux")]
    let screen = overlay::Screen {
        bounds: x11_work_area(screen.bounds, cx).unwrap_or(screen.bounds),
        ..screen
    };
    Some(screen)
}

pub(crate) fn quick_click(cx: &mut App, hub: Entity<Hub>, x: f32, y: f32) {
    if !supported(cx) || !hub.read(cx).settings.quick_panel || hub.read(cx).exit != Exit::Running {
        crate::show(cx, hub);
        return;
    }
    if close_quick(cx) {
        return;
    }
    let Some(screen) = cursor_screen(cx) else {
        return crate::show(cx, hub);
    };
    let area = screen.bounds;
    let anchor = click_anchor(&screen, x, y);
    let bounds = placement(area, anchor, None, quick_height(hub.read(cx)));
    let owner = hub.clone();
    let opening = cx.open_window(
        WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            display_id: Some(screen.id),
            titlebar: None,
            kind: WindowKind::PopUp,
            focus: true,
            is_movable: false,
            is_resizable: false,
            is_minimizable: false,
            window_background: WindowBackgroundAppearance::Transparent,
            ..Default::default()
        },
        move |window, cx| {
            cx.new(|cx: &mut Context<Quick>| {
                owner.update(cx, |hub, _| {
                    hub.quick_open = true;
                    hub.power.track_dpi(hub.track_osd());
                });
                cx.on_release(|panel, cx| {
                    panel.hub.update(cx, |hub, _| {
                        hub.quick_open = false;
                        hub.power.track_dpi(
                            hub.track_osd() || (hub.parts.is_some() && hub.page == Page::Dpi),
                        );
                    })
                })
                .detach();
                cx.observe(&owner, |_, _, cx| cx.notify()).detach();
                cx.observe_window_activation(window, |_, w, _| {
                    if !w.is_window_active() {
                        w.remove_window();
                    }
                })
                .detach();
                let focus = cx.focus_handle();
                focus.focus(window, cx);
                window.activate_window();
                Quick {
                    hub: owner,
                    focus,
                    area,
                    anchor,
                    applied: Some(bounds),
                    drag: None,
                    moved_to: None,
                    move_task: None,
                }
            })
        },
    );
    cx.spawn(async move |cx| {
        if let Err(e) = opening.await {
            eprintln!("VGN Tools: {e:#}");
            cx.update(|cx| crate::show(cx, hub));
        }
    })
    .detach();
}

fn live(hub: &Hub) -> Option<&State> {
    hub.state.as_ref().filter(|_| {
        !hub.waiting_for_mouse() && (!hub.power.has_battery || hub.power.shown.is_some())
    })
}

fn editable(hub: &Hub) -> bool {
    !hub.busy
        && hub.exit == Exit::Running
        && hub.pending.is_empty()
        && hub.edit.is_none()
        && !hub.recorder.active
        && !hub.shortcut
        && hub.update_dialog == UpdateDialog::Closed
}

fn is_favorite(hub: &Hub, id: &str) -> bool {
    hub.settings.quick_favorites.iter().any(|entry| entry == id)
}

fn favorite_setting(state: &State, key: Key) -> Option<&Setting> {
    if key == Key::Rotation
        && state
            .setting(Key::Extra("Коррекция угла сенсора"))
            .is_some_and(|s| s.value == 0)
    {
        return None;
    }
    state.setting(key)
}

fn favorites<'a>(hub: &'a Hub, state: &'a State) -> impl Iterator<Item = &'a Setting> {
    FAVORITES
        .iter()
        .filter(move |&&(id, _)| is_favorite(hub, id))
        .filter_map(move |&(_, key)| favorite_setting(state, key))
}

fn levels<'a>(state: &'a State, active: &'a Setting) -> impl Iterator<Item = u8> + 'a {
    dpi::visible_levels(state).filter(|&i| active.accepts(i.into()))
}

fn options(setting: &Setting) -> impl Iterator<Item = i32> + '_ {
    let range = (setting.choices.is_empty() && setting.step > 0)
        .then(|| (setting.min..=setting.max).step_by(setting.step as usize));
    setting
        .choices
        .iter()
        .copied()
        .chain(range.into_iter().flatten())
}

const CHOICE_COLUMNS: usize = 4;
const DEVICE_COLUMNS: usize = 2;
const CHOICE_HEIGHT: f32 = 32.;
const SECTION_GAP: f32 = 8.;
const ROW_GAP: f32 = 6.;
const LABEL_HEIGHT: f32 = 18.;
const HEAD_HEIGHT: f32 = 44.;
const DEVICE_HEIGHT: f32 = 44.;

fn option_count(state: &State, setting: &Setting) -> usize {
    if setting.key == Key::ActiveDpi {
        levels(state, setting).count()
    } else {
        options(setting).take(13).count()
    }
}

fn quick_height(hub: &Hub) -> f32 {
    let height_for =
        |rows, item_height| SECTION_GAP + LABEL_HEIGHT + (item_height + ROW_GAP) * rows as f32;
    let meter = if hub.state.as_ref().and(hub.power.shown).is_some() {
        9.
    } else {
        0.
    };
    let mut height = 2. * (GUTTER + 1. + SECTION_GAP + CHOICE_HEIGHT) + HEAD_HEIGHT + meter;
    if hub.devices.len() > 1 {
        height += height_for(hub.devices.len().div_ceil(DEVICE_COLUMNS), DEVICE_HEIGHT);
    }
    if hub.error {
        height += 42.;
    }
    if hub.busy && !hub.status.is_empty() || !hub.busy && !editable(hub) {
        height += 42.;
    }
    if let Some(state) = live(hub) {
        let mut count = 0;
        for setting in favorites(hub, state) {
            let choices = option_count(state, setting);
            if choices != 0 {
                count += 1;
                let rows = if choices > 12 {
                    1
                } else {
                    choices.div_ceil(CHOICE_COLUMNS)
                };
                height += height_for(rows, CHOICE_HEIGHT);
            }
        }
        if count == 0 {
            height += 42.;
        }
    } else if editable(hub) {
        height += CHOICE_HEIGHT + SECTION_GAP;
    }
    height.min(560.)
}

fn quick_button(id: impl Into<SharedString>, selected: bool) -> Stateful<Div> {
    let tint = accent();
    row()
        .id(id.into())
        .relative()
        .justify_center()
        .gap_1()
        .min_w_0()
        .h(px(CHOICE_HEIGHT))
        .rounded_md()
        .bg(if selected {
            rgb(tint).opacity(0.13)
        } else {
            rgb(theme().button)
        })
        .border_1()
        .border_color(rgb(if selected { tint } else { theme().button }))
        .text_color(rgb(if selected { tint } else { theme().ink }))
        .font_weight(FontWeight::SEMIBOLD)
}

fn with_action(
    item: Stateful<Div>,
    hub: &Hub,
    action: Option<Action>,
    cx: &Context<Quick>,
) -> Stateful<Div> {
    let item = item.on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation());
    let Some(action) = action.filter(|_| editable(hub)) else {
        return item;
    };
    let selected = hub.selected;
    item.cursor_pointer()
        .child(motion::Hover { round: false })
        .on_click(cx.listener(move |panel, _, _, cx| {
            panel.hub.update(cx, |hub, cx| {
                if !editable(hub)
                    || match action {
                        Action::Choose(key, value) => {
                            hub.selected != selected
                                || live(hub)
                                    .and_then(|s| favorite_setting(s, key))
                                    .is_none_or(|s| !s.accepts(value))
                        }
                        Action::Select(index) => {
                            index == hub.selected || index >= hub.devices.len()
                        }
                        _ => false,
                    }
                {
                    return;
                }
                if let Err(e) = hub.handle(action.clone(), cx) {
                    hub.fail(e);
                }
                cx.notify();
            });
        }))
}

fn choice(
    hub: &Hub,
    setting: &Setting,
    index: i32,
    text: String,
    color: Option<u32>,
    cx: &Context<Quick>,
) -> Stateful<Div> {
    let key = setting.key;
    let selected = setting.value == index;
    let two_lines = text.contains('\n');
    let item = quick_button(format!("quick-{key:?}-{index}"), selected)
        .flex_1()
        .when_some(color, |r, c| {
            r.child(div().size_2().flex_shrink_0().rounded_full().bg(rgb(c)))
        })
        .child(
            div()
                .min_w_0()
                .text_center()
                .line_height(px(15.))
                .text_size(px(if two_lines { 12. } else { 13. }))
                .when(!two_lines, |d| d.truncate())
                .child(text),
        );
    with_action(
        item,
        hub,
        (!selected).then_some(Action::Choose(key, index)),
        cx,
    )
}

fn group(
    label: impl Into<SharedString>,
    columns: usize,
    entries: impl Iterator<Item = Stateful<Div>>,
) -> Div {
    let mut body = column()
        .gap(px(ROW_GAP))
        .child(note(label).line_height(px(LABEL_HEIGHT)));
    let mut line = row().gap(px(6.));
    for (i, item) in entries.enumerate() {
        if i > 0 && i % columns == 0 {
            body = body.child(line);
            line = row().gap(px(6.));
        }
        line = line.child(item);
    }
    body.child(line)
}

fn option_label(setting: &Setting, v: i32) -> String {
    match setting.key {
        Key::SensorMode if v == 0 => t!("Обычный", "Normal").into(),
        Key::SensorMode if v == 2 => t!("Производительный", "Performance").into(),
        Key::LongRange | Key::Profile | Key::ActiveDpi => value(setting.key, v),
        _ if setting.choices.is_empty()
            && (setting.min, setting.max, setting.step) == (0, 1, 1) =>
        {
            if v == 0 {
                t!("Выкл.", "Off")
            } else {
                t!("Вкл.", "On")
            }
            .into()
        }
        _ => value(setting.key, v),
    }
}

fn neighbors(setting: &Setting) -> (Option<i32>, Option<i32>) {
    if !setting.choices.is_empty() {
        return (
            setting
                .choices
                .iter()
                .copied()
                .filter(|&v| v < setting.value)
                .max(),
            setting
                .choices
                .iter()
                .copied()
                .filter(|&v| v > setting.value)
                .min(),
        );
    }
    let min = i64::from(setting.min);
    let span = i64::from(setting.max) - min;
    let step = i64::from(setting.step);
    let offset = i64::from(setting.value) - min;
    let before = (offset - 1).div_euclid(step).min(span / step) * step;
    let after = (offset.div_euclid(step) + 1).max(0) * step;
    let at = |i| (0..=span).contains(&i).then(|| (min + i) as i32);
    (at(before), at(after))
}

fn favorite_group(hub: &Hub, state: &State, setting: &Setting, cx: &Context<Quick>) -> Option<Div> {
    let key = setting.key;
    let label = favorite_label(key);
    let count = option_count(state, setting);
    if count == 0 {
        return None;
    }
    if key == Key::ActiveDpi {
        return Some(group(
            label,
            CHOICE_COLUMNS,
            levels(state, setting).map(|i| {
                let x = state.setting(Key::DpiX(i)).unwrap().value;
                let text = match state.setting(Key::DpiY(i)) {
                    Some(y) if y.value != x => format!("{x}\n{}", y.value),
                    _ => x.to_string(),
                };
                choice(
                    hub,
                    setting,
                    i.into(),
                    text,
                    state.setting(Key::Color(i)).map(|v| v.value as u32),
                    cx,
                )
            }),
        ));
    }
    if count <= 12 {
        let columns = if key == Key::SensorMode {
            2
        } else {
            CHOICE_COLUMNS
        };
        return Some(group(
            label,
            columns,
            options(setting).map(|v| choice(hub, setting, v, option_label(setting, v), None, cx)),
        ));
    }
    let (previous, next) = neighbors(setting);
    let step = |glyph, id, target: Option<i32>| {
        with_action(
            quick_button(format!("quick-{key:?}-{id}"), false)
                .flex_shrink_0()
                .w(px(42.))
                .when(target.is_none(), |d| d.opacity(0.45))
                .child(glyph),
            hub,
            target.map(|v| Action::Choose(key, v)),
            cx,
        )
    };
    Some(
        column()
            .gap(px(ROW_GAP))
            .child(note(label).line_height(px(LABEL_HEIGHT)))
            .child(
                row()
                    .gap(px(6.))
                    .child(step("−", "previous", previous))
                    .child(
                        div()
                            .flex_1()
                            .text_center()
                            .child(value(key, setting.value)),
                    )
                    .child(step("+", "next", next)),
            ),
    )
}

fn transport(device: &Device) -> &'static str {
    if device.product.receiver {
        t!("2,4 ГГц", "2.4 GHz")
    } else {
        "USB"
    }
}

fn devices(hub: &Hub, cx: &Context<Quick>) -> Div {
    group(
        t!("Подключённые мыши", "Connected mice"),
        DEVICE_COLUMNS,
        hub.devices.iter().enumerate().map(|(i, device)| {
            let selected = i == hub.selected;
            let item = quick_button(format!("quick-device-{i}"), selected)
                .flex_1()
                .h(px(DEVICE_HEIGHT))
                .px_1()
                .child(
                    column()
                        .w_full()
                        .min_w_0()
                        .gap_0()
                        .items_center()
                        .child(
                            div()
                                .w_full()
                                .text_center()
                                .text_sm()
                                .truncate()
                                .child(model_label(device.product.name)),
                        )
                        .child(
                            note(format!(
                                "{} · {:04X} · #{}",
                                transport(device),
                                device.pid,
                                i + 1
                            ))
                            .w_full()
                            .text_center()
                            .truncate()
                            .text_xs(),
                        ),
                );
            with_action(item, hub, (!selected).then_some(Action::Select(i)), cx)
        }),
    )
}

fn footer(text: &'static str, quit: bool, cx: &Context<Quick>) -> Stateful<Div> {
    div()
        .id(if quit { "quick-quit" } else { "quick-open" })
        .relative()
        .rounded_md()
        .h(px(CHOICE_HEIGHT))
        .px_3()
        .flex()
        .items_center()
        .justify_center()
        .when(!quit, |d| d.flex_1().bg(rgb(theme().button)))
        .text_sm()
        .font_weight(FontWeight::MEDIUM)
        .cursor_pointer()
        .child(text)
        .child(motion::Hover { round: false })
        .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .on_click(cx.listener(move |panel, _, window, cx| {
            let hub = panel.hub.clone();
            if quit {
                hub.update(cx, |h, cx| h.request_quit(cx));
            }
            window.remove_window();
            cx.defer(move |cx| crate::show(cx, hub));
        }))
}

impl Quick {
    fn finish_drag(&mut self, cx: &mut Context<Self>) {
        let Some((popup, grab)) = self.drag.take() else {
            return;
        };
        self.move_task = None;
        // Choose the work area on release, not on every mouse move (X11 queries RandR).
        if let Some(screen) = cursor_screen(cx) {
            self.area = screen.bounds;
            if let Ok(pointer) = popup.pointer_on(&screen) {
                self.moved_to = Some(pointer - grab);
            }
        }
        self.applied = None;
        cx.notify();
    }
}

impl Render for Quick {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let hub = self.hub.read(cx);
        hub.sync_theme(cx);
        let bounds = placement(self.area, self.anchor, self.moved_to, quick_height(hub));
        if self.drag.is_none() && self.applied != Some(bounds) {
            self.applied = Some(bounds);
            if let Err(e) = overlay::resize_panel(window, bounds) {
                eprintln!("VGN Tools: {e:#}");
            }
        }
        let state = live(hub);
        let device = hub.devices.get(hub.selected);
        let name = hub
            .state
            .as_ref()
            .map(|s| s.model.as_str())
            .filter(|s| !s.is_empty())
            .or_else(|| device.map(|d| d.product.name))
            .unwrap_or("VGN Tools");
        let mut info = if state.is_some() {
            row().children(device.map(|d| note(transport(d))))
        } else {
            row().child(note(if hub.busy {
                t!("Чтение настроек…", "Reading mouse settings…")
            } else if device.is_none() {
                t!("Мышь не найдена", "No mouse detected")
            } else {
                t!(
                    "Подвигайте мышью, чтобы разбудить её",
                    "Move the mouse to wake it up"
                )
            }))
        };
        if let Some(rate) = state.and_then(|s| s.setting(Key::Rate)) {
            info = info
                .child(note("·"))
                .child(note(value(Key::Rate, rate.value)));
        }
        let mut head = row().h(px(HEAD_HEIGHT)).child(
            column()
                .flex_1()
                .min_w_0()
                .gap_0()
                .child(
                    div()
                        .text_lg()
                        .line_height(px(24.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .truncate()
                        .child(model_label(name).to_owned()),
                )
                .child(info.line_height(px(20.))),
        );
        let mut header = column().gap_1();
        if let Some(level) = hub.state.as_ref().and(hub.power.shown) {
            let charging = state.is_some_and(|s| s.charging);
            let color = if charging {
                theme().charging
            } else if hub.power.prefs.low(level) {
                theme().red
            } else {
                accent()
            };
            head = head.child(
                title(format!("{level}%"))
                    .flex_shrink_0()
                    .text_color(rgb(color)),
            );
            header = header.child(head).child(
                div()
                    .rounded_full()
                    .h(px(5.))
                    .bg(rgb(theme().button))
                    .child(
                        div()
                            .h_full()
                            .rounded_full()
                            .w(relative(level as f32 / 100.))
                            .bg(rgb(color)),
                    ),
            );
        } else {
            header = header.child(head);
        }
        let mut body = column().gap(px(SECTION_GAP));
        if hub.error {
            body = body.child(note(hub.status.clone()).text_color(rgb(theme().red)));
        }
        if hub.busy && !hub.status.is_empty() {
            body = body.child(note(hub.status.clone()));
        } else if !hub.busy && !editable(hub) {
            body = body.child(note(t!(
                "Завершите действие в главном окне.",
                "Finish the current action in the main window."
            )));
        }
        let osd = hub.settings.osd.enabled;
        body = body.child(
            row()
                .justify_between()
                .child(note(t!(
                    "Индикатор DPI и профиля",
                    "DPI and profile indicator"
                )))
                .child(with_action(
                    quick_button("quick-osd", osd)
                        .flex_shrink_0()
                        .px_3()
                        .text_sm()
                        .child(if osd {
                            t!("Вкл.", "On")
                        } else {
                            t!("Выкл.", "Off")
                        }),
                    hub,
                    Some(Action::Osd(osd::OptionChange::Enabled)),
                    cx,
                )),
        );
        if hub.devices.len() > 1 {
            body = body.child(devices(hub, cx));
        }
        if let Some(state) = state {
            let mut favorites = favorites(hub, state)
                .filter_map(|s| favorite_group(hub, state, s, cx))
                .peekable();
            if favorites.peek().is_none() {
                body = body.child(note(t!(
                    "Добавьте параметры в разделе «Запуск и трей».",
                    "Add favorites under Startup and tray."
                )));
            } else {
                body = body.children(favorites);
            }
        } else if editable(hub) {
            body = body.child(with_action(
                quick_button("quick-refresh", false)
                    .text_sm()
                    .child(t!("Обновить устройства", "Refresh devices")),
                hub,
                Some(Action::Scan),
                cx,
            ));
        }
        let panel = column()
            .gap(px(SECTION_GAP))
            .size_full()
            .rounded_xl()
            .bg(rgb(theme().panel))
            .border_1()
            .border_color(rgb(theme().track))
            .p(px(GUTTER))
            .text_color(rgb(theme().ink))
            .track_focus(&self.focus)
            .cursor_grab()
            .when(self.drag.is_some(), |panel| panel.cursor_grabbing())
            .on_mouse_down(
                gpui::MouseButton::Left,
                cx.listener(|panel, event: &gpui::MouseDownEvent, window, cx| {
                    match overlay::Popup::new(window) {
                        Ok(popup) => {
                            panel.drag = Some((Rc::new(popup), event.position));
                            cx.notify();
                        }
                        Err(err) => eprintln!("VGN Tools: {err:#}"),
                    }
                }),
            )
            .on_mouse_move(cx.listener(|panel, event: &MouseMoveEvent, _, cx| {
                if event.pressed_button != Some(gpui::MouseButton::Left) {
                    panel.finish_drag(cx);
                    return;
                }
                let Some((popup, grab)) = &panel.drag else {
                    return;
                };
                let Ok(pointer) = popup.pointer() else { return };
                let origin = pointer - *grab;
                if panel.moved_to == Some(origin) {
                    return;
                }
                panel.moved_to = Some(origin);
                let popup = popup.clone();
                panel.move_task = Some(cx.foreground_executor().spawn(async move {
                    if let Err(err) = popup.move_to(origin) {
                        eprintln!("VGN Tools: {err:#}");
                    }
                }));
            }))
            .on_mouse_up(
                gpui::MouseButton::Left,
                cx.listener(|panel, _, _, cx| panel.finish_drag(cx)),
            )
            .on_mouse_up_out(
                gpui::MouseButton::Left,
                cx.listener(|panel, _, _, cx| panel.finish_drag(cx)),
            )
            .on_key_down(|e, w, _| {
                if e.keystroke.key == "escape" {
                    w.remove_window()
                }
            })
            .child(header.flex_shrink_0())
            .child(motion::Scroll {
                viewport: column()
                    .id(("quick-settings", hub.selected))
                    .flex_1()
                    .min_h_0(),
                body: body.when(hub.busy, |d| d.opacity(0.6)),
            })
            .child(
                row()
                    .flex_shrink_0()
                    .child(footer(t!("Открыть VGN Tools", "Open VGN Tools"), false, cx))
                    .child(footer(t!("Выйти", "Quit"), true, cx)),
            );
        if cx.reduce_motion() {
            panel.into_any_element()
        } else {
            panel
                .with_animation("quick-in", transition(140), |d, t| d.opacity(t))
                .into_any_element()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stepper_moves_to_legal_values_when_mouse_reports_an_unaligned_value() {
        let mut setting = Setting::range(Key::Rotation, -12, -30, 31, 5);
        assert_eq!(neighbors(&setting), (Some(-15), Some(-10)));
        setting.value = 30;
        assert_eq!(neighbors(&setting), (Some(25), None));
    }

    #[test]
    fn panel_stays_inside_small_secondary_work_area() {
        let area = Bounds::new(point(px(-320.), px(20.)), size(px(320.), px(240.)));
        let bounds = placement(area, area.bottom_right(), None, 560.);
        assert_eq!(bounds.origin, point(px(-310.), px(30.)));
        assert_eq!(bounds.size, size(px(300.), px(220.)));
    }

    #[test]
    fn moved_panel_grows_upward_and_fits_the_destination_work_area() {
        let area = Bounds::new(point(px(-1080.), px(-240.)), size(px(1080.), px(1920.)));
        let origin = point(px(-400.), px(1460.));
        let panel = |height| placement(area, Point::default(), Some(origin), height);
        assert_eq!(panel(198.).origin, origin);
        assert_eq!(panel(397.).origin, point(px(-400.), px(1273.)));
        let small = Bounds::new(point(px(0.), px(40.)), size(px(320.), px(260.)));
        let moved = placement(small, origin, Some(point(px(-8.), px(150.))), 397.);
        assert_eq!(moved.origin, point(px(10.), px(50.)));
        assert_eq!(moved.size, size(px(300.), px(240.)));
    }
}
