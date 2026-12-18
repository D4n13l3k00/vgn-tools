use super::super::history::ChartPoint;
use super::*;
use gpui::{Interpolate, Rgba, img, relative};

fn mouse(skin: &art::Skin, width: f32) -> impl IntoElement {
    img(skin.top)
        .w(px(width))
        .h(px(width / 0.62))
        .flex_shrink_0()
}

fn history_plot(points: Vec<ChartPoint>) -> impl IntoElement {
    let accent = rgb(accent());
    canvas(
        |_, _, _| (),
        move |bounds, _, window, _| {
            let left = bounds.origin.x + px(3.);
            let top = bounds.origin.y + px(3.);
            let width = (bounds.size.width - px(6.)).max(px(0.));
            let height = bounds.size.height - px(6.);
            for y in [0., 0.5, 1.] {
                window.paint_quad(gpui::fill(
                    gpui::Bounds::new(
                        gpui::point(left, top + height * y),
                        gpui::size(width, px(1.)),
                    ),
                    rgb(theme().button),
                ));
            }
            let mut line = gpui::PathBuilder::stroke(px(2.));
            let mut has_line = false;
            for (index, p) in points.iter().enumerate() {
                let center = gpui::point(
                    left + width * p.x,
                    top + height * (1. - f32::from(p.level) / 100.),
                );
                if p.joined {
                    line.line_to(center);
                    has_line = true;
                } else {
                    line.move_to(center);
                    if !points.get(index + 1).is_some_and(|next| next.joined) {
                        window.paint_quad(gpui::fill(
                            gpui::Bounds::new(
                                center - gpui::point(px(2.), px(2.)),
                                gpui::size(px(4.), px(4.)),
                            ),
                            accent,
                        ));
                    }
                }
            }
            if has_line && let Ok(path) = line.build() {
                window.paint_path(path, accent);
            }
        },
    )
    .w_full()
    .h(px(128.))
}

fn duration_label(minutes: u64) -> String {
    let hours = minutes / 60;
    let mins = minutes % 60;
    let days = hours / 24;
    if days > 0 {
        let hours = hours % 24;
        tf!("{days} дн. {hours} ч", "{days}d {hours}h")
    } else if hours > 0 && mins > 0 {
        tf!("{hours} ч {mins} мин", "{hours}h {mins}m")
    } else if hours > 0 {
        tf!("{hours} ч", "{hours}h")
    } else {
        tf!("{mins} мин", "{mins}m")
    }
}

fn battery_times(
    shown: Option<u8>,
    charging: bool,
    drain: Option<f64>,
    age: Option<u64>,
) -> (String, String) {
    let remaining = match (shown, charging, drain) {
        (_, true, _) => t!("После отключения зарядки", "After unplugging").into(),
        (None, _, _) => t!("Нет связи", "Offline").into(),
        (_, _, None) => t!("Недостаточно данных", "Not enough data").into(),
        (Some(level), false, Some(rate)) => {
            let minutes = f64::from(level) / rate * 60.;
            if level > 0 && minutes < 15. {
                t!("Меньше 15 мин", "Under 15 min").into()
            } else {
                let time = duration_label((minutes / 15.).round() as u64 * 15);
                tf!("≈ {time}", "≈ {time}")
            }
        }
    };
    let last = match age {
        _ if charging => t!("Заряжается", "Charging").into(),
        Some(age) if age < 60 => t!("Только что", "Just now").into(),
        Some(age) => {
            let time = duration_label(age / 60);
            tf!("{time} назад", "{time} ago")
        }
        None => t!("Нет данных", "No data").into(),
    };
    (remaining, last)
}

#[test]
fn forecast_follows_the_gauge_and_pauses_while_charging() {
    let (remaining, last) = battery_times(Some(40), false, Some(5.), Some(30));
    assert_eq!(remaining, t!("≈ 8 ч", "≈ 8h"));
    assert_eq!(last, t!("Только что", "Just now"));
    let (remaining, last) = battery_times(Some(40), true, Some(5.), Some(30));
    assert_eq!(
        remaining,
        t!("После отключения зарядки", "After unplugging")
    );
    assert_eq!(last, t!("Заряжается", "Charging"));
}

