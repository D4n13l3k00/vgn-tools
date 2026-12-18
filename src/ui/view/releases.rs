mod markdown;
use super::*;
use crate::desktop::update::{Channel, REPO, Stage, VERSION, channel};
use crate::ui::updates::{ActiveUpdate, UpdateNotice};

pub(super) fn badge(state: &Updates, cx: &Context<Hub>) -> Div {
    let version = format!("v{VERSION}");
    if REPO.is_none() {
        return note(version);
    }
    let caption = match state {
        Updates::Available(available) => {
            tf!("Доступна v{}", "v{} available", available.update.version)
        }
        Updates::Installing(active) => {
            let progress = active.control.progress();
            if progress.stage == Stage::Downloading {
                tf!(
                    "Загрузка {}%",
                    "Downloading {}%",
                    progress.received * 100 / active.total
                )
            } else {
                t!("Обновление…", "Updating…").into()
            }
        }
        _ => version,
    };
    row().child(
        pill(
            cx,
            "updates",
            matches!(state, Updates::Available(_)),
            Action::ShowUpdates,
        )
        .py_1()
        .child(caption),
    )
}

pub(super) fn dialog(state: &Updates, cx: &Context<Hub>) -> Div {
    let mut card = panel().child(title(format!("VGN Tools · v{VERSION}")));
    let mut actions = row()
        .flex_wrap()
        .child(button(
            cx,
            "release-page",
            "GitHub",
            false,
            Action::ReleasePage,
        ))
        .child(space());
    match state {
        Updates::Available(available) => {
            let update = &available.update;
            let format = match channel() {
                Channel::Portable => t!("Портативная версия", "Portable"),
                #[cfg(windows)]
                Channel::Setup => t!("Установщик Windows", "Windows Setup"),
                #[cfg(unix)]
                Channel::Deb => "DEB",
                #[cfg(unix)]
                Channel::Rpm => "RPM",
            };
            card = panel()
                .child(title(tf!(
                    "Что нового в VGN Tools {}",
                    "What’s new in VGN Tools {}",
                    update.version
                )))
                .child(markdown::render(&update.notes))
                .child(note(tf!(
                    "v{VERSION} → v{} · {format} · {:.1} МБ",
                    "v{VERSION} → v{} · {format} · {:.1} MiB",
                    update.version,
                    update.size as f64 / 1048576.
                )));
            match &available.notice {
                Some(UpdateNotice::Canceled) => {
                    card = card.child(note(t!("Загрузка отменена.", "Download canceled.")));
                }
                Some(UpdateNotice::Failed { message, .. }) => {
                    card = card.child(note(message.clone()).text_color(rgb(theme().red)));
                }
                None => {}
            }
            if cfg!(unix) && channel() != Channel::Portable {
                card = card.child(note(t!(
                    "Менеджер пакетов запросит права администратора.",
                    "The package manager will ask for administrator permissions."
                )));
            }
            if available.choosing_path {
                card = card.child(note(t!(
                    "Выберите, куда сохранить обновление…",
                    "Choose where to save the update…"
                )));
            } else {
                let retry_save = matches!(
                    &available.notice,
                    Some(UpdateNotice::Failed { saving: true, .. })
                );
                let retry_install = matches!(
                    &available.notice,
                    Some(UpdateNotice::Failed { saving: false, .. })
                );
                actions = actions
                    .child(button(
                        cx,
                        "save-update",
                        if retry_save {
                            t!("Повторить сохранение…", "Retry saving…")
                        } else {
                            t!("Сохранить как…", "Save as…")
                        },
                        false,
                        Action::SaveUpdate,
                    ))
                    .child(button(
                        cx,
                        "install-update",
                        if retry_install {
                            t!("Повторить обновление", "Retry update")
                        } else {
                            t!("Обновить и перезапустить", "Update and restart")
                        },
                        true,
                        Action::InstallUpdate,
                    ));
            }
        }
        Updates::Installing(active) => {
            let progress = active.control.progress();
            card = card.child(update_progress(
                active,
                progress.stage,
                progress.received,
                cx,
            ));
            if progress.stage == Stage::Downloading {
                actions = actions.child(button(
                    cx,
                    "cancel-update",
                    t!("Отменить загрузку", "Cancel download"),
                    false,
                    Action::CancelUpdate,
                ));
            }
        }
        Updates::Saved(path) => {
            card = card
                .child(t!("Файл сохранён", "File saved"))
                .child(note(path.display().to_string()));
            actions = actions.child(button(
                cx,
                "check-update",
                t!("Проверить", "Check for updates"),
                false,
                Action::CheckUpdates,
            ));
        }
        Updates::Checking => {
            card = card.child(t!("Проверяем обновления…", "Checking for updates…"))
        }
        Updates::Idle | Updates::Current | Updates::Failed(_) => {
            if let Updates::Failed(message) = state {
                card = card.child(note(message.clone()).text_color(rgb(theme().red)));
            } else if matches!(state, Updates::Current) {
                card = card.child(t!(
                    "У вас последняя версия.",
                    "You’re on the latest version."
                ));
            }
            actions = actions.child(button(
                cx,
                "check-update",
                t!("Проверить", "Check for updates"),
                true,
                Action::CheckUpdates,
            ));
        }
    }
    let available = matches!(state, Updates::Available(_));
    if !matches!(state, Updates::Installing(_)) {
        actions = actions.child(button(
            cx,
            "close-update",
            if available {
                t!("Позже", "Later")
            } else {
                t!("Закрыть", "Close")
            },
            false,
            Action::CloseUpdates,
        ));
    }
    modal(
        "release-dialog",
        card.child(actions),
        if available { 610. } else { 420. },
    )
}

