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
    Available(AvailableUpdate),
    Installing(ActiveUpdate),
    Saved(PathBuf),
    Failed(String),
}

pub(super) struct AvailableUpdate {
    pub update: Update,
    pub notice: Option<UpdateNotice>,
    pub choosing_path: bool,
}

pub(super) enum UpdateNotice {
    Canceled,
    Failed { message: String, saving: bool },
}

pub(super) struct ActiveUpdate {
    pub control: update::Control,
    pub total: u64,
    pub started: Instant,
}

impl AvailableUpdate {
    fn new(update: Update, notice: Option<UpdateNotice>) -> Self {
        Self {
            update,
            notice,
            choosing_path: false,
        }
    }

    fn save_failed(&mut self, message: &str) {
        self.notice = Some(UpdateNotice::Failed {
            message: message.into(),
            saving: true,
        });
    }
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
                    Ok(Some(update)) => Updates::Available(AvailableUpdate::new(update, None)),
                    Ok(None) => Updates::Current,
                    Err(e) => Updates::Failed(e.to_string()),
                };
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn save_update(&mut self, cx: &mut Context<Self>) {
        let Updates::Available(available) = &mut self.updates else {
            return;
        };
        if self.busy || available.choosing_path {
            return;
        }
        let Some(dirs) = directories::UserDirs::new() else {
            available.save_failed(t!(
                "Не удалось найти папку для сохранения",
                "Could not find a folder for the download"
            ));
            cx.notify();
            return;
        };
        let picker = cx.prompt_for_new_path(
            dirs.download_dir().unwrap_or(dirs.home_dir()),
            Some(&available.update.name),
        );
        available.choosing_path = true;
        cx.spawn(async move |this, cx| {
            let path = picker.await;
            let _ = this.update(cx, |hub, cx| {
                let Updates::Available(available) = &mut hub.updates else {
                    return;
                };
                available.choosing_path = false;
                match path {
                    Ok(Ok(Some(path)))
                        if hub.exit == Exit::Running && hub.update_dialog == UpdateDialog::Open =>
                    {
                        hub.install_update(Some(path), cx);
                    }
                    Ok(Ok(_)) => {}
                    _ => available.save_failed(t!(
                        "Не удалось открыть окно сохранения",
                        "Could not open the save dialog"
                    )),
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn install_update(&mut self, destination: Option<PathBuf>, cx: &mut Context<Self>) {
        let Updates::Available(available) = &self.updates else {
            return;
        };
        if self.busy || available.choosing_path {
            return;
        }
        let update = available.update.clone();
        let saving = destination.is_some();
        let (transfer, control, changes) = update::Transfer::new();
        self.updates = Updates::Installing(ActiveUpdate {
            control,
            total: update.size,
            started: Instant::now(),
        });
        cx.notify();
        let task = cx.background_executor().spawn(async move {
            let result = match destination {
                Some(path) => update::save_as(&update, path, &transfer),
                None => update::install(&update, &transfer),
            };
            drop(transfer);
            (update, result)
        });
        cx.spawn(async move |this, cx| {
            while changes.recv().await.is_ok() {
                if this.update(cx, |_, cx| cx.notify()).is_err() {
                    return;
                }
            }
            let (update, result) = task.await;
            let _ = this.update(cx, |hub, cx| {
                let canceled = matches!(
                    &hub.updates,
                    Updates::Installing(active)
                        if active.control.progress().stage == update::Stage::Canceling
                );
                hub.updates = match result {
                    Ok(update::Outcome::Restart) => {
                        cx.quit();
                        return;
                    }
                    Ok(update::Outcome::Saved(path)) => Updates::Saved(path),
                    Err(_) if canceled => Updates::Available(AvailableUpdate::new(
                        update,
                        Some(UpdateNotice::Canceled),
                    )),
                    Err(e) => Updates::Available(AvailableUpdate::new(
                        update,
                        Some(UpdateNotice::Failed {
                            message: format!("{e:#}"),
                            saving,
                        }),
                    )),
                };
                hub.finish_quit(cx);
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn cancel_update(&mut self, cx: &mut Context<Self>) {
        if let Updates::Installing(active) = &self.updates {
            active.control.cancel();
            cx.notify();
        }
    }
}