fn history_stat(label: &'static str, value: impl Into<SharedString>) -> Div {
    row()
        .flex_wrap()
        .justify_between()
        .child(label)
        .child(note(value))
}

impl Hub {
    fn skins(&self) -> (&'static [art::Skin], Option<&'static art::Skin>) {
        let Some(device) = self.devices.get(self.selected) else {
            return (&[], None);
        };
        let (options, detected) =
            art::select(device.pid, self.state.as_ref().and_then(|s| s.variant));
        let selected = self
            .finish
            .and_then(|name| options.iter().find(|s| s.name == name))
            .or_else(|| options.iter().find(|s| s.name == detected));
        (options, selected)
    }

    pub(super) fn gallery(&self, cx: &Context<Self>) -> Div {
        let (options, selected) = self.skins();
        let Some(selected) = selected else {
            return div();
        };
        let preview = row()
            .justify_center()
            .gap_10()
            .py(px(GUTTER))
            .child(mouse(selected, 155.))
            .child(img(selected.base).w(px(155.)).h(px(250.)));
        let mut gallery = column().child(
            div()
                .id("finish-preview")
                .rounded_lg()
                .bg(rgb(theme().hover))
                .child(
                    preview.with_animation(selected.name, transition(180), |art, t| {
                        art.opacity(0.65 + 0.35 * t)
                    }),
                ),
        );
        if options.len() > 1 {
            let mut strip = row()
                .flex_wrap()
                .child(note(t!("Цвет корпуса", "Shell color")));
            for (i, skin) in options.iter().enumerate() {
                strip = strip.child(
                    control(cx, skin.name, false, Action::Finish(skin.name))
                        .py_1()
                        .px_2()
                        .border_1()
                        .child(mouse(skin, 30.))
                        .with_spring(
                            ("finish-selection", i),
                            controls::selection_spring(skin.name == selected.name),
                            |swatch, t| {
                                swatch.border_color(Rgba::interpolate(
                                    rgb(theme().button),
                                    rgb(accent()),
                                    t.clamp(0., 1.),
                                ))
                            },
                        ),
                );
            }
            gallery = gallery.child(strip);
        }
        gallery
    }

    fn charge(&self, id: &'static str) -> Div {
        let Some(s) = self.state.as_ref() else {
            return note(t!("Нет данных", "No data"));
        };
        let Some(n) = self.power.shown else {
            return note(t!("Нет связи", "Offline"));
        };
        let color = if s.charging {
            theme().charging
        } else if self.power.prefs.low(n) {
            theme().red
        } else {
            accent()
        };
        let meter = div()
            .w(px(32.))
            .h(px(15.))
            .border_1()
            .rounded_sm()
            .border_color(rgb(color))
            .p(px(2.))
            .child(
                div().h_full().bg(rgb(color)).with_spring(
                    id,
                    gpui::SpringAnimation::new(gpui::SpringConfig::new(210., 29., 1.))
                        .to(n as f32 / 100.)
                        .with_epsilon(0.002),
                    |fill, t| fill.w(relative(t.clamp(0., 1.))),
                ),
            );
        let meter = if s.charging && n < 100 && self.geometry.foreground && self.settings.animations
        {
            meter
                .with_animation(
                    id,
                    Animation::new(Duration::from_millis(1800))
                        .repeat_synced()
                        .with_max_fps(12.),
                    move |meter, t| {
                        let pulse = (t * std::f32::consts::TAU).cos();
                        meter.border_color(rgb(color).opacity(0.8 + 0.2 * pulse))
                    },
                )
                .into_any_element()
        } else {
            meter.into_any_element()
        };
        row()
            .child(meter)
            .child(note(format!("{n}%")).text_color(rgb(color)))
            .when(s.charging, |r| r.child(note(t!("Зарядка", "Charging"))))
    }

