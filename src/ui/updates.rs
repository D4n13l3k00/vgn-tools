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
    pub speed: Option<f64>,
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

struct SpeedSample {
    at: Instant,
    received: u64,
}

impl SpeedSample {
    fn measure(&mut self, now: Instant, received: u64) -> f64 {
        let bytes = received - self.received;
        let seconds = now.duration_since(self.at).as_secs_f64();
        *self = Self { at: now, received };
        bytes as f64 / seconds
    }
}

#[test]
fn download_speed_tracks_stalls_and_recovery() {
    let start = Instant::now();
    let mut sample = SpeedSample {
        at: start,
        received: 0,
    };
    assert_eq!(
        sample.measure(start + Duration::from_millis(500), 1024),
        2048.
    );
    assert_eq!(sample.measure(start + Duration::from_secs(1), 1024), 0.);
    assert_eq!(sample.measure(start + Duration::from_secs(3), 2024), 500.);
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
        if matches!(
            self.updates,
            Updates::Checking
                | Updates::Installing(_)
                | Updates::Available(AvailableUpdate {
                    choosing_path: true,
                    ..
                })
        ) {
            return;
        }
        let previous = std::mem::replace(&mut self.updates, Updates::Checking);
        cx.notify();
        let task = cx.background_executor().spawn(async { update::check() });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |hub, cx| {
                hub.updates = match (result, previous) {
                    (Ok(Some(update)), Updates::Available(mut old))
                        if old.update.version == update.version =>
                    {
                        old.update = update;
                        Updates::Available(old)
                    }
                    (Ok(Some(update)), _) => Updates::Available(AvailableUpdate::new(update, None)),
                    (Ok(None), _) => Updates::Current,
                    // A temporary network error shouldn't discard an offered release.
                    (Err(_), old @ Updates::Available(_)) => old,
                    (Err(e), _) => Updates::Failed(e.to_string()),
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
            speed: None,
        });
        cx.notify();
        // A stalled connection produces no progress events, so sample independently.
        let mut sample = SpeedSample {
            at: Instant::now(),
            received: 0,
        };
        let speed_timer = cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(500))
                    .await;
                let keep = this.update(cx, |hub, cx| {
                    let Updates::Installing(active) = &mut hub.updates else {
                        return false;
                    };
                    let progress = active.control.progress();
                    if progress.stage != update::Stage::Downloading {
                        return false;
                    }
                    let speed = sample.measure(Instant::now(), progress.received);
                    if active.speed.replace(speed) != Some(speed) {
                        cx.notify();
                    }
                    true
                });
                if !matches!(keep, Ok(true)) {
                    break;
                }
            }
        });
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
            drop(speed_timer);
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
