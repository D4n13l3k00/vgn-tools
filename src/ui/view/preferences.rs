use super::*;
use crate::ui::navigation::SettingsTab;
use crate::ui::settings::DEFAULT_ACCENT;

impl Hub {
    fn osd_preferences(&self, cx: &Context<Self>) -> Div {
        use osd::OptionChange::*;
        let prefs = &self.settings.osd;
        let mut card = panel().child(
            row()
                .child(title(t!(
                    "Индикатор DPI и профиля",
                    "DPI and profile indicator"
                )))
                .child(space())
                .child(controls::toggle(
                    cx,
                    "osd",
                    prefs.enabled,
                    Action::Osd(Enabled),
                )),
        );
        if !prefs.enabled {
            return card;
        }
        let preview = row().child(button(
            cx,
            "osd-preview",
            t!("Показать пример", "Preview"),
            false,
            Action::PreviewOsd,
        ));
        if cx.compositor_name() == "Wayland" {
            return card
                .child(note(t!(
                    "В Wayland индикатор показывается как системное уведомление.",
                    "On Wayland, the indicator uses system notifications."
                )))
                .child(self.slider(&prefs.setting(osd::DURATION).unwrap(), cx))
                .child(preview);
        }

        let fixed = !matches!(prefs.monitor.as_str(), "cursor" | "primary");
        let primary = self
            .screens
            .iter()
            .position(|s| s.primary)
            .or_else(|| (!self.screens.is_empty()).then_some(0));
        let target = match prefs.monitor.as_str() {
            "cursor" => self.screens.iter().position(|s| s.pointer).or(primary),
            "primary" => primary,
            key => self.screens.iter().position(|s| s.key == key),
        };
        let edited = self.screens.iter().position(|s| s.key == prefs.editing);
        let initial = edited.or(target).or(primary);
        let mut modes = row().flex_wrap();
        for (key, label) in [
            ("cursor", t!("За курсором", "Follow cursor")),
            ("primary", t!("Основной", "Primary")),
        ] {
            modes = modes.child(button(
                cx,
                format!("osd-mode-{key}"),
                label,
                prefs.monitor == key,
                Action::Osd(Monitor(key.to_owned())),
            ));
        }
        let fixed_key = if fixed {
            Some(prefs.monitor.as_str())
        } else {
            initial.map(|i| self.screens[i].key.as_str())
        };
        if let Some(key) = fixed_key {
            modes = modes.child(button(
                cx,
                "osd-mode-fixed",
                t!("Фиксированный", "Fixed"),
                fixed,
                Action::Osd(Monitor(key.to_owned())),
            ));
        }
        card = card
            .child(column().gap_1().child(note(t!("Монитор", "Display"))).child(modes))
            .when(fixed && target.is_none(), |p| {
                p.child(note(t!(
                    "Выбранный монитор отключён. Индикатор появится на основном.",
                    "The selected display is disconnected. The indicator will use the primary display."
                )))
            });
        if let Some(i) = initial {
            let selected = if prefs.per_screen {
                edited
            } else if prefs.monitor == "cursor" {
                None
            } else {
                target
            };
            card = card
                .child(
                    column()
                        .gap_1()
                        .child(
                            row()
                                .child(t!(
                                    "Настройки для каждого монитора",
                                    "Separate display settings"
                                ))
                                .child(space())
                                .child(controls::toggle(
                                    cx,
                                    "osd-per-screen",
                                    prefs.per_screen,
                                    Action::Osd(PerScreen(self.screens[i].key.clone())),
                                )),
                        )
                        .child(note(if fixed {
                            t!(
                                "Нажмите зону, чтобы выбрать монитор и положение индикатора.",
                                "Choose a zone to set the display and indicator position."
                            )
                        } else {
                            t!(
                                "Нажмите зону, чтобы выбрать положение индикатора.",
                                "Choose a zone to set the indicator position."
                            )
                        })),
                )
                .child(self.osd_monitor_map(selected, cx));
        } else {
            card = card.child(note(t!("Мониторы не найдены.", "No displays found.")));
        }

        if prefs.per_screen {
            card = card.child(if let Some(i) = edited {
                note(tf!("Настройки монитора {}", "Display {} settings", i + 1))
            } else {
                note(t!(
                    "Выберите зону на мониторе, чтобы настроить его.",
                    "Choose a zone on a display to edit its settings."
                ))
            });
        }
        if !prefs.per_screen || edited.is_some() {
            card = card.child(note(t!("Непрозрачность", "Opacity")));
            for keys in [[osd::OPACITY, osd::BACKGROUND], [osd::DURATION, osd::SCALE]] {
                card = card.child(row().gap_5().items_start().children(keys.map(|key| {
                    self.slider(&prefs.setting(key).unwrap(), cx)
                        .flex_1()
                        .min_w_0()
                })));
            }
        }
        card.child(
            row()
                .child(t!(
                    "Скрывать в полноэкранных приложениях",
                    "Hide in fullscreen apps"
                ))
                .child(space())
                .child(controls::toggle(
                    cx,
                    "osd-fullscreen",
                    prefs.hide_fullscreen,
                    Action::Osd(Fullscreen),
                )),
        )
        .child(preview)
    }

