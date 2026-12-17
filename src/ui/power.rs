use super::*;
use crate::core::watch::{Update, Watch};
use crate::desktop::battery::{self, Monitor, Preferences};
use std::time::Duration;

pub(super) struct Power {
    pub prefs: Preferences,
    pub input: u8,
    monitor: Monitor,
    gauge: Option<crate::core::charge::Gauge>,
    pub shown: Option<u8>,
    pub has_battery: bool,
    target: Option<Device>,
    pub watch: Option<gpui::Task<()>>,
    tracking: Option<(std::sync::mpsc::Sender<bool>, bool)>,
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
            gauge: None,
            shown: None,
            has_battery: false,
            target: None,
            watch: None,
            tracking: None,
        }
    }

    pub fn stop(&mut self) {
        self.tracking = None;
        self.watch = None;
    }

    pub fn track_dpi(&mut self, visible: bool) {
        if let Some((sender, enabled)) = &mut self.tracking
            && visible != *enabled
        {
            let _ = sender.send(visible);
            *enabled = visible;
        }
    }
}

impl Hub {
    pub(super) fn waiting_for_mouse(&self) -> bool {
        self.state
            .as_ref()
            .is_some_and(|s| s.pair && s.settings.is_empty())
    }

    pub(super) fn schedule_power(&mut self, cx: &mut Context<Self>) {
        let initial = self.state.as_ref().map(|s| (s.battery, s.charging));
        let updates = self
            .devices
            .get(self.selected)
            .filter(|device| initial.is_some() || device.product.receiver)
            .and_then(|device| {
                match Watch::start(
                    device.clone(),
                    self.io.clone(),
                    initial.unwrap_or((None, false)),
                ) {
                    Ok(watch) => {
                        self.power.tracking = Some((watch.tracking, false));
                        Some(watch.updates)
                    }
                    Err(error) => {
                        self.power.warning = Some(error.to_string());
                        None
                    }
                }
            });
        self.power.track_dpi(self.track_osd());
        self.power.watch = Some(cx.spawn(async move |this, cx| {
            let mut delay = Duration::from_secs(30);
            if let Some(updates) = updates {
                while let Ok(update) = updates.recv().await {
                    let Ok(reload) = this.update(cx, |hub, cx| match update {
                        Update::Dpi(level) => {
                            if hub
                                .state
                                .as_mut()
                                .is_some_and(|s| select_hardware_level(s, level))
                            {
                                hub.split_axes = false;
                                hub.show_osd(Key::ActiveDpi, false, cx);
                                if hub.gradient.is_none()
                                    && hub.edit.as_ref().is_some_and(|e| {
                                        matches!(e.key, Key::DpiX(_) | Key::DpiY(_) | Key::Color(_))
                                    })
                                {
                                    hub.edit = None;
                                    hub.drag = None;
                                }
                                cx.notify();
                            }
                            false
                        }
                        Update::Battery((level, charging), mv) => {
                            let reload =
                                level.is_some() && (hub.state.is_none() || hub.waiting_for_mouse());
                            if reload {
                                // Report the charge immediately. Reveal the mouse only once
                                // its model and controls are ready, not on the receiver card.
                                hub.sample_power(level, charging, mv);
                                hub.report_power(hub.power.shown, charging, cx);
                            } else if let Some(state) = &mut hub.state {
                                let old = (hub.power.shown, state.charging);
                                state.millivolts = mv;
                                state.battery = level;
                                state.charging = charging;
                                hub.sample_power(level, charging, mv);
                                if old != (hub.power.shown, charging) {
                                    hub.show_power(cx);
                                    cx.notify();
                                }
                            }
                            reload
                        }
                    }) else {
                        return;
                    };
                    if reload {
                        delay = Duration::ZERO;
                        break;
                    }
                }
                if !delay.is_zero() {
                    // Receiver unplugged. Don't churn scans on persistent HID errors.
                    delay = Duration::from_secs(2);
                    let _ = this.update(cx, |hub, cx| {
                        if let Some(state) = &mut hub.state {
                            state.battery = None;
                            state.charging = false;
                            state.millivolts = None;
                            hub.sample_power(None, false, None);
                            hub.show_power(cx);
                            cx.notify();
                        }
                    });
                }
            }
            loop {
                if !delay.is_zero() {
                    cx.background_executor().timer(delay).await;
                }
                let retry = this.update(cx, |hub, cx| {
                    if !hub.recorder.active && hub.edit.is_none() && hub.pending.is_empty() {
                        hub.scan(cx);
                    }
                    !hub.busy
                });
                if !matches!(retry, Ok(true)) {
                    return;
                }
                delay = Duration::from_millis(500);
            }
        }));
    }

