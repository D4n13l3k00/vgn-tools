use super::*;
use crate::desktop::overlay;
use gpui::{
    Bounds, DispatchPhase, FontWeight, MouseButton, MouseMoveEvent, MouseUpEvent, Pixels, Point,
    Render, WindowBackgroundAppearance, WindowBounds, WindowKind, WindowOptions, canvas, div,
    point, px, rgb, size,
};
use serde::{Deserialize, Serialize};
use std::{
    rc::Rc,
    time::{Duration, Instant},
};

pub(super) const OPACITY: Key = Key::Extra("osd-opacity");
pub(super) const BACKGROUND: Key = Key::Extra("osd-background");
pub(super) const DURATION: Key = Key::Extra("osd-duration");
pub(super) const SCALE: Key = Key::Extra("osd-scale");
pub(super) const RADIUS: Key = Key::Extra("osd-radius");
pub(super) const ANIMATION_SPEED: Key = Key::Extra("osd-animation-speed");
const MIN_SCALE: u8 = 50;
const MAX_SCALE: u8 = 200;
const MIN_SPEED: u8 = 50;
const MAX_SPEED: u8 = 200;

#[derive(Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum Layout {
    Compact,
    #[default]
    Standard,
    Minimal,
}

impl Layout {
    fn dimensions(self) -> (f32, f32) {
        match self {
            Self::Compact => (196., 44.),
            Self::Standard => (246., 60.),
            Self::Minimal => (172., 36.),
        }
    }

    fn max_radius(self) -> u8 {
        (self.dimensions().1 / 2.) as u8
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct CustomPosition {
    x: u16,
    y: u16,
}

impl CustomPosition {
    const UNITS: f32 = 10_000.;

    fn from_origin(screen: Bounds<Pixels>, popup: Bounds<Pixels>) -> Self {
        let travel = screen.size - popup.size;
        let offset = popup.origin - screen.origin;
        let normalize = |offset: Pixels, travel: Pixels| {
            if travel > px(0.) {
                ((offset / travel).clamp(0., 1.) * Self::UNITS).round() as u16
            } else {
                0
            }
        };
        Self {
            x: normalize(offset.x, travel.width),
            y: normalize(offset.y, travel.height),
        }
    }

    fn origin(self, screen: Bounds<Pixels>, travel: gpui::Size<Pixels>) -> Point<Pixels> {
        let fraction = |value| (f32::from(value) / Self::UNITS).min(1.);
        screen.origin
            + point(
                travel.width * fraction(self.x),
                travel.height * fraction(self.y),
            )
    }
}

#[derive(Clone, Copy, Serialize, Deserialize)]
#[serde(default)]
pub(super) struct Appearance {
    pub position: u8,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub custom_position: Option<CustomPosition>,
    pub opacity: u8,
    pub background: u8,
    pub milliseconds: u16,
    pub scale: u8,
    pub layout: Layout,
    pub radius: u8,
    pub dpi_outline: bool,
    pub animation_speed: u8,
}

impl Default for Appearance {
    fn default() -> Self {
        Self {
            position: 4,
            custom_position: None,
            opacity: 85,
            background: 75,
            milliseconds: 1500,
            scale: 75,
            layout: Layout::Standard,
            radius: 12,
            dpi_outline: false,
            animation_speed: 100,
        }
    }
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(default)]
pub(super) struct Options {
    pub enabled: bool,
    pub monitor: String,
    pub hide_fullscreen: bool,
    pub per_screen: bool,
    pub editing: String,
    #[serde(flatten)]
    pub common: Appearance,
    pub overrides: std::collections::BTreeMap<String, Appearance>,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            enabled: true,
            monitor: "cursor".into(),
            hide_fullscreen: true,
            per_screen: false,
            editing: String::new(),
            common: Appearance::default(),
            overrides: Default::default(),
        }
    }
}

#[derive(Clone)]
pub(super) enum OptionChange {
    Enabled,
    Fullscreen,
    Layout(Layout),
    DpiOutline,
    Zone(String, u8),
    Custom(String, CustomPosition),
    PerScreen(String),
    Value(Key, i32),
    Monitor(String),
}

impl Options {
    pub fn appearance(&self, key: &str) -> Appearance {
        if self.per_screen {
            self.overrides.get(key).copied().unwrap_or(self.common)
        } else {
            self.common
        }
    }

