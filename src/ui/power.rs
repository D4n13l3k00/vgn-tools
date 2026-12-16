use super::*;
use crate::desktop::battery::{self, Monitor, Preferences};
use std::time::Duration;

pub(super) struct Power {
    pub prefs: Preferences,
    pub input: u8,
    monitor: Monitor,
    target: Option<Device>,
    pub warning: Option<String>,
}

impl Power {
    pub fn load() -> Self {
        let (prefs, warning) = match Preferences::load() {
            Ok(prefs) => (prefs, None),
            Err(e) => (
                Preferences::default(),
                Some(tf!(
                    "Не удалось прочитать настройки заряда: {e}",
                    "Could not read battery settings: {e}"
                )),
            ),
        };
        Self {
            prefs,
            warning,
            input: 15,
            monitor: Monitor::default(),
            target: None,
        }
    }
}

impl Hub {
    pub(super) fn waiting_for_mouse(&self) -> bool {
        self.state
            .as_ref()
            .is_some_and(|s| s.pair && s.settings.is_empty())
    }

    pub(super) fn schedule_power(cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            let mut delay = 2;
            loop {
                cx.background_executor()
                    .timer(Duration::from_secs(delay))
                    .await;
                let quick = delay == 2;
                delay = 30;
                let Ok(job) = this.update(cx, |hub, cx| {
                    if hub.waiting_for_mouse() && cx.active_window().is_some() {
                        delay = 2;
                    }
                    if hub.busy {
                        return None;
                    }
                    if hub.state.is_none() || hub.waiting_for_mouse() {
                        if !hub.recorder.active {
                            hub.scan(cx);
                        }
                        return None;
                    }
                    if quick {
                        return None;
                    }
                    Some((hub.devices[hub.selected].clone(), hub.io.clone()))
                }) else {
                    break;
                };
                let Some((device, io)) = job else { continue };
                let (device, sample) = cx
                    .background_executor()
                    .spawn(async move {
                        let _guard = io.lock().unwrap();
                        let sample = device.open().map(|link| link.power());
                        (device, sample)
                    })
                    .await;
                let _ = this.update(cx, |hub, cx| {
                    if hub.busy || hub.devices.get(hub.selected) != Some(&device) {
                        return;
                    }
                    let Ok(sample) = sample else {
                        if !hub.recorder.active && hub.edit.is_none() && hub.pending.is_empty() {
                            hub.scan(cx);
                        } else if let Some(state) = &mut hub.state {
                            state.battery = None;
                            state.charging = false;
                            hub.show_power(cx);
                            cx.notify();
                        }
                        return;
                    };
                    let Some(state) = &mut hub.state else { return };
                    let (level, charging) = sample.unwrap_or((None, false));
                    if (state.battery, state.charging) != (level, charging) {
                        state.battery = level;
                        state.charging = charging;
                        hub.show_power(cx);
                        cx.notify();
                    }
                });
            }
        })
        .detach();
    }

    pub(super) fn show_power(&mut self, cx: &mut Context<Self>) {
        self.ensure_page();
        let device = self.devices.get(self.selected);
        if self.power.target.as_ref() != device {
            self.power.monitor = Monitor::default();
            self.power.target = device.cloned();
        }
        let state = self.state.as_ref();
        let model = state
            .map(|s| s.model.as_str())
            .filter(|s| !s.is_empty())
            .or_else(|| device.map(|d| d.product.name))
            .unwrap_or("VGN Tools");
        let model = model_label(model);
        let level = state.and_then(|s| s.battery);
        let charging = state.is_some_and(|s| s.charging);
        if let Ok(tray) = &self.tray
            && let Err(e) = tray.update(model, level, charging, &self.power.prefs)
        {
            self.power.warning = Some(tf!(
                "Не удалось обновить значок: {e}",
                "Could not update the tray icon: {e}"
            ));
        }
        if self
            .power
            .monitor
            .observe(&self.power.prefs, level, charging)
            && let Some(n) = level
        {
            Self::send_alert(Some((model.to_owned(), n)), cx);
        }
    }

    pub(super) fn send_alert(alert: Option<(String, u8)>, cx: &mut Context<Self>) {
        let task = cx.background_executor().spawn(async move {
            match alert {
                Some((model, level)) => battery::notify(&model, level),
                None => battery::notify_test(),
            }
        });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |hub, cx| {
                hub.power.warning = result.err().map(|e| format!("{e:#}"));
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn configure_power(&mut self, action: Action, cx: &mut Context<Self>) -> Result<()> {
        let mut prefs = self.power.prefs.clone();
        match action {
            Action::Percentage => prefs.percentage = !prefs.percentage,
            Action::Alerts => prefs.notifications = !prefs.notifications,
            Action::AddThreshold => ensure!(
                prefs.thresholds.insert(self.power.input),
                t!("Такой порог уже есть", "That threshold already exists")
            ),
            Action::DropThreshold(n) => {
                prefs.thresholds.remove(&n);
            }
            _ => unreachable!(),
        }
        prefs.save()?;
        self.power.prefs = prefs;
        self.power.warning = None;
        self.show_power(cx);
        Ok(())
    }
}
