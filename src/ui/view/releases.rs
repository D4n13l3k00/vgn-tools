mod markdown;
use super::*;
use crate::desktop::update::{Channel, REPO, VERSION, channel};

pub(super) fn badge(state: &Updates, cx: &Context<Hub>) -> Div {
    let version = format!("v{VERSION}");
    if REPO.is_none() {
        return note(version);
    }
    let caption = match state {
        Updates::Available(u) | Updates::InstallFailed(u, _) => {
            tf!("Доступна v{}", "v{} available", u.version)
        }
        Updates::Installing => t!("Установка…", "Installing…").into(),
        _ => version,
    };
    row().child(
        button(
            cx,
            "updates",
            caption,
            matches!(state, Updates::Available(_)),
            Action::ShowUpdates,
        )
        .py_1()
        .rounded_full(),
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
        Updates::Available(update) | Updates::InstallFailed(update, _) => {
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
            if let Updates::InstallFailed(_, message) = state {
                card = card.child(note(message.clone()).text_color(rgb(RED)));
            }
            if cfg!(unix) && channel() != Channel::Portable {
                card = card.child(note(t!(
                    "Менеджер пакетов запросит права администратора.",
                    "The package manager will ask for administrator permissions."
                )));
            }
            actions = actions.child(button(
                cx,
                "save-update",
                t!("Сохранить как…", "Save as…"),
                false,
                Action::SaveUpdate,
            ));
            actions = actions.child(button(
                cx,
                "install-update",
                t!("Обновить и перезапустить", "Update and restart"),
                true,
                Action::InstallUpdate,
            ));
        }
        Updates::Installing => {
            card = card.child(t!(
                "Загрузка и проверка обновления…",
                "Downloading and verifying the update…"
            ))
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
                card = card.child(note(message.clone()).text_color(rgb(RED)));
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
    let available = matches!(state, Updates::Available(_) | Updates::InstallFailed(_, _));
    if !matches!(state, Updates::Installing) {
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
