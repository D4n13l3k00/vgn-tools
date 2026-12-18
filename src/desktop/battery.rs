use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeSet, fs};

#[cfg(windows)]
mod windows;

const APP_NAME: &str = "VGN Tools";

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Preferences {
    pub percentage: bool,
    pub notifications: bool,
    pub full_alert: bool,
    pub recalculate: bool,
    pub thresholds: BTreeSet<u8>,
}

impl Default for Preferences {
    fn default() -> Self {
        Self {
            percentage: true,
            notifications: true,
            full_alert: false,
            recalculate: true,
            thresholds: [5, 10, 20].into(),
        }
    }
}

impl Preferences {
    pub fn load() -> Result<Self> {
        let file = crate::storage::directory()?.join("battery.json");
        if !file.try_exists()? {
            return Ok(Self::default());
        }
        let prefs: Self = serde_json::from_slice(&fs::read(file)?)?;
        prefs.validate()?;
        Ok(prefs)
    }
    fn validate(&self) -> Result<()> {
        ensure!(
            self.thresholds.iter().all(|v| (1..=99).contains(v)),
            t!(
                "Выберите порог от 1 до 99%.",
                "Choose a threshold from 1% to 99%."
            )
        );
        Ok(())
    }
    pub fn save(&self) -> Result<()> {
        self.validate()?;
        let dir = crate::storage::directory()?;
        fs::create_dir_all(&dir)?;
        let tmp = dir.join(format!("battery-{}.tmp", std::process::id()));
        fs::write(&tmp, serde_json::to_vec_pretty(self)?)?;
        fs::rename(tmp, dir.join("battery.json")).context(t!(
            "Не удалось сохранить пороги заряда",
            "Could not save battery thresholds"
        ))
    }
    pub fn low(&self, level: u8) -> bool {
        self.thresholds.last().is_some_and(|&t| level <= t)
    }
}

#[derive(Default)]
pub struct Monitor {
    previous: Option<u8>,
    warned: BTreeSet<u8>,
}

impl Monitor {
    pub fn at_startup() -> Self {
        // The first valid sample may already be below multiple thresholds.
        // Reconnecting or changing the gauge must not repeat this initial alert.
        Self {
            previous: Some(100),
            ..Self::default()
        }
    }

    // Missing samples aren't zero. Coalesce skipped thresholds into one notification.
    pub fn observe(&mut self, prefs: &Preferences, level: Option<u8>, charging: bool) -> bool {
        let Some(level) = level else { return false };
        let previous = self.previous.replace(level);
        self.warned
            .retain(|t| prefs.thresholds.contains(t) && level < t.saturating_add(2).min(100));
        if charging || !prefs.notifications {
            return false;
        }
        let Some(previous) = previous.filter(|&old| old > level) else {
            return false;
        };
        let mut crossed = false;
        for &threshold in prefs.thresholds.range(level..previous) {
            crossed |= self.warned.insert(threshold);
        }
        crossed
    }
}

#[derive(Default)]
pub struct FullMonitor {
    phase: FullPhase,
}

#[derive(Default)]
enum FullPhase {
    #[default]
    Idle,
    Charging,
    Full,
}

impl FullMonitor {
    pub fn disconnect(&mut self) {
        if matches!(self.phase, FullPhase::Charging) {
            self.phase = FullPhase::Idle;
        }
    }

    pub fn observe(&mut self, level: Option<u8>, charging: bool, enabled: bool) -> bool {
        let Some(level) = level else {
            self.disconnect();
            return false;
        };
        if matches!(self.phase, FullPhase::Charging) && level == 100 {
            self.phase = FullPhase::Full;
            return enabled;
        }
        // A little hysteresis keeps oscillation around 100% in the same charge.
        if !matches!(self.phase, FullPhase::Full) || level <= 97 {
            self.phase = if charging && level < 100 {
                FullPhase::Charging
            } else {
                FullPhase::Idle
            };
        }
        false
    }
}

pub fn notify(model: &str, level: u8) -> Result<()> {
    show_notification(
        &tf!(
            "{model} · осталось {level}%",
            "{model} · {level}% remaining"
        ),
        t!(
            "Подключите мышь к зарядке.",
            "Plug in your mouse to charge it."
        ),
    )
    .context(t!(
        "Не удалось отправить уведомление о заряде",
        "Could not send battery notification"
    ))
}

pub fn notify_full(model: &str) -> Result<()> {
    show_notification(
        &tf!("{model} · заряд 100%", "{model} · 100% charged"),
        t!(
            "Аккумулятор полностью заряжен.",
            "Your mouse is fully charged."
        ),
    )
    .context(t!(
        "Не удалось отправить уведомление о полной зарядке",
        "Could not send full charge notification"
    ))
}