    fn osd_monitor_map(&self, selected: Option<usize>, cx: &Context<Self>) -> Div {
        const VIEW_WIDTH: f32 = 520.;
        const VIEW_HEIGHT: f32 = 248.;
        const MIN_DISPLAY_SIDE: f32 = 90.;
        let (left, top, right, bottom, shortest) = self.screens.iter().fold(
            (
                f32::INFINITY,
                f32::INFINITY,
                f32::NEG_INFINITY,
                f32::NEG_INFINITY,
                f32::INFINITY,
            ),
            |(left, top, right, bottom, shortest), s| {
                let x = f32::from(s.bounds.origin.x);
                let y = f32::from(s.bounds.origin.y);
                let w = f32::from(s.bounds.size.width);
                let h = f32::from(s.bounds.size.height);
                (
                    left.min(x),
                    top.min(y),
                    right.max(x + w),
                    bottom.max(y + h),
                    shortest.min(w.min(h)),
                )
            },
        );
        let width = right - left;
        let height = bottom - top;
        let scale = (VIEW_WIDTH / width)
            .min(VIEW_HEIGHT / height)
            .max(MIN_DISPLAY_SIDE / shortest);
        let (width, height) = (width * scale, height * scale);
        let prefs = &self.settings.osd;
        let common_cursor = !prefs.per_screen && prefs.monitor == "cursor";
        let color = accent();
        let zones = [
            [
                (0, t!("Слева вверху", "Top left")),
                (5, t!("Вверху по центру", "Top center")),
                (1, t!("Справа вверху", "Top right")),
            ],
            [
                (6, t!("Слева по центру", "Middle left")),
                (7, t!("По центру", "Center")),
                (8, t!("Справа по центру", "Middle right")),
            ],
            [
                (2, t!("Слева внизу", "Bottom left")),
                (4, t!("Внизу по центру", "Bottom center")),
                (3, t!("Справа внизу", "Bottom right")),
            ],
        ];
        let map = div()
            .relative()
            .w(px(width))
            .h(px(height))
            .flex_shrink_0()
            .children(self.screens.iter().enumerate().map(|(i, s)| {
                let selected = selected == Some(i);
                let position = prefs.appearance(&s.key).position;
                let bounds = s.bounds;
                column()
                    .absolute()
                    .left(px((f32::from(bounds.origin.x) - left) * scale + 2.))
                    .top(px((f32::from(bounds.origin.y) - top) * scale + 2.))
                    .w(px(f32::from(bounds.size.width) * scale - 4.))
                    .h(px(f32::from(bounds.size.height) * scale - 4.))
                    .gap_1()
                    .p_1()
                    .rounded_md()
                    .bg(rgb(SIDE))
                    .border_1()
                    .border_color(rgb(if selected { color } else { BUTTON }))
                    .children(zones.map(|zones| {
                        div().flex().flex_1().min_h_0().gap_1().children(zones.map(
                            |(zone, label)| {
                                let active = zone == position && (selected || common_cursor);
                                let saved = zone == position && prefs.per_screen;
                                clickable(
                                    cx,
                                    format!("osd-zone-{}-{zone}", s.key),
                                    active,
                                    Action::Osd(osd::OptionChange::Zone(s.key.clone(), zone)),
                                )
                                .role(gpui::Role::Button)
                                .aria_label(tf!("Монитор {}, {}", "Display {}, {}", i + 1, label))
                                .aria_selected(active || saved)
                                .tab_index(0)
                                .flex()
                                .flex_1()
                                .min_w_0()
                                .p_0()
                                .items_center()
                                .justify_center()
                                .rounded_sm()
                                .border_1()
                                .border_color(rgb(INK).opacity(0.))
                                .hover(|d| d.border_color(rgb(MUTED)))
                                .focus_visible(|d| d.border_color(rgb(INK)))
                                .when(saved && !active, |d| d.bg(rgb(mix(BUTTON, color, 35))))
                                .when(zone == 7, |d| d.child((i + 1).to_string()))
                            },
                        ))
                    }))
            }));
        div().flex().justify_center().child(
            div()
                .id("osd-display-map")
                .w(px(width.min(VIEW_WIDTH)))
                .h(px(height.min(VIEW_HEIGHT)))
                .overflow_scroll()
                .child(map),
        )
    }

