use anyhow::{Context, Result};
use directories::ProjectDirs;
use std::{fs, os::windows::ffi::OsStrExt, sync::Mutex};
use windows_registry::{CURRENT_USER, Type};

pub(super) const APP_ID: &str = "VGNLab.VGNTools";
const LOGO: &[u8] = include_bytes!("../../../assets/vgn.png");
static REGISTERED: Mutex<bool> = Mutex::new(false);

pub(super) fn register() -> Result<()> {
    let mut registered = REGISTERED.lock().expect(t!(
        "Блокировка регистрации уведомлений",
        "toast registration lock"
    ));
    if *registered {
        return Ok(());
    }

    let dirs = ProjectDirs::from("", "", "vgn-tools")
        .context(t!("Нет каталога данных", "No data directory found"))?;
    let dir = dirs.data_local_dir();
    let icon = dir.join("notification-logo.png");
    if !fs::read(&icon).is_ok_and(|bytes| bytes == LOGO) {
        fs::create_dir_all(dir)?;
        // Replace the file without truncating the logo while the shell may be reading it.
        let tmp = icon.with_extension(format!("{}.tmp", std::process::id()));
        let result = fs::write(&tmp, LOGO).and_then(|()| fs::rename(&tmp, &icon));
        if result.is_err() {
            let _ = fs::remove_file(tmp);
        }
        result.context(t!(
            "Не удалось сохранить логотип для уведомлений",
            "Could not save the notification icon"
        ))?;
    }

    let key = CURRENT_USER.create(format!(r"Software\Classes\AppUserModelId\{APP_ID}"))?;
    let path: Vec<u8> = icon
        .as_os_str()
        .encode_wide()
        .chain([0])
        .flat_map(u16::to_le_bytes)
        .collect();
    key.set_bytes("IconUri", Type::String, &path)?;
    key.set_string("DisplayName", super::APP_NAME)?;
    *registered = true;
    Ok(())
}
