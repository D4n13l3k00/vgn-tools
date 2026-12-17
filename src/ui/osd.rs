use super::*;
use gpui::{
    Bounds, FontWeight, Render, WindowBackgroundAppearance, WindowBounds, WindowKind,
    WindowOptions, div, point, px, rgb, size,
};
use serde::{Deserialize, Serialize};
use std::time::{Duration, Instant};

pub(super) const OPACITY: Key = Key::Extra("osd-opacity");
pub(super) const BACKGROUND: Key = Key::Extra("osd-background");
pub(super) const DURATION: Key = Key::Extra("osd-duration");
pub(super) const SCALE: Key = Key::Extra("osd-scale");
const MIN_SCALE: u8 = 50;
const MAX_SCALE: u8 = 200;

#[derive(Clone, Copy, Serialize, Deserialize)]
#[serde(default)]
pub(super) struct Appearance {
    pub position: u8,
    pub opacity: u8,
    pub background: u8,
    pub milliseconds: u16,
    pub scale: u8,
}

impl Default for Appearance {
    fn default() -> Self {
        Self {
            position: 4,
            opacity: 85,
            background: 75,
            milliseconds: 1500,
            scale: 75,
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
    Zone(String, u8),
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
            _ => return None,
        };
        Some(Setting::range(key, value, min, max, 1))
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
            OptionChange::PerScreen(key) => {
                self.per_screen = !self.per_screen;
                self.editing = key;
            }
            OptionChange::Zone(key, position) => {
                if !matches!(self.monitor.as_str(), "cursor" | "primary") {
                    self.monitor.clone_from(&key);
                }
                self.editing = key;
                self.current_mut().position = position;
            }
            OptionChange::Value(key, v) => match key {
                OPACITY => self.current_mut().opacity = v as u8,
                BACKGROUND => self.current_mut().background = v as u8,
                DURATION => self.current_mut().milliseconds = v as u16,
                SCALE => self.current_mut().scale = v as u8,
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

const FADE_OUT: Duration = Duration::from_millis(150);
const VALUE_CHANGE: Duration = Duration::from_millis(160);

struct Indicator {
    display_id: gpui::DisplayId,
    bounds: Bounds<gpui::Pixels>,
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
        let from = self.change.map_or(self.color, |(start, from, _)| {
            mix_color(from, self.color, change_progress(now, start))
        });
        self.change = (!reduce_motion).then_some((now, from, value_changed));
        if value_changed {
            self.text = text.into();
        }
        self.color = color;
    }

    fn arm_expiry(&mut self, handle: gpui::WindowHandle<Self>, cx: &mut Context<Self>) {
        let expires = self.expires;
        self.expiry_task = Some(cx.spawn(async move |_, cx| {
            let remaining = expires.saturating_duration_since(Instant::now());
            cx.background_executor()
                .timer(remaining.saturating_sub(FADE_OUT))
                .await;
            let _ = handle.update(cx, |_, _, cx| cx.notify());
            cx.background_executor()
                .timer(expires.saturating_duration_since(Instant::now()))
                .await;
            let _ = handle.update(cx, |_, w, _| w.remove_window());
        }));
    }
}

fn change_progress(now: Instant, start: Instant) -> f32 {
    let t = (now.duration_since(start).as_secs_f32() / VALUE_CHANGE.as_secs_f32()).min(1.);
    1. - (1. - t).powi(3)
}

impl Render for Indicator {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let now = Instant::now();
        let reduce_motion = cx.reduce_motion();
        let (progress, color, value_changed) = match self.change {
            Some((start, from, value_changed))
                if !reduce_motion && now.duration_since(start) < VALUE_CHANGE =>
            {
                let t = change_progress(now, start);
                (t, mix_color(from, self.color, t), value_changed)
            }
            _ => {
                self.change = None;
                (1., self.color, false)
            }
        };
        let remaining = self.expires.saturating_duration_since(now);
        let fade = if reduce_motion {
            1.
        } else {
            (now.duration_since(self.start).as_secs_f32() / 0.09)
                .min(remaining.as_secs_f32() / FADE_OUT.as_secs_f32())
                .min(1.)
        };
        if progress < 1. || (fade < 1. && !remaining.is_zero()) {
            window.request_animation_frame();
        }
        let background = f32::from(self.appearance.background.min(100)) / 100.;
        let value_progress = if value_changed { progress } else { 1. };
        let scale = self.bounds.size.width / px(246.);
        let font_size = px(20. * scale);
        let line_height = px(24. * scale);
        let weight = FontWeight::SEMIBOLD;
        div()
            .size_full()
            .flex()
            .justify_center()
            .items_center()
            .gap(px(12. * scale))
            .rounded(px(12. * scale))
            .border_1()
            .border_color(rgb(0x484848).opacity(background))
            .bg(rgb(0x181818).opacity(background))
            .opacity(fade * f32::from(self.appearance.opacity.clamp(1, 100)) / 100.)
            .child(
                div()
                    .rounded_full()
                    .size(px(16. * scale))
                    .flex_shrink_0()
                    .bg(rgb(color))
                    .border_1()
                    .border_color(rgb(0xffffff).opacity(0.35)),
            )
            .child(
                div()
                    .relative()
                    .top(px(-scale))
                    .opacity(0.35 + 0.65 * value_progress)
                    .text_size(font_size)
                    .line_height(line_height)
                    .whitespace_nowrap()
                    .font_weight(weight)
                    .text_color(rgb(0xffffff))
                    .child(self.text.clone()),
            )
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

fn placement(bounds: Bounds<gpui::Pixels>, position: u8, percent: u8) -> Bounds<gpui::Pixels> {
    let scale = f32::from(percent.clamp(MIN_SCALE, MAX_SCALE)) / 100.;
    let dimensions = size(px((246. * scale).round()), px((60. * scale).round()));
    let offset = bounds.size - dimensions;
    let margin = px(24.);
    let x = match position {
        0 | 2 | 6 => margin,
        1 | 3 | 8 => offset.width - margin,
        _ => offset.width / 2.,
    };
    let y = match position {
        0 | 1 | 5 => margin,
        2..=4 => offset.height - margin,
        _ => offset.height / 2.,
    };
    Bounds {
        origin: bounds.origin + point(x, y),
        size: dimensions,
    }
}

fn duration(appearance: Appearance) -> Duration {
    Duration::from_millis(appearance.milliseconds.clamp(250, 10_000).into())
}

impl Hub {
    pub(super) fn track_osd(&self) -> bool {
        (self.settings.osd.enabled || self.quick_open)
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
        use crate::desktop::overlay;
        let screens = overlay::screens(cx);
        let target =
            if preview && options.per_screen && screens.iter().any(|s| s.key == options.editing) {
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
        let bounds = placement(display.bounds, appearance.position, appearance.scale);
        let mut text = Some(text);
        for handle in cx
            .windows()
            .into_iter()
            .filter_map(|w| w.downcast::<Indicator>())
        {
            let _ = handle.update(cx, |indicator, _, cx| {
                if indicator.display_id == display.id && indicator.bounds == bounds {
                    let now = Instant::now();
                    indicator.update_value(text.take().unwrap(), color, now, cx.reduce_motion());
                    indicator.appearance = appearance;
                    indicator.expires = now + duration(appearance);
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
                if let Err(e) = overlay::ignore_input(window) {
                    eprintln!("VGN Tools: {e}");
                }
                let now = Instant::now();
                cx.new(|_| Indicator {
                    display_id: display.id,
                    bounds,
                    text: text.into(),
                    color,
                    change: None,
                    start: now,
                    expires: now + duration(appearance),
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
                if indicator.expiry_task.is_none() {
                    indicator.arm_expiry(handle, cx);
                }
            });
            cx.update(|cx| {
                for other in cx.windows() {
                    if other
                        .downcast::<Indicator>()
                        .is_some_and(|other| other != handle)
                    {
                        let _ = other.update(cx, |_, w, _| w.remove_window());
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
                    placement(bounds, position, 100).origin,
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
            let popup = placement(screen, 3, scale);
            assert_eq!(popup.size, size(px(w), px(h)));
            assert_eq!(popup.bottom_right(), point(px(-24.), px(676.)));
        }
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