    pub fn current(&self) -> Appearance {
        self.appearance(&self.editing)
    }

    fn current_mut(&mut self) -> &mut Appearance {
        if self.per_screen {
            self.overrides
                .entry(self.editing.clone())
                .or_insert(self.common)
        } else {
            &mut self.common
        }
    }

    pub fn setting(&self, key: Key) -> Option<Setting> {
        let a = self.current();
        let (value, min, max) = match key {
            OPACITY => (a.opacity.into(), 1, 100),
            BACKGROUND => (a.background.into(), 0, 100),
            DURATION => (a.milliseconds.into(), 250, 10000),
            SCALE => (a.scale.into(), MIN_SCALE.into(), MAX_SCALE.into()),
            RADIUS => (
                a.radius.min(a.layout.max_radius()).into(),
                0,
                a.layout.max_radius().into(),
            ),
            ANIMATION_SPEED => (
                a.animation_speed.clamp(MIN_SPEED, MAX_SPEED).into(),
                MIN_SPEED.into(),
                MAX_SPEED.into(),
            ),
            _ => return None,
        };
        Some(Setting::range(key, value, min, max, 1))
    }

    fn position_on(&mut self, key: String) -> &mut Appearance {
        if !matches!(self.monitor.as_str(), "cursor" | "primary") {
            self.monitor.clone_from(&key);
        }
        self.editing = key;
        self.current_mut()
    }

    pub fn apply(&mut self, change: OptionChange) {
        match change {
            OptionChange::Enabled => self.enabled = !self.enabled,
            OptionChange::Monitor(key) => {
                if !matches!(key.as_str(), "cursor" | "primary") || !self.per_screen {
                    self.editing.clone_from(&key);
                }
                self.monitor = key;
            }
            OptionChange::Fullscreen => self.hide_fullscreen = !self.hide_fullscreen,
            OptionChange::Layout(layout) => self.current_mut().layout = layout,
            OptionChange::DpiOutline => {
                let a = self.current_mut();
                a.dpi_outline = !a.dpi_outline;
            }
            OptionChange::PerScreen(key) => {
                self.per_screen = !self.per_screen;
                self.editing = key;
            }
            OptionChange::Zone(key, position) => {
                let a = self.position_on(key);
                a.position = position;
                a.custom_position = None;
            }
            OptionChange::Custom(key, position) => {
                self.position_on(key).custom_position = Some(position);
            }
            OptionChange::Value(key, v) => match key {
                OPACITY => self.current_mut().opacity = v as u8,
                BACKGROUND => self.current_mut().background = v as u8,
                DURATION => self.current_mut().milliseconds = v as u16,
                SCALE => self.current_mut().scale = v as u8,
                RADIUS => self.current_mut().radius = v as u8,
                ANIMATION_SPEED => self.current_mut().animation_speed = v as u8,
                _ => unreachable!(),
            },
        }
    }
}