pub fn notify_test() -> Result<()> {
    show_notification(
        t!(
            "VGN Tools · проверка уведомлений",
            "VGN Tools · Test notification"
        ),
        t!(
            "Здесь появятся уведомления о заряде мыши.",
            "Battery alerts for your mouse will appear here."
        ),
    )
    .context(t!(
        "Не удалось отправить уведомление",
        "Could not send notification"
    ))
}

fn show_notification(summary: &str, body: &str) -> Result<()> {
    let mut notification = notify_rust::Notification::new();
    notification.appname(APP_NAME).summary(summary).body(body);
    #[cfg(windows)]
    {
        windows::register().context(t!(
            "Не удалось зарегистрировать уведомления Windows",
            "Could not register Windows notifications"
        ))?;
        notification.app_id(windows::APP_ID);
    }
    notification.show()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn first_reading_after_launch_warns_once_even_if_initially_asleep() {
        let prefs = Preferences {
            thresholds: [5, 10, 20].into(),
            ..Default::default()
        };
        let mut monitor = Monitor::at_startup();
        assert!(!monitor.observe(&prefs, None, false));
        assert!(monitor.observe(&prefs, Some(8), false));
        assert!(!monitor.observe(&prefs, Some(8), false));
        assert!(monitor.observe(&prefs, Some(5), false));
        assert!(Monitor::at_startup().observe(&prefs, Some(20), false));
        assert!(!Monitor::at_startup().observe(&prefs, Some(21), false));
        assert!(!Monitor::at_startup().observe(&prefs, Some(8), true));
        let disabled = Preferences {
            notifications: false,
            ..prefs
        };
        assert!(!Monitor::at_startup().observe(&disabled, Some(8), false));
    }

    #[test]
    fn skips_duplicates_sleep_and_charge_and_rearms_after_recharge() {
        let p = Preferences {
            thresholds: [8, 17, 28].into(),
            ..Default::default()
        };
        let mut m = Monitor::default();
        let mut alerts = Vec::new();
        for (v, charging) in [
            (Some(40), false),
            (None, false),
            (Some(28), false),
            (Some(28), false),
            (Some(29), false),
            (Some(28), false),
            (Some(6), false),
            (Some(5), false),
            (Some(60), true),
            (Some(27), true),
            (Some(26), false),
            (Some(17), false),
        ] {
            if m.observe(&p, v, charging) {
                alerts.push(v.unwrap());
            }
        }
        assert_eq!(alerts, [28, 6, 17]);
    }
    #[test]
    fn disabled_and_removed_thresholds_do_not_alert() {
        let mut p = Preferences {
            notifications: false,
            thresholds: [1, 44, 99].into(),
            ..Default::default()
        };
        let mut m = Monitor::default();
        assert!(!m.observe(&p, Some(100), false));
        assert!(!m.observe(&p, Some(90), false));
        p.notifications = true;
        p.thresholds.remove(&44);
        let restored: Preferences =
            serde_json::from_slice(&serde_json::to_vec(&p).unwrap()).unwrap();
        assert!(!m.observe(&restored, Some(2), false));
        assert!(m.observe(&restored, Some(0), false));
        p.thresholds.insert(100);
        assert!(p.validate().is_err());
    }

    #[test]
    fn full_charge_needs_an_observed_charge_and_alerts_once() {
        let mut monitor = FullMonitor::default();
        assert!(!monitor.observe(Some(100), true, true));
        assert!(!monitor.observe(Some(85), true, true));
        assert!(monitor.observe(Some(100), false, true));
        assert!(!monitor.observe(Some(99), true, true));
        assert!(!monitor.observe(Some(100), true, true));
        assert!(!monitor.observe(Some(96), true, true));
        assert!(monitor.observe(Some(100), true, true));
    }

    #[test]
    fn no_full_alert_after_lost_connection_or_enabling_at_full_charge() {
        let mut monitor = FullMonitor::default();
        assert!(!monitor.observe(Some(98), true, true));
        assert!(!monitor.observe(None, false, true));
        assert!(!monitor.observe(Some(100), false, true));
        assert!(!monitor.observe(Some(95), true, false));
        assert!(!monitor.observe(Some(100), true, false));
        assert!(!monitor.observe(Some(100), true, true));
    }

    #[test]
    fn existing_settings_keep_full_charge_alerts_off_until_enabled() {
        let mut prefs: Preferences = serde_json::from_str("{\"thresholds\":[20]}").unwrap();
        assert!(!prefs.full_alert);
        prefs.full_alert = true;
        let restored: Preferences =
            serde_json::from_slice(&serde_json::to_vec(&prefs).unwrap()).unwrap();
        assert!(restored.full_alert);
    }
}
