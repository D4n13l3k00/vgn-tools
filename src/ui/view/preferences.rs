use super::*;
use crate::ui::settings::DEFAULT_ACCENT;

impl Hub {
    pub(super) fn preferences(&self, cx: &Context<Self>) -> Div {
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
        let mut body = column()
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
            .child(
                panel()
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
            body =
                body.child(
                    panel()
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
        if crate::desktop::update::REPO.is_some() {
            body = body.child(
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
            );
        }
        if let Some(message) = &self.settings.warning {
            body = body.child(note(message.clone()).text_color(rgb(RED)));
        }
        body
    }
}
