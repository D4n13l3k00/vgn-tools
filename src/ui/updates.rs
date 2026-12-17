use super::*;
use crate::desktop::update::{self, Update};
use std::time::{Duration, Instant};

#[derive(Clone, Copy, PartialEq)]
pub(super) enum UpdateDialog {
    Closed,
    Open,
    Closing(Instant),
}

impl UpdateDialog {
    pub fn close(&mut self) {
        if *self == Self::Open {
            *self = Self::Closing(Instant::now());
        }
    }

    pub fn exit_progress(&mut self, window: &mut Window, cx: &Context<Hub>) -> f32 {
        let Self::Closing(started) = self else {
            return 0.;
        };
        let t = started.elapsed().as_secs_f32() / 0.18;
        if t >= 1. || cx.reduce_motion() {
            *self = Self::Closed;
            return 1.;
        }
        window.request_animation_frame();
        t * t * (3. - 2. * t)
    }
}

#[derive(Default)]
pub(super) enum Updates {
    #[default]
    Idle,
    Checking,
    Current,
    Available(Update),
    Installing,
    Saved(PathBuf),
    InstallFailed(Update, String),
    Failed(String),
}

impl Hub {
    pub(super) fn schedule_updates(&mut self, cx: &mut Context<Self>) {
        if update::REPO.is_none() {
            return;
        }
        if self.settings.auto_update {
            self.check_updates(cx);
        }
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_secs(86400))
                    .await;
                if this
                    .update(cx, |hub, cx| {
                        if hub.settings.auto_update && hub.update_dialog == UpdateDialog::Closed {
                            hub.check_updates(cx);
                        }
                    })
                    .is_err()
                {
                    break;
                }
            }
        })
        .detach();
    }

    pub(super) fn check_updates(&mut self, cx: &mut Context<Self>) {
        if !matches!(
            self.updates,
            Updates::Idle | Updates::Current | Updates::Failed(_) | Updates::Saved(_)
        ) {
            return;
        }
        self.updates = Updates::Checking;
        let task = cx.background_executor().spawn(async { update::check() });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |hub, cx| {
                hub.updates = match result {
                    Ok(Some(update)) => Updates::Available(update),
                    Ok(None) => Updates::Current,
                    Err(e) => Updates::Failed(e.to_string()),
                };
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn save_update(&mut self, cx: &mut Context<Self>) {
        let (Updates::Available(update) | Updates::InstallFailed(update, _)) = &self.updates else {
            return;
        };
        let Some(dirs) = directories::UserDirs::new() else {
            return;
        };
        let picker = cx.prompt_for_new_path(
            dirs.download_dir().unwrap_or(dirs.home_dir()),
            Some(&update.name),
        );
        cx.spawn(async move |this, cx| {
            let path = picker.await;
            let _ = this.update(cx, |hub, cx| {
                match path {
                    Ok(Ok(Some(path))) => hub.install_update(Some(path), cx),
                    Ok(Ok(None)) => return,
                    _ => {
                        hub.updates = Updates::Failed(
                            t!(
                                "Не удалось открыть окно сохранения",
                                "Could not open the save dialog"
                            )
                            .into(),
                        )
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn install_update(&mut self, destination: Option<PathBuf>, cx: &mut Context<Self>) {
        let (Updates::Available(update) | Updates::InstallFailed(update, _)) = &self.updates else {
            return;
        };
        let update = update.clone();
        self.updates = Updates::Installing;
        let task = cx.background_executor().spawn(async move {
            let result = match destination {
                Some(path) => update::save_as(&update, path),
                None => update::install(&update),
            };
            (update, result)
        });
        cx.spawn(async move |this, cx| {
            let (update, result) = task.await;
            let _ = this.update(cx, |hub, cx| {
                hub.updates = match result {
                    Ok(update::Outcome::Restart) => {
                        cx.quit();
                        return;
                    }
                    Ok(update::Outcome::Saved(path)) => Updates::Saved(path),
                    Err(e) => Updates::InstallFailed(update, e.to_string()),
                };
                hub.finish_quit(cx);
                cx.notify();
            });
        })
        .detach();
    }
}