    pub(super) fn sample_power(&mut self, level: Option<u8>, charging: bool, mv: Option<u16>) {
        let device = self.devices.get(self.selected);
        if self.power.target.as_ref() != device {
            self.power.monitor = Monitor::default();
            self.power.target = device.cloned();
            self.power.has_battery = false;
            self.power.gauge = None;
        }
        self.power.has_battery |= level.is_some();
        if level.is_none() || !self.power.prefs.recalculate {
            self.power.gauge = None;
        }
        self.power.shown = match (level, device) {
            (Some(raw), Some(d))
                if self.power.prefs.recalculate
                    && matches!(d.product.family, "vgn-f1-pm" | "vgn-y2") =>
            {
                Some(crate::core::charge::Gauge::sample(
                    &mut self.power.gauge,
                    raw,
                    mv,
                    charging,
                    std::time::Instant::now(),
                ))
            }
            _ => level,
        };
    }

    pub(super) fn refresh_sample(&mut self) {
        let s = self.state.as_ref();
        self.sample_power(
            s.and_then(|s| s.battery),
            s.is_some_and(|s| s.charging),
            s.and_then(|s| s.millivolts),
        );
    }

    pub(super) fn show_power(&mut self, cx: &mut Context<Self>) {
        self.ensure_page();
        let level = self.power.shown;
        let charging = self.state.as_ref().is_some_and(|s| s.charging);
        self.report_power(level, charging, cx);
    }

    fn report_power(&mut self, level: Option<u8>, charging: bool, cx: &mut Context<Self>) {
        let device = self.devices.get(self.selected);
        let state = self.state.as_ref();
        let model = state
            .map(|s| s.model.as_str())
            .filter(|s| !s.is_empty())
            .or_else(|| device.map(|d| d.product.name))
            .unwrap_or("VGN Tools");
        let model = model_label(model);
        if let Ok(tray) = &self.tray
            && let Err(e) = tray.update(
                model,
                level,
                charging,
                &self.power.prefs,
                settings::accent(),
            )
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
            Action::Recalculate => prefs.recalculate = !prefs.recalculate,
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
        let changed = self.power.prefs.recalculate != prefs.recalculate;
        self.power.prefs = prefs;
        if changed {
            self.power.monitor = Monitor::default();
            self.refresh_sample();
        }
        self.power.warning = None;
        self.show_power(cx);
        Ok(())
    }
}

fn select_hardware_level(state: &mut State, level: u8) -> bool {
    let value = i32::from(level);
    if state.setting(Key::DpiX(level)).is_none() {
        return false;
    }
    let Some(active) = state.settings.iter_mut().find(|s| s.key == Key::ActiveDpi) else {
        return false;
    };
    if active.value == value || !active.accepts(value) {
        return false;
    }
    active.value = value;
    true
}

#[test]
fn hardware_switch_skips_disabled_levels_and_preserves_values() {
    let mut state = State {
        settings: vec![
            Setting::range(Key::ActiveDpi, 0, 0, 1, 1),
            Setting::range(Key::DpiX(0), 400, 50, 42000, 50),
            Setting::range(Key::DpiX(1), 800, 50, 42000, 50),
            Setting::range(Key::DpiX(2), 1600, 50, 42000, 50),
        ],
        ..State::default()
    };
    assert!(select_hardware_level(&mut state, 1));
    assert!(!select_hardware_level(&mut state, 1));
    assert!(!select_hardware_level(&mut state, 2));
    assert_eq!(state.setting(Key::ActiveDpi).unwrap().value, 1);
    assert_eq!(state.setting(Key::DpiX(1)).unwrap().value, 800);
}