#[test]
fn independent_screens_keep_legacy_defaults() {
    use OptionChange::*;
    let mut prefs: Options =
        serde_json::from_str(r#"{"position":2,"opacity":70,"milliseconds":500}"#).unwrap();
    let defaults = Appearance::default();
    assert_eq!(prefs.current().background, defaults.background);
    prefs.apply(PerScreen("left".into()));
    prefs.apply(Zone("left".into(), 7));
    prefs.apply(Value(BACKGROUND, 0));
    prefs.apply(Value(OPACITY, 37));
    prefs.apply(Value(DURATION, 4321));
    prefs.apply(Value(SCALE, 135));
    prefs.apply(Zone("right".into(), 8));
    let prefs: Options = serde_json::from_str(&serde_json::to_string(&prefs).unwrap()).unwrap();
    assert_eq!(prefs.monitor, "cursor");
    let a = prefs.appearance("left");
    assert_eq!(
        (a.position, a.opacity, a.background, a.milliseconds),
        (7, 37, 0, 4321)
    );
    let b = prefs.current();
    assert_eq!((a.scale, b.scale), (135, defaults.scale));
    assert_eq!(
        (b.position, b.opacity, b.background, b.milliseconds),
        (8, 70, defaults.background, 500)
    );
    assert_eq!(prefs.appearance("new").position, 2);
}

const FADE_IN: Duration = Duration::from_millis(90);
const FADE_OUT: Duration = Duration::from_millis(150);
const VALUE_CHANGE: Duration = Duration::from_millis(160);
const PREVIEW_DURATION: Duration = Duration::from_secs(10);

struct Drag {
    popup: Rc<overlay::Popup>,
    origin: Point<Pixels>,
    grab: Point<Pixels>,
}

struct Preview {
    hub: gpui::WeakEntity<Hub>,
    screen: Bounds<Pixels>,
    drag: Option<Drag>,
    move_task: Option<gpui::Task<()>>,
}

struct Indicator {
    display_key: String,
    bounds: Bounds<Pixels>,
    preview: Option<Preview>,
    text: gpui::SharedString,
    color: u32,
    change: Option<(Instant, u32, bool)>,
    start: Instant,
    expires: Instant,
    appearance: Appearance,
    expiry_task: Option<gpui::Task<()>>,
}

fn mix_color(from: u32, to: u32, t: f32) -> u32 {
    let channel = |shift: u32| {
        let a = ((from >> shift) & 255) as f32;
        let b = ((to >> shift) & 255) as f32;
        ((b - a).mul_add(t, a).round() as u32) << shift
    };
    channel(16) | channel(8) | channel(0)
}

impl Indicator {
    fn update_value(&mut self, text: String, color: u32, now: Instant, reduce_motion: bool) {
        let value_changed = self.text.as_ref() != text.as_str();
        if !value_changed && self.color == color {
            return;
        }
        self.change = if reduce_motion {
            None
        } else {
            let duration = self.animation_time(VALUE_CHANGE);
            let from = self.change.map_or(self.color, |(start, from, _)| {
                mix_color(from, self.color, change_progress(now, start, duration))
            });
            Some((now, from, value_changed))
        };
        if value_changed {
            self.text = text.into();
        }
        self.color = color;
    }

    fn animation_time(&self, duration: Duration) -> Duration {
        duration
            .div_f32(f32::from(self.appearance.animation_speed.clamp(MIN_SPEED, MAX_SPEED)) / 100.)
    }

    fn arm_expiry(&mut self, handle: gpui::WindowHandle<Self>, cx: &mut Context<Self>) {
        let expires = self.expires;
        let fade_out = (!cx.reduce_motion()).then(|| self.animation_time(FADE_OUT));
        self.expiry_task = Some(cx.spawn(async move |_, cx| {
            if let Some(fade_out) = fade_out {
                let remaining = expires.saturating_duration_since(Instant::now());
                cx.background_executor()
                    .timer(remaining.saturating_sub(fade_out))
                    .await;
                let _ = handle.update(cx, |_, _, cx| cx.notify());
            }
            cx.background_executor()
                .timer(expires.saturating_duration_since(Instant::now()))
                .await;
            let _ = handle.update(cx, |_, w, _| w.remove_window());
        }));
    }

    fn dragging(&self) -> bool {
        self.preview.as_ref().is_some_and(|p| p.drag.is_some())
    }

    fn begin_drag(&mut self, window: &Window, cx: &mut Context<Self>) {
        let Some(preview) = &mut self.preview else {
            return;
        };
        let drag = (|| -> Result<Drag> {
            let popup = Rc::new(overlay::Popup::new(window)?);
            let origin = self.bounds.origin;
            Ok(Drag {
                grab: popup.pointer()? - origin,
                popup,
                origin,
            })
        })();
        match drag {
            Ok(drag) => {
                preview.drag = Some(drag);
                self.expiry_task = None;
                cx.notify();
            }
            Err(err) => {
                let _ = preview.hub.update(cx, |hub, cx| {
                    hub.fail(err);
                    cx.notify();
                });
            }
        }
    }

    fn move_preview(&mut self, cx: &mut Context<Self>) {
        let Some(preview) = &mut self.preview else {
            return;
        };
        let Some(drag) = &preview.drag else { return };
        let Ok(cursor) = drag.popup.pointer() else {
            return;
        };
        let origin = clamp_origin(preview.screen, self.bounds.size, cursor - drag.grab);
        if origin != self.bounds.origin {
            self.bounds.origin = origin;
            let popup = drag.popup.clone();
            // Moving a Win32 window synchronously dispatches WM_MOVE into GPUI.
            preview.move_task = Some(cx.foreground_executor().spawn(async move {
                if let Err(err) = popup.move_to(origin) {
                    eprintln!("VGN Tools: {err:#}");
                }
            }));
        }
    }

    fn finish_drag(&mut self, window: &Window, cx: &mut Context<Self>) {
        if !self.dragging() {
            return;
        }
        self.move_preview(cx);
        let preview = self.preview.as_mut().unwrap();
        let drag = preview.drag.take().unwrap();
        let moved = drag.origin != self.bounds.origin;
        if moved {
            let position = CustomPosition::from_origin(preview.screen, self.bounds);
            let _ = preview.hub.update(cx, |hub, cx| {
                if let Err(err) = hub
                    .settings
                    .change_osd(OptionChange::Custom(self.display_key.clone(), position))
                {
                    hub.fail(err);
                }
                cx.notify();
            });
        }
        self.expires = Instant::now()
            + if moved {
                duration(self.appearance)
            } else {
                PREVIEW_DURATION
            };
        if let Some(handle) = window.window_handle().downcast::<Self>() {
            self.arm_expiry(handle, cx);
        }
        cx.notify();
    }
}

fn change_progress(now: Instant, start: Instant, duration: Duration) -> f32 {
    let t = (now.duration_since(start).as_secs_f32() / duration.as_secs_f32()).min(1.);
    1. - (1. - t).powi(3)
}

impl Render for Indicator {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let now = Instant::now();
        let reduce_motion = cx.reduce_motion();
        let value_duration = self.animation_time(VALUE_CHANGE);
        let (progress, color, value_changed) = match self.change {
            Some((start, from, value_changed))
                if !reduce_motion && now.duration_since(start) < value_duration =>
            {
                let t = change_progress(now, start, value_duration);
                (t, mix_color(from, self.color, t), value_changed)
            }
            _ => {
                self.change = None;
                (1., self.color, false)
            }
        };
        let remaining = self.expires.saturating_duration_since(now);
        let fade = if reduce_motion || self.dragging() {
            1.
        } else {
            (now.duration_since(self.start).as_secs_f32()
                / self.animation_time(FADE_IN).as_secs_f32())
            .min(remaining.as_secs_f32() / self.animation_time(FADE_OUT).as_secs_f32())
            .min(1.)
        };
        if progress < 1. || (fade < 1. && !remaining.is_zero()) {
            window.request_animation_frame();
        }
        let background = f32::from(self.appearance.background.min(100)) / 100.;
        let value_progress = if value_changed { progress } else { 1. };
        let layout = self.appearance.layout;
        let (width, height) = layout.dimensions();
        let scale = (self.bounds.size.width / px(width)).min(self.bounds.size.height / px(height));
        let (font, line, gap, dot) = match layout {
            Layout::Standard => (20., 24., 12., 16.),
            Layout::Compact => (17., 21., 8., 10.),
            Layout::Minimal => (16., 20., 0., 0.),
        };
        let outline = if self.appearance.dpi_outline {
            rgb(color).opacity(1.)
        } else {
            rgb(0x484848).opacity(background)
        };
        div()
            .size_full()
            .flex()
            .justify_center()
            .items_center()
            .gap(px(gap * scale))
            .rounded(px(f32::from(
                self.appearance.radius.min(layout.max_radius()),
            ) * scale))
            .border_1()
            .border_color(outline)
            .bg(rgb(0x181818).opacity(background))
            .opacity(fade * f32::from(self.appearance.opacity.clamp(1, 100)) / 100.)
            .when(dot > 0., |d| {
                d.child(
                    div()
                        .rounded_full()
                        .size(px(dot * scale))
                        .flex_shrink_0()
                        .bg(rgb(color))
                        .border_1()
                        .border_color(rgb(0xffffff).opacity(0.35)),
                )
            })
            .child(
                div()
                    .relative()
                    .top(px(-scale))
                    .opacity(0.35 + 0.65 * value_progress)
                    .text_size(px(font * scale))
                    .line_height(px(line * scale))
                    .whitespace_nowrap()
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(rgb(0xffffff))
                    .child(self.text.clone()),
            )
            .when(self.preview.is_some(), |d| {
                let move_preview = cx.listener(|indicator, event: &MouseMoveEvent, window, cx| {
                    if event.pressed_button == Some(MouseButton::Left) {
                        indicator.move_preview(cx);
                    } else {
                        indicator.finish_drag(window, cx);
                    }
                });
                let finish_drag = cx.listener(|indicator, event: &MouseUpEvent, window, cx| {
                    if event.button == MouseButton::Left {
                        indicator.finish_drag(window, cx);
                    }
                });
                d.relative()
                    .cursor_grab()
                    .when(self.dragging(), |d| d.cursor_grabbing())
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|indicator, _, window, cx| {
                            indicator.begin_drag(window, cx);
                        }),
                    )
                    // The OS grab also delivers events beyond the popup hitbox.
                    .child(
                        canvas(
                            |_, _, _| (),
                            move |_, _, window, _| {
                                window.on_mouse_event(move |event, phase, window, cx| {
                                    if phase == DispatchPhase::Bubble {
                                        move_preview(event, window, cx);
                                    }
                                });
                                window.on_mouse_event(move |event, phase, window, cx| {
                                    if phase == DispatchPhase::Bubble {
                                        finish_drag(event, window, cx);
                                    }
                                });
                            },
                        )
                        .absolute()
                        .inset_0(),
                    )
            })
    }
}

