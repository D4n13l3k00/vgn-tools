use super::*;
use crate::desktop::overlay;
use gpui::{
    App, Bounds, Pixels, WindowBackgroundAppearance, WindowBounds, WindowKind, WindowOptions,
    point, relative, size,
};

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
    screen: overlay::Screen,
    click: (f32, f32),
    height: Pixels,
}

pub(crate) fn close_quick(cx: &mut App) -> bool {
    let Some(panel) = cx.windows().into_iter().find_map(|w| w.downcast::<Quick>()) else {
        return false;
    };
    panel.update(cx, |_, w, _| w.remove_window()).is_ok()
}

fn placement(screen: &overlay::Screen, x: f32, y: f32, height: f32) -> Bounds<Pixels> {
    let area = screen.bounds;
    let margin = px(10.);
    let dimensions = size(
        px(374.).min(area.size.width - margin * 2.),
        px(height).min(area.size.height - margin * 2.),
    );
    let mut anchor = point(px(x), px(y));
    #[cfg(windows)]
    {
        use windows_sys::Win32::Graphics::Gdi::{GetMonitorInfoW, MONITORINFO};
        let mut info = MONITORINFO {
            cbSize: std::mem::size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        if unsafe { GetMonitorInfoW(u64::from(screen.id) as _, &mut info) } != 0 {
            let scale = px((info.rcWork.right - info.rcWork.left) as f32) / area.size.width;
            anchor = point(px(x / scale), px(y / scale));
        }
    }
    if (x, y) == (0., 0.) {
        anchor = area.bottom_right();
    }
    let left = anchor.x - dimensions.width / 2.;
    let top = if anchor.y < area.center().y {
        anchor.y + margin
    } else {
        anchor.y - dimensions.height - margin
    };
    let origin = point(
        left.clamp(
            area.left() + margin,
            area.right() - margin - dimensions.width,
        ),
        top.clamp(
            area.top() + margin,
            area.bottom() - margin - dimensions.height,
        ),
    );
    Bounds {
        origin,
        size: dimensions,
    }
}

pub(crate) fn quick_click(cx: &mut App, hub: Entity<Hub>, x: f32, y: f32) {
    if !supported(cx) || !hub.read(cx).settings.quick_panel || hub.read(cx).exit != Exit::Running {
        crate::show(cx, hub);
        return;
    }
    if close_quick(cx) {
        return;
    }
    let Some(screen) = overlay::select(overlay::screens(cx), "cursor") else {
        return crate::show(cx, hub);
    };
    let bounds = placement(&screen, x, y, quick_height(hub.read(cx)));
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
                    screen,
                    click: (x, y),
                    height: bounds.size.height,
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

fn quick_height(hub: &Hub) -> f32 {
    let Some(s) = live(hub) else { return 204. };
    let mut height: f32 = 156.;
    if s.setting(Key::ActiveDpi).is_some() {
        height += 34. + 42. * dpi::visible_levels(s).count().div_ceil(4) as f32;
    }
    if let Some(p) = s.setting(Key::Profile) {
        height += 34. + 42. * ((p.max - p.min + 1) as usize).div_ceil(4) as f32;
    }
    height.max(204.)
}

fn choice(
    hub: &Hub,
    key: Key,
    index: i32,
    text: String,
    color: Option<u32>,
    cx: &Context<Quick>,
) -> Stateful<Div> {
    let selected = hub
        .state
        .as_ref()
        .and_then(|s| s.setting(key))
        .is_some_and(|s| s.value == index);
    let tint = accent();
    let mut item = row()
        .id(format!("quick-{key:?}-{index}"))
        .relative()
        .justify_center()
        .gap_1()
        .flex_1()
        .min_w_0()
        .h(px(36.))
        .rounded_md()
        .bg(if selected {
            rgb(tint).opacity(0.13)
        } else {
            rgb(BUTTON)
        })
        .border_1()
        .border_color(rgb(if selected { tint } else { BUTTON }))
        .text_color(rgb(if selected { tint } else { INK }))
        .font_weight(FontWeight::SEMIBOLD)
        .when_some(color, |r, c| {
            r.child(div().size_2().rounded_full().bg(rgb(c)))
        })
        .child(
            div()
                .text_center()
                .line_height(px(15.))
                .text_size(px(if text.contains('\n') { 12. } else { 14. }))
                .child(text),
        );
    if !selected && !hub.busy {
        item = item
            .cursor_pointer()
            .child(motion::Hover { round: false })
            .on_click(cx.listener(move |panel, _, _, cx| {
                panel.hub.update(cx, |hub, cx| {
                    if !editable(hub) || live(hub).is_none() {
                        return;
                    }
                    if let Err(e) = hub.handle(Action::Choose(key, index), cx) {
                        hub.fail(e);
                    }
                    cx.notify();
                });
            }));
    }
    item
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

fn group(label: &'static str, entries: impl Iterator<Item = Stateful<Div>>) -> Div {
    let mut body = column().gap(px(6.)).child(note(label));
    let mut line = row().gap(px(6.));
    for (i, item) in entries.enumerate() {
        if i > 0 && i % 4 == 0 {
            body = body.child(line);
            line = row().gap(px(6.));
        }
        line = line.child(item);
    }
    body.child(line)
}

fn footer(text: &'static str, quit: bool, cx: &Context<Quick>) -> Stateful<Div> {
    div()
        .id(if quit { "quick-quit" } else { "quick-open" })
        .relative()
        .rounded_md()
        .h(px(36.))
        .px_3()
        .flex()
        .items_center()
        .justify_center()
        .when(!quit, |d| d.flex_1().bg(rgb(BUTTON)))
        .text_sm()
        .font_weight(FontWeight::MEDIUM)
        .cursor_pointer()
        .child(text)
        .child(motion::Hover { round: false })
        .on_click(cx.listener(move |panel, _, window, cx| {
            let hub = panel.hub.clone();
            if quit {
                hub.update(cx, |h, cx| h.request_quit(cx));
            }
            window.remove_window();
            cx.defer(move |cx| crate::show(cx, hub));
        }))
}

impl Render for Quick {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let hub = self.hub.read(cx);
        let target = px(quick_height(hub)).min(self.screen.bounds.size.height - px(20.));
        if target != self.height {
            let bounds = placement(&self.screen, self.click.0, self.click.1, target.as_f32());
            self.height = target;
            if let Err(e) = overlay::resize_panel(window, bounds) {
                eprintln!("VGN Tools: {e:#}");
            }
        }
        let state = live(hub);
        let name = hub
            .state
            .as_ref()
            .map(|s| s.model.as_str())
            .filter(|s| !s.is_empty())
            .or_else(|| hub.devices.get(hub.selected).map(|d| d.product.name))
            .unwrap_or("VGN Tools");
        let mut info = row().child(note(
            if hub
                .devices
                .get(hub.selected)
                .is_some_and(|d| d.product.receiver)
            {
                t!("2,4 ГГц", "2.4 GHz")
            } else {
                "USB"
            },
        ));
        if let Some(rate) = state.and_then(|s| s.setting(Key::Rate)) {
            info = info
                .child(note("·"))
                .child(note(value(Key::Rate, rate.value)));
        }
        if state.is_none() {
            info = row().child(note(if hub.devices.is_empty() {
                t!("Мышь не найдена", "No mouse detected")
            } else {
                t!(
                    "Подвигайте мышью, чтобы разбудить её",
                    "Move the mouse to wake it up"
                )
            }));
        }
        let mut head = row()
            .child(
                column()
                    .gap_0()
                    .child(
                        div()
                            .text_lg()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(model_label(name).to_owned()),
                    )
                    .child(info),
            )
            .child(space());
        let mut header = column().gap_1();
        if let Some(level) = hub.power.shown {
            let charging = state.is_some_and(|s| s.charging);
            let color = if charging {
                0x6beaff
            } else if hub.power.prefs.low(level) {
                RED
            } else {
                accent()
            };
            head = head.child(title(format!("{level}%")).text_color(rgb(color)));
            header = header.child(head).child(
                div().rounded_full().h(px(5.)).bg(rgb(BUTTON)).child(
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
        let mut body = column();
        if hub.error {
            body = body.child(note(hub.status.clone()).text_color(rgb(RED)));
        }
        if !hub.busy && !editable(hub) {
            body = body.child(note(t!(
                "Завершите действие в главном окне.",
                "Finish the current action in the main window."
            )));
        } else if let Some(s) = state {
            if let Some(active) = s.setting(Key::ActiveDpi) {
                body = body.child(group(
                    t!("Чувствительность · DPI", "Sensitivity · DPI"),
                    dpi::visible_levels(s)
                        .filter(|&i| active.accepts(i.into()))
                        .map(|i| {
                            let x = s.setting(Key::DpiX(i)).unwrap().value;
                            let text = match s.setting(Key::DpiY(i)) {
                                Some(y) if y.value != x => format!("{x}\n{}", y.value),
                                _ => x.to_string(),
                            };
                            choice(
                                hub,
                                Key::ActiveDpi,
                                i.into(),
                                text,
                                s.setting(Key::Color(i)).map(|v| v.value as u32),
                                cx,
                            )
                        }),
                ));
            }
            if let Some(p) = s.setting(Key::Profile) {
                body = body.child(group(
                    t!("Профиль", "Profile"),
                    (p.min..=p.max)
                        .filter(|&i| p.accepts(i))
                        .map(|i| choice(hub, Key::Profile, i, value(Key::Profile, i), None, cx)),
                ));
            }
        } else if !hub.busy {
            body = body.child(
                div()
                    .id("quick-refresh")
                    .rounded_md()
                    .bg(rgb(BUTTON))
                    .py_2()
                    .text_center()
                    .text_sm()
                    .cursor_pointer()
                    .child(t!("Обновить устройства", "Refresh devices"))
                    .on_click(cx.listener(|p, _, _, cx| p.hub.update(cx, |h, cx| h.scan(cx)))),
            );
        }
        column()
            .size_full()
            .rounded_xl()
            .bg(rgb(PANEL))
            .border_1()
            .border_color(rgb(0x484848))
            .p(px(GUTTER))
            .text_color(rgb(INK))
            .track_focus(&self.focus)
            .on_key_down(|e, w, _| {
                if e.keystroke.key == "escape" {
                    w.remove_window()
                }
            })
            .child(header.flex_shrink_0())
            .child(motion::Scroll {
                viewport: column().id("quick-settings").flex_1().min_h_0(),
                body: body.when(hub.busy, |d| d.opacity(0.6)),
            })
            .child(
                row()
                    .flex_shrink_0()
                    .child(footer(t!("Открыть VGN Tools", "Open VGN Tools"), false, cx))
                    .child(footer(t!("Выйти", "Quit"), true, cx)),
            )
            .with_animation("quick-in", transition(140), |d, t| d.opacity(t))
    }
}
