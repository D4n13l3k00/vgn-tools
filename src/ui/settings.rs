use super::*;
use crate::desktop::startup;
use serde::{Deserialize, Serialize};
use std::{cell::Cell, fs, path::Path};

pub(super) const APP_ACCENT: Key = Key::Extra("Акцентный цвет");
pub(super) const DPI_LIMIT: Key = Key::Extra("Максимальный DPI");
pub(super) const DPI_STEP: Key = Key::Extra("Шаг ограничения DPI");
pub(super) const DEFAULT_LIMIT: i32 = 3200;
pub(super) const DEFAULT_STEP: i32 = 50;
pub(super) const DEFAULT_ACCENT: u32 = 0xc0df16;

// GPUI runs all views, including animation callbacks, on the application thread.
thread_local! {
    static ACCENT: Cell<u32> = const { Cell::new(DEFAULT_ACCENT) };
}

pub(super) fn accent() -> u32 {
    ACCENT.get()
}

pub(super) fn mix(a: u32, b: u32, amount: u32) -> u32 {
    color::interpolate(a, b, amount, 100)
}

fn readable(color: u32) -> u32 {
    // Keep dark custom colors legible as text and as backgrounds for black labels.
    let brightness = ((color >> 16) * 299 + (color >> 8 & 255) * 587 + (color & 255) * 114) / 1000;
    if brightness >= 145 {
        color
    } else {
        mix(
            color,
            0xffffff,
            ((145 - brightness) * 100).div_ceil(255 - brightness),
        )
    }
}

#[derive(Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(super) enum Theme {
    #[default]
    Dark,
    Light,
    System,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(default)]
pub(super) struct Settings {
    pub accent: u32,
    pub theme: Theme,
    pub scale: u8,
    pub animations: bool,
    pub dpi_accent: bool,
    pub limit_dpi: bool,
    pub dpi_limit: i32,
    pub dpi_step: i32,
    pub remember_window: bool,
    pub window: Option<geometry::Placement>,
    pub language: crate::i18n::Language,
    pub auto_update: bool,
    pub close_to_tray: bool,
    pub quick_panel: bool,
    pub quick_favorites: Vec<String>,
    pub osd: osd::Options,
    #[serde(skip)]
    pub startup: bool,
    #[serde(skip)]
    pub warning: Option<String>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            accent: DEFAULT_ACCENT,
            theme: Theme::Dark,
            scale: 100,
            animations: true,
            dpi_accent: false,
            limit_dpi: false,
            dpi_limit: DEFAULT_LIMIT,
            dpi_step: DEFAULT_STEP,
            remember_window: true,
            window: None,
            language: Default::default(),
            auto_update: true,
            close_to_tray: true,
            quick_panel: true,
            quick_favorites: view::quick::default_favorites(),
            osd: Default::default(),
            startup: false,
            warning: None,
        }
    }
}

impl Settings {
    pub fn dpi_limit_setting(&self) -> Setting {
        Setting::range(DPI_LIMIT, self.dpi_limit, 50, 50_000, 1)
    }

    pub fn local_setting(&self, key: Key) -> Option<Setting> {
        match key {
            DPI_LIMIT => Some(self.dpi_limit_setting()),
            DPI_STEP => Some(Setting::range(key, self.dpi_step, 1, 1000, 1)),
            _ => self.osd.setting(key),
        }
    }

    pub fn reset_value(key: Key) -> Option<i32> {
        match key {
            DPI_LIMIT => Some(DEFAULT_LIMIT),
            DPI_STEP => Some(DEFAULT_STEP),
            Key::Extra(_) => osd::Options::default().setting(key).map(|s| s.value),
            _ => None,
        }
    }

    fn read(dir: &Path) -> Result<Self> {
        let file = dir.join("settings.json");
        if !file.try_exists()? {
            return Ok(Self::default());
        }
        let value: Self = serde_json::from_slice(&fs::read(file)?)?;
        ensure!(
            value.accent <= 0xffffff,
            t!("Неверный цвет интерфейса", "Invalid accent color")
        );
        Ok(value)
    }

    pub fn load() -> Self {
        let settings = storage::directory()
            .and_then(|dir| Self::read(&dir))
            .unwrap_or_else(|err| Self {
                warning: Some(tf!(
                    "Не удалось прочитать настройки: {err}",
                    "Could not load preferences: {err}"
                )),
                ..Self::default()
            });
        ACCENT.set(readable(settings.accent));
        settings.language.apply();
        settings
    }

