use crate::core::{device::Device, model::*};
use anyhow::{Context, Result, ensure};
use directories::ProjectDirs;
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, fs, path::PathBuf};

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Profile {
    family: String,
    model: String,
    settings: BTreeMap<String, i32>,
    buttons: Vec<Binding>,
}

impl Profile {
    pub fn capture(device: &Device, state: &State) -> Self {
        let settings = state
            .settings
            .iter()
            .filter(|s| s.key != Key::Profile)
            .map(|s| (format!("{:?}", s.key), s.value))
            .collect();
        Self {
            family: device.product.family.into(),
            model: if state.model.is_empty() {
                device.product.name.into()
            } else {
                state.model.clone()
            },
            settings,
            buttons: state.buttons.clone(),
        }
    }

    pub fn changes(&self, device: &Device, state: &State) -> Result<Vec<Change>> {
        let current = Self::capture(device, state);
        ensure!(
            self.family == current.family && self.model == current.model,
            t!(
                "Профиль от другой модели",
                "This profile is for a different model"
            )
        );
        ensure!(
            self.buttons.len() == state.buttons.len(),
            t!(
                "Не совпадает число кнопок",
                "The button count does not match"
            )
        );
        let mut changes = Vec::new();
        for (name, value) in &self.settings {
            if current.settings.get(name) == Some(value) {
                continue;
            }
            // Version 0.1.0 exported unused JM registers along with actual settings.
            if matches!(device.product.family, "vgn-y2" | "vgn-f1-pm")
                && matches!(
                    name.as_str(),
                    "Extra(\"Время режима производительности (код)\")"
                        | "Extra(\"Замедление по оси X\")"
                        | "Extra(\"Замедление по оси Y\")"
                        | "Extra(\"Подсветка мыши\")"
                        | "Extra(\"Отключение подсветки при движении\")"
                        | "Extra(\"Цвет подсветки мыши\")"
                        | "Extra(\"Режим подсветки мыши\")"
                        | "Extra(\"Скорость подсветки мыши\")"
                        | "Extra(\"Яркость подсветки мыши\")"
                )
            {
                continue;
            }
            let setting = state
                .settings
                .iter()
                .find(|s| s.key != Key::Profile && format!("{:?}", s.key) == *name)
                .with_context(|| {
                    tf!(
                        "Недоступная настройка: {name}",
                        "Unavailable setting: {name}"
                    )
                })?;
            changes.push(Change::Set(setting.key, *value));
        }
        for (i, binding) in self.buttons.iter().enumerate() {
            if binding != &state.buttons[i] && !matches!(binding, Binding::Unknown(_)) {
                changes.push(Change::Bind(i, binding.clone()));
            }
        }
        changes.sort_by_key(|change| match change {
            Change::Set(Key::DpiCount, _) => 0,
            Change::Set(Key::ActiveDpi, _) => 2,
            _ => 1,
        });
        for change in &changes {
            state.validate(change)?;
        }
        Ok(changes)
    }
}

pub fn directory() -> Result<PathBuf> {
    static DATA: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();
    if let Some(dir) = DATA.get() {
        return Ok(dir.clone());
    }
    let dir = data_directory(std::env::current_exe()?.with_file_name("data"))?;
    Ok(DATA.get_or_init(|| dir).clone())
}

fn data_directory(local: PathBuf) -> Result<PathBuf> {
    match fs::metadata(&local) {
        Ok(meta) if meta.is_dir() => return Ok(local),
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e.into()),
        _ => {}
    }
    Ok(ProjectDirs::from("", "", "vgn-tools")
        .context(t!("Нет каталога данных", "No data directory found"))?
        .data_dir()
        .to_owned())
}

pub fn save<T: Serialize>(group: &str, data: &T) -> Result<String> {
    let folder = directory()?.join(group);
    fs::create_dir_all(&folder)?;
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)?
        .as_millis();
    let path = folder.join(format!("{stamp}.json"));
    let file = fs::File::create_new(&path)?;
    serde_json::to_writer_pretty(file, data)?;
    Ok(path.display().to_string())
}

pub fn files(group: &str) -> Result<Vec<PathBuf>> {
    let folder = directory()?.join(group);
    if !folder.try_exists()? {
        return Ok(vec![]);
    }
    let mut list = Vec::new();
    for entry in fs::read_dir(folder)? {
        let path = entry?.path();
        if path.extension().is_some_and(|s| s == "json") {
            list.push(path);
        }
    }
    list.sort_unstable_by(|a, b| b.cmp(a));
    Ok(list)
}

#[test]
fn only_an_existing_data_folder_enables_portable_storage() -> Result<()> {
    let root = tempfile::tempdir()?;
    let local = root.path().join("data");
    let user = data_directory(local.clone())?;
    assert_ne!(user, local);
    assert!(!local.exists());
    fs::write(&local, "")?;
    assert_eq!(data_directory(local.clone())?, user);
    fs::remove_file(&local)?;
    fs::create_dir(&local)?;
    assert_eq!(data_directory(local.clone())?, local);
    Ok(())
}