fn update_progress(active: &ActiveUpdate, stage: Stage, received: u64, cx: &Context<Hub>) -> Div {
    let total = active.total;
    let caption = match stage {
        Stage::Downloading => t!("Загрузка обновления…", "Downloading update…"),
        Stage::Canceling => t!("Отмена загрузки…", "Canceling download…"),
        Stage::Verifying => t!("Проверка обновления…", "Verifying update…"),
        Stage::Saving => t!("Сохранение файла…", "Saving file…"),
        Stage::Installing => t!("Установка обновления…", "Installing update…"),
        Stage::Restarting => t!("Подготовка к перезапуску…", "Preparing to restart…"),
    };
    let caption = div()
        .text_sm()
        .font_weight(FontWeight::MEDIUM)
        .child(caption);
    let caption = if cx.reduce_motion() {
        caption.into_any_element()
    } else {
        caption
            .with_animation(
                ("update-stage", stage as usize),
                transition(160),
                |label, t| label.opacity(0.65 + 0.35 * t),
            )
            .into_any_element()
    };
    let percent = received * 100 / total;
    let downloaded = received as f64 / 1_048_576.;
    let size = total as f64 / 1_048_576.;
    column()
        .gap_2()
        .child(
            row().child(caption).child(space()).child(
                div()
                    .text_sm()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(format!("{percent}%")),
            ),
        )
        .child(
            div()
                .w_full()
                .h(px(8.))
                .rounded_full()
                .overflow_hidden()
                .bg(rgb(theme().button))
                .child(
                    div()
                        .h_full()
                        .w(gpui::relative(received as f32 / total as f32))
                        .rounded_full()
                        .bg(rgb(accent())),
                ),
        )
        .child(
            row()
                .child(note(tf!(
                    "{downloaded:.1} из {size:.1} МБ",
                    "{downloaded:.1} of {size:.1} MiB"
                )))
                .child(space())
                .when_some(
                    active.speed.filter(|_| stage == Stage::Downloading),
                    |row, speed| {
                        let speed = speed / 1_048_576.;
                        row.child(note(tf!("{speed:.2} МБ/с", "{speed:.2} MiB/s")))
                    },
                ),
        )
}