fn label(state: &State, key: Key) -> Option<(String, u32)> {
    let n = state.setting(key)?.value;
    if key == Key::Profile {
        return Some((tf!("Профиль {}", "Profile {}", n + 1), settings::accent()));
    }
    let i = u8::try_from(n).ok()?;
    let x = state.setting(Key::DpiX(i))?.value;
    let text = match state.setting(Key::DpiY(i)).map(|v| v.value) {
        Some(y) if x != y => format!("{x} × {y} DPI"),
        _ => format!("{x} DPI"),
    };
    Some((
        text,
        state
            .setting(Key::Color(i))
            .map_or_else(settings::accent, |s| s.value as u32),
    ))
}

fn clamp_origin(
    screen: Bounds<Pixels>,
    popup: gpui::Size<Pixels>,
    origin: Point<Pixels>,
) -> Point<Pixels> {
    let travel = screen.size - popup;
    screen.origin
        + point(
            (origin.x - screen.origin.x).clamp(px(0.), travel.width.max(px(0.))),
            (origin.y - screen.origin.y).clamp(px(0.), travel.height.max(px(0.))),
        )
}

pub(super) fn placement(screen: Bounds<Pixels>, a: Appearance) -> Bounds<Pixels> {
    let scale = f32::from(a.scale.clamp(MIN_SCALE, MAX_SCALE)) / 100.;
    let (width, height) = a.layout.dimensions();
    let scale = scale.min((screen.size.width / px(width)).min(screen.size.height / px(height)));
    let dimensions = size(
        px((width * scale).round()).min(screen.size.width),
        px((height * scale).round()).min(screen.size.height),
    );
    let travel = screen.size - dimensions;
    let origin = if let Some(custom) = a.custom_position {
        custom.origin(screen, travel)
    } else {
        let mx = px(24.).min(travel.width / 2.);
        let my = px(24.).min(travel.height / 2.);
        let x = match a.position {
            0 | 2 | 6 => mx,
            1 | 3 | 8 => travel.width - mx,
            _ => travel.width / 2.,
        };
        let y = match a.position {
            0 | 1 | 5 => my,
            2..=4 => travel.height - my,
            _ => travel.height / 2.,
        };
        screen.origin + point(x, y)
    };
    Bounds::new(origin, dimensions)
}