    fn save(&self, dir: &Path) -> Result<()> {
        fs::create_dir_all(dir)?;
        let temp = tempfile::NamedTempFile::new_in(dir)?;
        serde_json::to_writer_pretty(temp.as_file(), self)?;
        temp.persist(dir.join("settings.json"))?;
        Ok(())
    }

    pub(super) fn update(&mut self, change: impl FnOnce(&mut Self)) -> Result<()> {
        let mut next = self.clone();
        change(&mut next);
        next.save(&storage::directory()?).context(t!(
            "Не удалось сохранить настройки",
            "Could not save preferences"
        ))?;
        next.warning = None;
        *self = next;
        Ok(())
    }

    pub fn set_language(&mut self, language: crate::i18n::Language) -> Result<()> {
        self.update(|s| s.language = language)?;
        language.apply();
        Ok(())
    }

    pub fn set_accent(&mut self, color: u32) -> Result<()> {
        self.update(|s| s.accent = color)
    }

    pub fn set_quick_panel(&mut self, enabled: bool) -> Result<()> {
        self.update(|s| s.quick_panel = enabled)
    }

    pub fn change_osd(&mut self, change: osd::OptionChange) -> Result<()> {
        self.update(|s| s.osd.apply(change))
    }

    pub fn set_close_to_tray(&mut self, enabled: bool) -> Result<()> {
        if self.close_to_tray == enabled {
            return Ok(());
        }
        self.update(|s| s.close_to_tray = enabled)
    }

    pub fn toggle_updates(&mut self) -> Result<()> {
        self.update(|s| s.auto_update = !s.auto_update)
    }

    pub fn refresh_startup(&mut self) {
        match startup::enabled() {
            Ok(value) => self.startup = value,
            Err(err) => self.warning = Some(err.to_string()),
        }
    }

    pub fn toggle_startup(&mut self) -> Result<()> {
        startup::set(!self.startup).context(t!(
            "Не удалось изменить автозапуск",
            "Could not change startup settings"
        ))?;
        self.startup = !self.startup;
        Ok(())
    }
}

impl Hub {
    pub(super) fn dpi_color(&self) -> Option<u32> {
        let state = self.state.as_ref()?;
        let index = u8::try_from(state.setting(Key::ActiveDpi)?.value).ok()?;
        Some(state.setting(Key::Color(index))?.value as u32)
    }

    pub(super) fn sync_accent(&self, _: &Context<Self>) {
        let level = self.settings.dpi_accent.then(|| self.dpi_color()).flatten();
        ACCENT.set(readable(level.unwrap_or(self.settings.accent)));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn old_preferences_keep_the_full_dpi_range_until_enabled() -> Result<()> {
        let dir = tempfile::tempdir()?;
        fs::write(dir.path().join("settings.json"), r#"{"scale":110}"#)?;
        let mut prefs = Settings::read(dir.path())?;
        let axis = Setting::range(Key::DpiX(0), 800, 50, 42000, 50);
        assert_eq!(prefs.limits(&axis), (50, 42000));
        prefs.limit_dpi = true;
        assert_eq!(prefs.limits(&axis), (50, 3200));
        prefs.dpi_limit = 2400;
        prefs.save(dir.path())?;
        assert_eq!(Settings::read(dir.path())?.limits(&axis), (50, 2400));
        prefs.limit_dpi = false;
        prefs.save(dir.path())?;
        let saved = Settings::read(dir.path())?;
        assert_eq!(saved.limits(&axis), (50, 42000));
        assert_eq!(saved.dpi_limit, 2400);
        Ok(())
    }

    #[test]
    fn preferences_travel_with_portable_data_but_not_system_startup() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let prefs = Settings {
            accent: 0x003366,
            language: crate::i18n::Language::En,
            auto_update: false,
            close_to_tray: false,
            quick_panel: false,
            osd: osd::Options {
                monitor: "second".into(),
                ..Default::default()
            },
            startup: true,
            theme: Theme::Light,
            scale: 110,
            animations: false,
            dpi_accent: true,
            ..Settings::default()
        };
        prefs.save(dir.path())?;
        let saved = Settings::read(dir.path())?;
        assert_eq!(saved.accent, 0x003366);
        assert!(saved.theme == Theme::Light && saved.dpi_accent && !saved.animations);
        assert_eq!(saved.scale, 110);
        assert!(saved.language == crate::i18n::Language::En);
        assert!(!saved.quick_panel);
        assert!(!saved.auto_update && !saved.startup && !saved.close_to_tray);
        assert_eq!(saved.osd.monitor, "second");
        assert_ne!(readable(saved.accent), saved.accent);
        assert_eq!(readable(DEFAULT_ACCENT), DEFAULT_ACCENT);
        Ok(())
    }
}