    fn language_preferences(&self, cx: &Context<Self>) -> Div {
        use crate::i18n::Language;

        panel().child(title(t!("Язык", "Language"))).child(
            row().flex_wrap().children(
                [
                    ("system", t!("Как в системе", "System"), Language::System),
                    ("en", "English", Language::En),
                    ("ru", "Русский", Language::Ru),
                ]
                .map(|(id, label, language)| {
                    button(
                        cx,
                        format!("language-{id}"),
                        label,
                        self.settings.language == language,
                        Action::Language(language),
                    )
                }),
            ),
        )
    }

    pub(super) fn settings_tabs(&self, cx: &Context<Self>) -> Stateful<Div> {
        use SettingsTab::*;
        let tabs = [
            (Interface, t!("Интерфейс", "Interface")),
            (
                Startup,
                if self.has_tray() {
                    t!("Запуск и трей", "Startup and tray")
                } else {
                    t!("Запуск", "Startup")
                },
            ),
            (Indicator, t!("Индикатор DPI", "DPI indicator")),
            (Updates, t!("Обновления", "Updates")),
        ];
        let count = tabs.len() - usize::from(crate::desktop::update::REPO.is_none());
        let tabs = &tabs[..count];
        let selected = tabs
            .iter()
            .position(|(tab, _)| *tab == self.settings_tab)
            .unwrap_or_default();
        let width = 1. / count as f32;
        row()
            .id("settings-tabs")
            .role(gpui::Role::TabList)
            .relative()
            .flex_shrink_0()
            .gap_0()
            .child(
                div()
                    .absolute()
                    .bottom_0()
                    .w_full()
                    .h(px(1.))
                    .bg(rgb(BUTTON)),
            )
            .children(tabs.iter().map(|&(tab, name)| {
                let active = tab == self.settings_tab;
                clickable(
                    cx,
                    format!("settings-{tab:?}"),
                    false,
                    Action::SettingsTab(tab),
                )
                .role(gpui::Role::Tab)
                .aria_selected(active)
                .relative()
                .flex_1()
                .px_1()
                .py_0()
                .h(px(42.))
                .flex()
                .items_center()
                .justify_center()
                .bg(gpui::rgba(0))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(rgb(if active { accent() } else { MUTED }))
                .when(!active, |item| {
                    item.hover(|d| d.text_color(rgb(INK)))
                        .child(motion::Hover { round: false })
                })
                .child(name)
            }))
            .child(
                div()
                    .absolute()
                    .bottom_0()
                    .h(px(3.))
                    .w(gpui::relative(width))
                    .rounded_full()
                    .bg(rgb(accent()))
                    .with_spring(
                        "settings-underline",
                        gpui::SpringAnimation::new(gpui::SpringConfig::new(740., 46., 1.))
                            .to(selected as f32)
                            .with_epsilon(0.001),
                        move |line, index| line.left(gpui::relative(index * width)),
                    ),
            )
    }

    pub(super) fn preferences(&self, cx: &Context<Self>) -> Div {
        let mut body = match self.settings_tab {
            SettingsTab::Interface => self.interface_preferences(cx),
            SettingsTab::Startup => self.startup_preferences(cx),
            SettingsTab::Indicator => column().child(self.osd_preferences(cx)),
            SettingsTab::Updates => self.update_preferences(cx),
        };
        if let Some(message) = &self.settings.warning {
            body = body.child(note(message.clone()).text_color(rgb(RED)));
        }
        body
    }

