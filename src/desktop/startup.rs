use anyhow::{Context, Result};
use std::{
    fs,
    path::{Path, PathBuf},
};

pub fn enabled() -> Result<bool> {
    Ok(entry()?.try_exists()?)
}

pub fn set(enabled: bool) -> Result<()> {
    let path = entry()?;
    if enabled {
        fs::create_dir_all(path.parent().unwrap())?;
        create(&path, &std::env::current_exe()?)
    } else {
        remove(&path)
    }
}

fn remove(path: &Path) -> Result<()> {
    match fs::remove_file(path) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        other => Ok(other?),
    }
}

#[cfg(windows)]
fn entry() -> Result<PathBuf> {
    use windows::Win32::{
        System::Com::CoTaskMemFree,
        UI::Shell::{FOLDERID_Startup, KF_FLAG_DEFAULT, SHGetKnownFolderPath},
    };
    // Use the same user shortcut as Inno Setup, including redirected Start menus.
    let folder = unsafe { SHGetKnownFolderPath(&FOLDERID_Startup, KF_FLAG_DEFAULT, None)? };
    let path = unsafe { folder.to_hstring() };
    unsafe { CoTaskMemFree(Some(folder.0.cast())) };
    Ok(PathBuf::from(path.to_os_string()).join("VGN Tools.lnk"))
}

#[cfg(windows)]
fn create(path: &Path, exe: &Path) -> Result<()> {
    use windows::{
        Win32::{
            System::Com::*,
            UI::Shell::{IShellLinkW, ShellLink},
        },
        core::{HSTRING, Interface, w},
    };
    // Keep COM initialization balanced even on a failed shortcut save.
    struct Apartment;
    impl Drop for Apartment {
        fn drop(&mut self) {
            unsafe { CoUninitialize() }
        }
    }
    let directory = exe
        .parent()
        .context(t!("Нет папки приложения", "Missing app directory"))?;
    unsafe {
        CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()?;
        let _apartment = Apartment;
        let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
        link.SetPath(&HSTRING::from(exe))?;
        link.SetWorkingDirectory(&HSTRING::from(directory))?;
        link.SetArguments(w!("--tray"))?;
        link.cast::<IPersistFile>()?
            .Save(&HSTRING::from(path), true)?;
    }
    Ok(())
}

#[cfg(target_os = "linux")]
fn entry() -> Result<PathBuf> {
    let dirs = directories::BaseDirs::new()
        .context(t!("Нет папки настроек", "Missing config directory"))?;
    Ok(dirs.config_dir().join("autostart/vgn-tools.desktop"))
}

#[cfg(target_os = "linux")]
fn create(path: &Path, exe: &Path) -> Result<()> {
    let exe = exe
        .to_str()
        .filter(|s| !s.contains(['\r', '\n']))
        .context(t!(
            "Не удалось записать путь к приложению в файл автозапуска",
            "Cannot use this app path in a desktop entry"
        ))?;
    // Exec is unescaped twice: first as a desktop string, then as a quoted argument.
    let mut quoted = String::new();
    for ch in exe.chars() {
        match ch {
            '\\' => quoted.push_str(r"\\\\"),
            '"' | '`' | '$' => {
                quoted.push_str(r"\\");
                quoted.push(ch);
            }
            '%' => quoted.push_str("%%"),
            _ => quoted.push(ch),
        }
    }
    fs::write(
        path,
        format!(
            "[Desktop Entry]\nType=Application\nName=VGN Tools\nExec=\"{quoted}\" --tray\nTerminal=false\n"
        ),
    )?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn startup_entry_launches_in_tray_and_can_be_removed() -> Result<()> {
        let folder = tempfile::tempdir()?;
        let path = folder.path().join(if cfg!(windows) {
            "VGN Tools.lnk"
        } else {
            "vgn-tools.desktop"
        });
        let exe = folder.path().join("VGN Tools 100% $user.exe");
        fs::write(&exe, [])?;
        create(&path, &exe)?;
        #[cfg(windows)]
        {
            let data = fs::read(&path)?;
            let args = "--tray"
                .encode_utf16()
                .flat_map(u16::to_le_bytes)
                .collect::<Vec<_>>();
            assert!(data.windows(args.len()).any(|s| s == args));
        }
        #[cfg(target_os = "linux")]
        {
            let entry = fs::read_to_string(&path)?;
            assert!(entry.contains(r#"/VGN Tools 100%% \\$user.exe" --tray"#));
            assert!(entry.contains("Terminal=false"));
        }
        remove(&path)?;
        assert!(!path.try_exists()?);
        Ok(())
    }
}
