use super::*;
use gpui::{App, Bounds, Pixels, WindowBounds, WindowOptions, point, px, size};
use serde::{Deserialize, Serialize};

#[derive(Clone, Serialize, Deserialize, PartialEq)]
pub(super) struct Placement {
    display: Option<String>,
    x: f32,
    y: f32,
    width: f32,
    height: f32,
    maximized: bool,
}

#[derive(Default)]
pub(super) struct Tracker {
    latest: Option<Placement>,
    pub foreground: bool,
}

impl Placement {
    fn bounds(&self, area: Bounds<Pixels>) -> WindowBounds {
        let width = px(self.width.max(910.)).min(area.size.width);
        let height = px(self.height.max(695.)).min(area.size.height);
        let origin = point(
            px(self.x).clamp(area.left(), area.right() - width),
            px(self.y).clamp(area.top(), area.bottom() - height),
        );
        let bounds = Bounds::new(origin, size(width, height));
        if self.maximized {
            WindowBounds::Maximized(bounds)
        } else {
            WindowBounds::Windowed(bounds)
        }
    }
}

impl Hub {
    pub(crate) fn window_options(&self, cx: &App) -> WindowOptions {
        let saved = self
            .settings
            .window
            .as_ref()
            .filter(|_| self.settings.remember_window);
        let display = saved.and_then(|s| {
            cx.displays()
                .into_iter()
                .find(|d| {
                    if let Some(id) = &s.display {
                        d.uuid().is_ok_and(|uuid| uuid.to_string() == *id)
                    } else {
                        d.bounds()
                            .contains(&point(px(s.x + s.width / 2.), px(s.y + s.height / 2.)))
                    }
                })
                .or_else(|| cx.primary_display())
        });
        let id = display.as_ref().map(|d| d.id());
        let bounds = match (saved, display) {
            (Some(p), Some(d)) => p.bounds(d.visible_bounds()),
            _ => {
                let mut dimensions = size(px(1160.), px(800.));
                if let Some(d) = cx.primary_display() {
                    let area = d.visible_bounds().size;
                    dimensions.width = dimensions.width.min(area.width);
                    dimensions.height = dimensions.height.min(area.height);
                }
                WindowBounds::Windowed(Bounds::centered(None, dimensions, cx))
            }
        };
        WindowOptions {
            display_id: id,
            window_bounds: Some(bounds),
            window_min_size: Some(size(px(910.), px(695.))),
            ..Default::default()
        }
    }

    pub(crate) fn attach_window(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.sync_theme(cx);
        cx.observe_window_appearance(window, |hub, _, cx| {
            if hub.settings.theme == settings::Theme::System {
                hub.sync_theme(cx);
                cx.notify();
            }
        })
        .detach();
        cx.observe_window_activation(window, |_, _, cx| cx.notify())
            .detach();
        cx.observe_window_visibility(window, |_, _, _, cx| cx.notify())
            .detach();
        self.capture_placement(window, cx);
        cx.observe_window_bounds(window, |hub, w, cx| hub.capture_placement(w, cx))
            .detach();
    }

    fn capture_placement(&mut self, window: &Window, cx: &App) {
        let placement = window.window_bounds();
        let b = placement.get_bounds();
        if b.size.width <= px(0.) || b.size.height <= px(0.) {
            return;
        }
        self.geometry.latest = Some(Placement {
            display: window
                .display(cx)
                .and_then(|d| d.uuid().ok())
                .map(|id| id.to_string()),
            x: b.origin.x.as_f32(),
            y: b.origin.y.as_f32(),
            width: b.size.width.as_f32(),
            height: b.size.height.as_f32(),
            maximized: matches!(placement, WindowBounds::Maximized(_)),
        });
    }

    // Persist only when leaving the window, never on every resize event.
    pub(super) fn store_placement(&mut self) {
        let Some(latest) = self.geometry.latest.take() else {
            return;
        };
        if self.settings.remember_window
            && self.settings.warning.is_none()
            && self.settings.window.as_ref() != Some(&latest)
            && let Err(err) = self.settings.update(|s| s.window = Some(latest))
        {
            self.settings.warning = Some(err.to_string());
        }
    }
}

#[test]
fn resized_portrait_screen_keeps_restored_window_visible() {
    let area = Bounds::new(point(px(-1080.), px(-240.)), size(px(1080.), px(1920.)));
    let placement = Placement {
        display: None,
        x: -1800.,
        y: 1700.,
        width: 1400.,
        height: 800.,
        maximized: true,
    };
    let WindowBounds::Maximized(bounds) = placement.bounds(area) else {
        panic!()
    };
    assert_eq!(bounds.origin, point(px(-1080.), px(880.)));
    assert_eq!(bounds.size, size(px(1080.), px(800.)));
}

#[test]
fn unplugged_display_preserves_size_on_primary_work_area() {
    let area = Bounds::new(point(px(0.), px(40.)), size(px(1920.), px(1040.)));
    let saved = Placement {
        display: Some("removed".into()),
        x: -1350.,
        y: -200.,
        width: 1210.,
        height: 876.,
        maximized: false,
    };
    let WindowBounds::Windowed(restored) = saved.bounds(area) else {
        panic!()
    };
    assert_eq!(restored.origin, area.origin);
    assert_eq!(restored.size, size(px(1210.), px(876.)));
}
