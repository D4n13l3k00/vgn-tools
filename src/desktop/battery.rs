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
    pub recalculate: bool,
    pub thresholds: BTreeSet<u8>,
}

impl Default for Preferences {
    fn default() -> Self {
        Self {
            percentage: true,
            notifications: true,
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

pub fn notify_test() -> Result<()> {
    show_notification(
        t!(
            "VGN Tools · проверка уведомлений",
            "VGN Tools · Test notification"
        ),
        t!(
            "Здесь появится предупреждение о низком заряде мыши.",
            "Low battery warnings for your mouse will appear here."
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
}
