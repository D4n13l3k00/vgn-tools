use super::history::{History, MAX_GAP};
use super::*;
use crate::core::watch::{Command, Update, Watch};
use crate::desktop::battery::{self, FullMonitor, Monitor, Preferences};
use std::time::{Duration, Instant};

pub(super) struct Power {
    pub prefs: Preferences,
    pub input: u8,
    pub history: History,
    pub history_days: u8,
    full_monitor: FullMonitor,
    full_alert: bool,
    monitor: Monitor,
    gauge: Option<crate::core::charge::Gauge>,
    gauge_at: Option<Instant>,
    pub shown: Option<u8>,
    pub has_battery: bool,
    target: Option<Device>,
    pub watch: Option<gpui::Task<()>>,
    tracking: Option<(std::sync::mpsc::Sender<Command>, bool)>,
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
            history: History::load(),
            history_days: 1,
            full_monitor: FullMonitor::default(),
            full_alert: false,
            monitor: Monitor::at_startup(),
            gauge: None,
            gauge_at: None,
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
        self.history.disconnect();
    }

    pub fn track_dpi(&mut self, visible: bool) {
        if let Some((sender, enabled)) = &mut self.tracking
            && visible != *enabled
        {
            let _ = sender.send(Command::TrackDpi(visible));
            *enabled = visible;
        }
    }
}

impl Drop for Power {
    fn drop(&mut self) {
        let _ = self.history.flush();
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
                    self.power.prefs.recalculate,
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
                                if hub.settings.dpi_accent {
                                    hub.show_power(cx);
                                }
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
                                let old_mv = state.millivolts;
                                let mv = mv.or_else(|| old_mv.filter(|_| level.is_some()));
                                state.millivolts = mv;
                                state.battery = level;
                                state.charging = charging;
                                let history_changed = hub.sample_power(level, charging, mv);
                                if old != (hub.power.shown, charging) || hub.power.full_alert {
                                    hub.show_power(cx);
                                    cx.notify();
                                } else if hub.page == Page::Battery
                                    && (history_changed || old_mv != mv)
                                {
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

    fn sample_power(&mut self, level: Option<u8>, charging: bool, mv: Option<u16>) -> bool {
        let device = self.devices.get(self.selected);
        if self.power.target.as_ref() != device {
            if self.power.target.is_some() {
                self.power.monitor = Monitor::default();
            }
            self.power.full_monitor = FullMonitor::default();
            self.power.full_alert = false;
            self.power.target = device.cloned();
            self.power.history.select(device.map(Device::history_key));
            self.power.has_battery = self.power.history.has_data();
            self.power.gauge = None;
            self.power.gauge_at = None;
        }
        let level = level.filter(|&level| level <= 100);
        let now = Instant::now();
        self.power.has_battery |= level.is_some();
        let observation = self.power.history.observe(level, charging, now);
        if !observation.continuous {
            self.power.full_monitor.disconnect();
        }
        self.power.full_alert |=
            self.power
                .full_monitor
                .observe(level, charging, self.power.prefs.full_alert);
        self.update_meter(level, charging, mv, now);
        observation.changed | self.power.history.save_if_due(now)
    }

    fn update_meter(&mut self, level: Option<u8>, charging: bool, mv: Option<u16>, now: Instant) {
        self.power.shown = match (level, self.devices.get(self.selected)) {
            (Some(raw), Some(d))
                if self.power.prefs.recalculate
                    && matches!(d.product.family, "vgn-f1-pm" | "vgn-y2") =>
            {
                if self
                    .power
                    .gauge_at
                    .replace(now)
                    .is_some_and(|last| now.duration_since(last) > MAX_GAP)
                {
                    self.power.gauge = None;
                }
                Some(crate::core::charge::Gauge::sample(
                    &mut self.power.gauge,
                    raw,
                    mv,
                    charging,
                    now,
                ))
            }
            _ => {
                self.power.gauge = None;
                self.power.gauge_at = None;
                level
            }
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
        self.sync_accent(cx);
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
        if std::mem::take(&mut self.power.full_alert) {
            let model = model.to_owned();
            Self::send_notification(cx, move || battery::notify_full(&model));
        }
    }

    pub(super) fn send_alert(alert: Option<(String, u8)>, cx: &mut Context<Self>) {
        Self::send_notification(cx, move || match alert {
            Some((model, level)) => battery::notify(&model, level),
            None => battery::notify_test(),
        });
    }

    fn send_notification(
        cx: &mut Context<Self>,
        send: impl FnOnce() -> Result<()> + Send + 'static,
    ) {
        let task = cx.background_executor().spawn(async move { send() });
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
        if let Action::HistoryDays(days) = action {
            self.power.history_days = days;
            return Ok(());
        }
        let mut prefs = self.power.prefs.clone();
        match action {
            Action::Percentage => prefs.percentage = !prefs.percentage,
            Action::Recalculate => prefs.recalculate = !prefs.recalculate,
            Action::Alerts => prefs.notifications = !prefs.notifications,
            Action::FullAlert => prefs.full_alert = !prefs.full_alert,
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
            if let Some((sender, _)) = &self.power.tracking {
                let _ = sender.send(Command::Recalculate(self.power.prefs.recalculate));
            }
            let state = self.state.as_ref();
            self.update_meter(
                state.and_then(|s| s.battery),
                state.is_some_and(|s| s.charging),
                state.and_then(|s| s.millivolts),
                Instant::now(),
            );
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