    fn interface_preferences(&self, cx: &Context<Self>) -> Div {
        let current = self.settings.accent;
        let mut choices = row().flex_wrap();
        for color in [
            DEFAULT_ACCENT,
            0x62e6aa,
            0x64dcff,
            0x80aaff,
            0xb99aff,
            0xff93c9,
            0xff9073,
            0xffcb65,
        ] {
            choices = choices.child(
                pill(cx, format!("accent-{color}"), false, Action::Accent(color))
                    .size_8()
                    .p(px(3.))
                    .bg(rgb(PANEL))
                    .border_1()
                    .border_color(rgb(if current == color { INK } else { PANEL }))
                    .child(div().size_full().rounded_full().bg(rgb(color))),
            );
        }
        choices = choices.child(space()).child(
            control(cx, "choose-accent", false, Action::Edit(APP_ACCENT))
                .flex()
                .items_center()
                .gap_2()
                .child(div().size_4().rounded_sm().bg(rgb(current)))
                .child(format!("#{current:06X}")),
        );
        column()
            .child(
                panel()
                    .child(title(t!("Акцентный цвет", "Accent color")))
                    .child(choices)
                    .when(current != accent(), |p| {
                        p.child(note(t!(
                            "Для контраста интерфейс использует более светлый оттенок.",
                            "The interface uses a lighter shade for contrast."
                        )))
                    }),
            )
            .child(self.language_preferences(cx))
    }

    fn startup_preferences(&self, cx: &Context<Self>) -> Div {
        let mut body = column().child(
            panel()
                .gap_1()
                .child(
                    row()
                        .child(t!("Запускать при входе в систему", "Start at login"))
                        .child(space())
                        .child(controls::toggle(
                            cx,
                            "startup",
                            self.settings.startup,
                            Action::Startup,
                        )),
                )
                .when(self.has_tray(), |p| {
                    p.child(note(t!(
                        "VGN Tools запустится в трее, без окна.",
                        "VGN Tools will start in the tray without opening a window."
                    )))
                }),
        );
        if self.has_tray() {
            let minimize = self.settings.close_to_tray;
            if quick::supported(cx) {
                let quick = self.settings.quick_panel;
                body = body.child(
                    panel()
                        .gap_1()
                        .child(
                            row()
                                .child(t!("Щелчок по значку в трее", "Tray icon click"))
                                .child(space())
                                .child(button(
                                    cx,
                                    "tray-panel",
                                    t!("Быстрые настройки", "Quick settings"),
                                    quick,
                                    Action::QuickPanel(true),
                                ))
                                .child(button(
                                    cx,
                                    "tray-main",
                                    t!("Главное окно", "Main window"),
                                    !quick,
                                    Action::QuickPanel(false),
                                )),
                        )
                        .when(quick, |p| {
                            p.child(note(t!(
                                "Двойной щелчок открывает главное окно.",
                                "Double-click to open the main window."
                            )))
                        }),
                );
            }
            body =
                body.child(
                    panel()
                        .gap_1()
                        .child(
                            row()
                                .child(t!("При закрытии окна", "When closing the window"))
                                .child(space())
                                .child(button(
                                    cx,
                                    "close-tray",
                                    t!("Свернуть в трей", "Minimize to tray"),
                                    minimize,
                                    Action::CloseToTray(true),
                                ))
                                .child(button(
                                    cx,
                                    "close-quit",
                                    t!("Выйти", "Quit"),
                                    !minimize,
                                    Action::CloseToTray(false),
                                )),
                        )
                        .when(!minimize, |p| {
                            p.child(note(t!(
                        "Уведомления о заряде не будут приходить, пока VGN Tools закрыта.",
                        "You won’t get battery alerts while VGN Tools is closed."
                    )).text_color(rgb(RED)))
                        }),
                );
        }
        body
    }

    fn update_preferences(&self, cx: &Context<Self>) -> Div {
        column().child(
            panel()
                .child(
                    row()
                        .child(title(t!("Обновления", "Updates")))
                        .child(space())
                        .child(note(format!("v{}", env!("CARGO_PKG_VERSION")))),
                )
                .child(
                    row()
                        .child(t!(
                            "Проверять обновления при запуске и раз в сутки",
                            "Check for updates at startup and once a day"
                        ))
                        .child(space())
                        .child(controls::toggle(
                            cx,
                            "automatic-updates",
                            self.settings.auto_update,
                            Action::AutomaticUpdates,
                        )),
                )
                .child(row().child(button(
                    cx,
                    "app-updates",
                    t!("Проверить обновления", "Check for updates"),
                    false,
                    Action::ShowUpdates,
                ))),
        )
    }
}