    pub(super) fn device_card(&self) -> Div {
        let current = self.devices.get(self.selected);
        let name = self
            .state
            .as_ref()
            .map(|s| s.model.as_str())
            .filter(|s| !s.is_empty())
            .or_else(|| current.map(|d| d.product.name))
            .unwrap_or(t!("Нет мыши", "No mouse"));
        row()
            .gap_3()
            .py_2()
            .when_some(self.skins().1, |row, skin| {
                row.child(
                    div()
                        .w(px(52.))
                        .h(px(62.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded_md()
                        .bg(rgb(theme().button))
                        .child(mouse(skin, 32.)),
                )
            })
            .child(
                column()
                    .gap_1()
                    .flex_1()
                    .min_w_0()
                    .child(
                        div()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(model_label(name).to_owned()),
                    )
                    .when_some(current, |c, d| {
                        c.child(
                            row()
                                .flex_wrap()
                                .when(self.has_page(Page::Battery), |r| {
                                    r.child(self.charge("sidebar-charge"))
                                })
                                .child(note(if d.product.receiver {
                                    t!("2,4 ГГц", "2.4 GHz")
                                } else {
                                    "USB"
                                })),
                        )
                    }),
            )
    }

    fn battery_history(&self, cx: &Context<Self>) -> Div {
        let days = self.power.history_days;
        let ranges = [
            (
                1,
                "charge-day",
                t!("Сутки", "Day"),
                t!("24 ч назад", "24h ago"),
            ),
            (
                7,
                "charge-week",
                t!("Неделя", "Week"),
                t!("7 дн. назад", "7d ago"),
            ),
            (
                30,
                "charge-month",
                t!("Месяц", "Month"),
                t!("30 дн. назад", "30d ago"),
            ),
        ];
        let start = ranges.iter().find(|r| r.0 == days).map_or("", |r| r.3);
        let picker = row()
            .flex_wrap()
            .children(ranges.map(|(range, id, label, _)| {
                button(cx, id, label, days == range, Action::HistoryDays(range))
            }));
        let chart = self.power.history.chart(days);
        let insufficient = t!("Недостаточно данных", "Not enough data");
        let rate = chart.drain_per_hour.map_or_else(
            || insufficient.into(),
            |rate| {
                let decimals = if rate < 0.1 { 2 } else { 1 };
                tf!("{rate:.decimals$}% в час", "{rate:.decimals$}% per hour")
            },
        );
        let (projection, last) = battery_times(
            self.power.shown,
            self.state.as_ref().is_some_and(|s| s.charging),
            chart.drain_per_hour,
            chart.last_charge_age,
        );
        let plot = if chart.points.is_empty() {
            note(t!(
                "За этот период нет записей о заряде.",
                "No battery readings in this period."
            ))
            .py_4()
        } else {
            row()
                .items_start()
                .child(
                    column()
                        .gap_0()
                        .h(px(128.))
                        .justify_between()
                        .child(note("100%"))
                        .child(note("50%"))
                        .child(note("0%")),
                )
                .child(
                    column()
                        .gap_1()
                        .flex_1()
                        .min_w_0()
                        .child(history_plot(chart.points))
                        .child(
                            row()
                                .justify_between()
                                .child(note(start))
                                .child(note(t!("Сейчас", "Now"))),
                        ),
                )
        };
        panel()
            .child(title(t!("История заряда", "Battery history")))
            .child(picker)
            .child(plot)
            .child(history_stat(
                t!("Расход за активный час", "Drain per active hour"),
                rate,
            ))
            .child(history_stat(
                t!("Осталось активной работы", "Estimated active time left"),
                projection,
            ))
            .child(history_stat(t!("Последняя зарядка", "Last charge"), last))
            .child(note(t!(
                "Прогноз учитывает текущий процент заряда и расход за выбранный период. Сон и зарядка в расчёт не входят.",
                "The estimate uses the displayed charge and drain over the selected period. It excludes sleep and charging."
            )))
    }

    pub(super) fn power_page(&self, cx: &Context<Self>) -> Div {
        let prefs = &self.power.prefs;
        let switch = |id: &'static str, caption: &'static str, checked: bool, action| {
            row()
                .child(caption)
                .child(space())
                .child(controls::toggle(cx, id, checked, action))
        };
        let mut list = row().flex_wrap();
        for &n in prefs.thresholds.iter().rev() {
            list = list.child(button(
                cx,
                format!("drop{n}"),
                format!("{n}%   ×"),
                false,
                Action::DropThreshold(n),
            ));
        }
        let mut body = column()
            .child(
                panel()
                    .child(row().child(title(t!("Заряд мыши", "Mouse battery"))).child(space()).child(self.charge("power-charge")))
                    .when_some(
                        self.state.as_ref().and_then(|s| s.millivolts),
                        |p, mv| p.child(note(tf!("Напряжение: {mv} мВ", "Battery voltage: {mv} mV"))),
                    )
                    .when(self.tray.is_ok(), |p| {
                        p.child(switch("percent", t!("Процент заряда на значке в трее", "Show battery percentage on tray icon"), prefs.percentage, Action::Percentage))
                    })
                    .when(self.devices.get(self.selected).is_some_and(|d| matches!(d.product.family,"vgn-f1-pm"|"vgn-y2")), |p| {
                        p.child(column().gap_1()
                            .child(switch("recalculate",t!("Рассчитывать заряд как в VGN VHUB","Estimate battery level like VGN VHUB"),prefs.recalculate,Action::Recalculate))
                            .child(note(t!("Учитывать напряжение и сглаживать скачки. Выключите, чтобы видеть процент от мыши.","Use voltage when available and smooth sudden changes. Turn off to show the mouse’s own reading."))))
                    })
                    .child(column().gap_1().child(switch("alerts", t!("Уведомления о низком заряде", "Low battery alerts"), prefs.notifications, Action::Alerts))
                    .child(switch("full-alert", t!("Уведомление о полной зарядке", "Full charge alert"), prefs.full_alert, Action::FullAlert))
                    .child(note(t!(
                        "Заряд обновляется и в трее. Если мышь спит, процент появится, когда она проснётся.",
                        "Battery monitoring continues in the tray. If the mouse is asleep, the percentage returns when it wakes."
                    )))),
            )
            .child(self.battery_history(cx))
            .child(
                panel().child(column().gap_1().child(title(t!("Когда предупредить", "Alert thresholds")))
                    .child(note(if prefs.thresholds.is_empty() {
                        t!("Добавьте порог от 1 до 99%.", "Add a threshold from 1 to 99%.")
                    } else {
                        t!(
                            "На каждом пороге придёт одно уведомление. Чтобы удалить порог, нажмите на него.",
                            "You’ll get one alert at each threshold. Click a threshold to remove it."
                        )
                    })))
                    .child(list)
                    .child(row().flex_wrap()
                        .child(button(cx, "minus10", "−10", false, Action::Threshold(-10)))
                        .child(button(cx, "minus1", "−", false, Action::Threshold(-1)))
                        .child(title(format!("{}%", self.power.input)).min_w(px(58.)).text_center())
                        .child(button(cx, "plus1", "+", false, Action::Threshold(1)))
                        .child(button(cx, "plus10", "+10", false, Action::Threshold(10)))
                        .child(button(cx, "add", t!("Добавить порог", "Add threshold"), true, Action::AddThreshold))),
            )
            .child(row().child(button(cx, "test", t!("Проверить уведомления", "Test alerts"), false, Action::TestAlert)));
        if let Some(message) = &self.power.warning {
            body = body.child(note(message.clone()).text_color(rgb(theme().red)));
        }
        if let Some(message) = &self.power.history.warning {
            body = body.child(note(message.clone()).text_color(rgb(theme().red)));
        }
        body
    }

    pub(super) fn dpi(&self, state: &State, cx: &Context<Self>) -> Div {
        let mut body = column();
        if let Some(skin) = self.skins().1 {
            let active = state.setting(Key::ActiveDpi).and_then(|a| {
                let i = a.value as u8;
                state.setting(Key::DpiX(i)).map(|x| (i, x))
            });
            let mut hero = row()
                .rounded_lg()
                .bg(gpui::linear_gradient(
                    105.,
                    gpui::linear_color_stop(rgb(mix(theme().panel, accent(), 9)), 0.),
                    gpui::linear_color_stop(rgb(theme().panel), 0.8),
                ))
                .justify_center()
                .gap_10()
                .py(px(GUTTER))
                .flex_shrink_0()
                .child(
                    div()
                        .flex()
                        .justify_end()
                        .when(active.is_some(), |d| d.flex_1().min_w_0())
                        .child(
                            div()
                                .id("mouse-preview")
                                .relative()
                                .w(px(125.))
                                .h(px(185.))
                                .on_hover(cx.listener(|hub, over: &bool, _, cx| {
                                    hub.preview_hovered = *over;
                                    cx.notify();
                                }))
                                .child(div().absolute().size_full().with_spring(
                                    "mouse-turn",
                                    controls::selection_spring(self.preview_hovered),
                                    move |layer, t| {
                                        let t = t.clamp(0., 1.);
                                        let width = 115. + 6. * t;
                                        layer
                                            .left(px((125. - width) * 0.5))
                                            .top(px(-5. * t))
                                            .child(
                                                img(skin.top)
                                                    .absolute()
                                                    .w(px(width))
                                                    .h(px(185. + 9. * t))
                                                    .opacity(1. - t),
                                            )
                                            .child(
                                                img(skin.base)
                                                    .absolute()
                                                    .w(px(width))
                                                    .h(px(185. + 9. * t))
                                                    .opacity(t),
                                            )
                                    },
                                )),
                        ),
                );
            if let Some((i, x)) = active {
                let dpi = match state.setting(Key::DpiY(i)) {
                    Some(y) if x.value != y.value => format!("{} × {}", x.value, y.value),
                    _ => x.value.to_string(),
                };
                let mut details = column()
                    .flex_1()
                    .min_w_0()
                    .gap_1()
                    .child(note(model_label(&state.model).to_owned()))
                    .child(
                        row()
                            .child(
                                div()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_size(px(34.))
                                    .text_color(rgb(accent()))
                                    .child(motion::DpiReading(dpi.into())),
                            )
                            .child(title("DPI")),
                    );
                if let Some(rate) = state.setting(Key::Rate) {
                    details = details.child(note(value(rate.key, rate.value)));
                }
                hero = hero.child(details);
            }
            body = body.child(hero);
        }
        body.child(self.levels(state, cx))
    }

    pub(super) fn button_layout(&self, bindings: &[Binding], cx: &Context<Self>) -> Div {
        let skin = self.skins().1;
        let dpi_left = skin.is_some_and(|s| {
            ["f2", "y2", "dragonfly3Mini", "falcon3"]
                .iter()
                .any(|name| s.name.starts_with(name))
        });
        // Anchor the callouts to the same 162 × 262 image on narrow and wide windows.
        let points = [
            (true, 47., 28.),
            (false, 115., 101.),
            (false, 81., 42.),
            (true, 14., 149.),
            (true, 14., 89.),
            (dpi_left, 81., 211.),
        ];
        let mut diagram = div()
            .flex()
            .justify_center()
            .relative()
            .flex_shrink_0()
            .w(px(534.))
            .h(px(262.))
            .when_some(skin, |d, s| d.child(mouse(s, 162.)));
        let mut extra = row().flex_wrap();
        for (i, binding) in bindings.iter().enumerate() {
            let selected = self.button == i;
            let label = control(cx, format!("btn{i}"), false, Action::Button(i))
                .w(px(156.))
                .h(px(52.))
                .py_1()
                .border_1()
                .border_color(rgb(if selected { accent() } else { theme().button }))
                .bg(rgb(if selected {
                    mix(theme().panel, accent(), 11)
                } else {
                    theme().hover
                }))
                .child(
                    div()
                        .text_color(rgb(if selected { accent() } else { theme().ink }))
                        .child(button_name(i)),
                )
                .child(note(keys::describe(binding)).truncate());
            let Some(&(left, x, y)) = skin.and_then(|_| points.get(i)) else {
                extra = extra.child(label);
                continue;
            };
            let point = 186. + x;
            let edge = if left { 156. } else { 378. };
            let color = rgb(if selected { accent() } else { theme().muted });
            diagram = diagram
                .child(
                    div()
                        .absolute()
                        .left(px(if left { edge } else { point }))
                        .top(px(y))
                        .w(px(if left { point - edge } else { edge - point }))
                        .h(px(1.))
                        .bg(color),
                )
                .child(
                    label
                        .absolute()
                        .left(px(if left { 0. } else { edge }))
                        .top(px(y - 26.)),
                )
                .child(
                    pill(cx, format!("point{i}"), selected, Action::Button(i))
                        .absolute()
                        .left(px(point - 7.))
                        .top(px(y - 7.))
                        .size(px(14.))
                        .p_0()
                        .border_2()
                        .border_color(color),
                );
        }
        panel()
            .items_center()
            .when(skin.is_some(), |d| d.child(diagram))
            .when(skin.is_none() || bindings.len() > points.len(), |d| {
                d.child(extra)
            })
    }
}