fn duration(appearance: Appearance) -> Duration {
    Duration::from_millis(appearance.milliseconds.clamp(250, 10_000).into())
}

impl Hub {
    pub(super) fn track_osd(&self) -> bool {
        (self.settings.osd.enabled || self.quick_open || self.settings.dpi_accent)
            && self
                .state
                .as_ref()
                .is_some_and(|s| s.setting(Key::ActiveDpi).is_some())
    }

    pub(super) fn show_osd(&self, key: Key, preview: bool, cx: &mut Context<Self>) {
        let options = &self.settings.osd;
        if !options.enabled {
            return;
        }
        let data = self.state.as_ref().and_then(|state| label(state, key));
        let (text, color) = match data {
            Some(value) => value,
            None if preview => ("800 DPI".to_owned(), settings::accent()),
            None => return,
        };
        #[cfg(target_os = "linux")]
        if cx.compositor_name() == "Wayland" {
            let ms = duration(options.common).as_millis() as i32;
            cx.background_executor()
                .spawn(async move {
                    if let Err(e) = notify_rust::Notification::new()
                        .summary("VGN Tools")
                        .body(&text)
                        .timeout(ms)
                        .show()
                    {
                        eprintln!("VGN Tools: {e}");
                    }
                })
                .detach();
            return;
        }
        let preview_hub = preview.then(|| cx.weak_entity());
        let screens = overlay::screens(cx);
        let target = if preview && screens.iter().any(|s| s.key == options.editing) {
            &options.editing
        } else {
            &options.monitor
        };
        let Some(display) = overlay::select(screens, target) else {
            return;
        };
        if options.hide_fullscreen && !preview && overlay::fullscreen(&display) {
            return;
        }
        let appearance = options.appearance(&display.key);
        let bounds = placement(display.bounds, appearance);
        let timeout = if preview {
            duration(appearance).max(PREVIEW_DURATION)
        } else {
            duration(appearance)
        };
        let mut text = Some(text);
        for handle in cx
            .windows()
            .into_iter()
            .filter_map(|w| w.downcast::<Indicator>())
        {
            let _ = handle.update(cx, |indicator, _, cx| {
                if indicator.preview.is_some() == preview
                    && indicator.display_key == display.key
                    && indicator.bounds == bounds
                    && !indicator.dragging()
                {
                    let now = Instant::now();
                    indicator.update_value(text.take().unwrap(), color, now, cx.reduce_motion());
                    indicator.appearance = appearance;
                    indicator.expires = now + timeout;
                    indicator.arm_expiry(handle, cx);
                    cx.notify();
                }
            });
            if text.is_none() {
                return;
            }
        }
        let text = text.unwrap();
        let task = cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                display_id: Some(display.id),
                titlebar: None,
                kind: WindowKind::PopUp,
                focus: false,
                is_movable: false,
                is_resizable: false,
                is_minimizable: false,
                window_background: WindowBackgroundAppearance::Transparent,
                ..Default::default()
            },
            move |window, cx| {
                #[cfg(windows)]
                if let Err(e) = overlay::remove_frame(window) {
                    eprintln!("VGN Tools: {e}");
                }
                if !preview && let Err(e) = overlay::ignore_input(window) {
                    eprintln!("VGN Tools: {e}");
                }
                let now = Instant::now();
                cx.new(|_| Indicator {
                    display_key: display.key,
                    bounds,
                    preview: preview_hub.map(|hub| Preview {
                        hub,
                        screen: display.bounds,
                        drag: None,
                        move_task: None,
                    }),
                    text: text.into(),
                    color,
                    change: None,
                    start: now,
                    expires: now + timeout,
                    appearance,
                    expiry_task: None,
                })
            },
        );
        cx.spawn(async move |_, cx| {
            let handle = match task.await {
                Ok(handle) => handle,
                Err(e) => {
                    eprintln!("VGN Tools: {e:#}");
                    return;
                }
            };
            let _ = handle.update(cx, |indicator, _, cx| {
                if indicator.expiry_task.is_none() && !indicator.dragging() {
                    indicator.arm_expiry(handle, cx);
                }
            });
            cx.update(|cx| {
                for other in cx.windows() {
                    if let Some(other) = other
                        .downcast::<Indicator>()
                        .filter(|other| *other != handle)
                    {
                        let _ = other.update(cx, |indicator, w, _| {
                            if indicator.preview.is_some() == preview {
                                w.remove_window();
                            }
                        });
                    }
                }
            });
        })
        .detach();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zones_use_the_display_origin_and_legacy_order() {
        let bounds = Bounds {
            origin: point(px(-800.), px(100.)),
            size: size(px(800.), px(600.)),
        };
        for (row, zones) in [[0, 5, 1], [6, 7, 8], [2, 4, 3]].into_iter().enumerate() {
            for (col, position) in zones.into_iter().enumerate() {
                assert_eq!(
                    placement(
                        bounds,
                        Appearance {
                            position,
                            scale: 100,
                            ..Default::default()
                        }
                    )
                    .origin,
                    point(px([-776., -523., -270.][col]), px([124., 370., 616.][row]))
                );
            }
        }
    }
    #[test]
    fn scaling_keeps_the_selected_corner_anchored() {
        let screen = Bounds {
            origin: point(px(-800.), px(100.)),
            size: size(px(800.), px(600.)),
        };
        for (scale, w, h) in [(50, 123., 30.), (125, 308., 75.), (200, 492., 120.)] {
            let popup = placement(
                screen,
                Appearance {
                    position: 3,
                    scale,
                    ..Default::default()
                },
            );
            assert_eq!(popup.size, size(px(w), px(h)));
            assert_eq!(popup.bottom_right(), point(px(-24.), px(676.)));
        }
    }

    #[test]
    fn dragging_clamps_the_popup_and_preserves_relative_travel_as_it_resizes() {
        let screen = Bounds::new(point(px(-800.), px(100.)), size(px(800.), px(600.)));
        let mut a = Appearance {
            scale: 100,
            ..Default::default()
        };
        let mut popup = placement(screen, a);
        popup.origin = clamp_origin(screen, popup.size, point(px(-900.), px(970.)));
        assert_eq!(popup.origin, point(px(-800.), px(640.)));
        a.custom_position = Some(CustomPosition::from_origin(screen, popup));
        a.layout = Layout::Compact;
        assert_eq!(placement(screen, a).bottom_left(), screen.bottom_left());
        assert_eq!(placement(screen, a).size, size(px(196.), px(44.)));

        a.layout = Layout::Standard;
        popup.origin = point(px(-523.), px(235.));
        a.custom_position = Some(CustomPosition::from_origin(screen, popup));
        let resized = Bounds::new(point(px(300.), px(-900.)), size(px(1000.), px(900.)));
        a.layout = Layout::Minimal;
        assert_eq!(placement(resized, a).origin, point(px(714.), px(-684.)));
    }

    #[test]
    fn custom_positions_persist_per_display_and_zones_restore_only_the_chosen_one() {
        use OptionChange::*;
        let mut prefs = Options::default();
        let left = CustomPosition { x: 3290, y: 7650 };
        let right = CustomPosition { x: 6250, y: 1200 };
        prefs.apply(PerScreen("left".into()));
        prefs.apply(Custom("left".into(), left));
        prefs.apply(Custom("right".into(), right));
        prefs.apply(Layout(super::Layout::Minimal));
        prefs.apply(DpiOutline);
        prefs.apply(Value(RADIUS, 3));
        prefs.apply(Value(ANIMATION_SPEED, 175));
        let mut prefs: Options =
            serde_json::from_str(&serde_json::to_string(&prefs).unwrap()).unwrap();
        assert!(prefs.appearance("left").custom_position == Some(left));
        let a = prefs.appearance("right");
        assert!(a.custom_position == Some(right));
        assert!(a.layout == super::Layout::Minimal && a.dpi_outline);
        assert_eq!((a.radius, a.animation_speed), (3, 175));
        assert!(prefs.appearance("unconfigured").custom_position.is_none());
        prefs.apply(Zone("right".into(), 8));
        assert_eq!(prefs.current().position, 8);
        assert!(prefs.current().custom_position.is_none());
        assert!(prefs.appearance("left").custom_position == Some(left));
        assert_eq!(prefs.monitor, "cursor");
    }
    #[test]
    fn active_axes_color_and_profile() {
        let mut state = State::default();
        assert!(label(&state, Key::ActiveDpi).is_none());
        state.settings.extend([
            Setting::range(Key::ActiveDpi, 1, 0, 3, 1),
            Setting::range(Key::DpiX(1), 800, 50, 42000, 50),
            Setting::range(Key::Color(1), 0x987654, 0, 0xffffff, 1),
            Setting::range(Key::Profile, 2, 0, 3, 1),
        ]);
        assert_eq!(
            label(&state, Key::ActiveDpi),
            Some(("800 DPI".into(), 0x987654))
        );
        state
            .settings
            .push(Setting::range(Key::DpiY(1), 1200, 50, 42000, 50));
        assert_eq!(label(&state, Key::ActiveDpi).unwrap().0, "800 × 1200 DPI");
        assert!(label(&state, Key::Profile).unwrap().0.ends_with('3'));
    }
}
