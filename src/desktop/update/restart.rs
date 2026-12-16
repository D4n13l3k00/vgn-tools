use anyhow::{Context, Result, ensure};
use std::{
    env, fs,
    path::{Path, PathBuf},
    process::{Child, Command},
    sync::OnceLock,
    thread,
    time::{Duration, Instant},
};
use tempfile::{NamedTempFile, TempDir};

pub(super) const PREFIX: &str = ".vgn-upgrade-";
const READY: &str = "window-ready";
static ACK: OnceLock<(PathBuf, u32)> = OnceLock::new();
const WAIT: Duration = Duration::from_secs(60);

#[cfg(windows)]
fn wait_for_exit(pid: u32) -> Result<()> {
    use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
    use windows_sys::Win32::{
        Foundation::{ERROR_INVALID_PARAMETER, WAIT_OBJECT_0},
        System::Threading::{OpenProcess, PROCESS_SYNCHRONIZE, WaitForSingleObject},
    };
    let handle = unsafe { OpenProcess(PROCESS_SYNCHRONIZE, 0, pid) };
    if handle.is_null() {
        let error = std::io::Error::last_os_error();
        if error.raw_os_error() == Some(ERROR_INVALID_PARAMETER as i32) {
            return Ok(());
        }
        return Err(error.into());
    }
    let handle = unsafe { OwnedHandle::from_raw_handle(handle) };
    ensure!(
        unsafe { WaitForSingleObject(handle.as_raw_handle(), WAIT.as_millis() as u32) }
            == WAIT_OBJECT_0,
        t!("Приложение не закрылось", "The application did not close")
    );
    Ok(())
}

#[cfg(unix)]
fn wait_for_exit(pid: u32) -> Result<()> {
    let start = Instant::now();
    while unsafe { libc::getppid() } as u32 == pid {
        ensure!(
            start.elapsed() < WAIT,
            t!("Приложение не закрылось", "The application did not close")
        );
        thread::sleep(Duration::from_millis(40));
    }
    Ok(())
}

// The original binary doubles as the watchdog. It keeps its original filename in
// a private staging directory on the same volume; no shell or elevated helper.
pub(super) fn portable(app: &Path, stage: TempDir, file: NamedTempFile) -> Result<()> {
    let backup = stage.path().join(app.file_name().unwrap());
    #[cfg(windows)]
    fs::rename(app, &backup)?;
    #[cfg(unix)]
    if fs::hard_link(app, &backup).is_err() {
        // Removable media can lack hard links.
        fs::copy(app, &backup)?;
    }
    let attempt = file
        .into_temp_path()
        .persist(app)
        .map_err(|e| e.error)
        .and_then(|_| {
            Command::new(&backup)
                .arg("--watch-upgrade")
                .arg(std::process::id().to_string())
                .spawn()
        });
    if let Err(e) = attempt {
        // Never let TempDir drop the only usable copy if restoration itself fails.
        let dir = stage.keep();
        fs::rename(&backup, app).with_context(|| {
            let path = backup.display();
            tf!("Предыдущая версия: {path}", "Previous version: {path}")
        })?;
        let _ = fs::remove_dir(dir);
        return Err(e.into());
    }
    let _ = stage.keep();
    Ok(())
}

fn confirmed(mut child: Child, ready: &Path) -> bool {
    let start = Instant::now();
    while start.elapsed() < WAIT {
        if !matches!(child.try_wait(), Ok(None)) {
            return false;
        }
        if ready.is_file() {
            return true;
        }
        thread::sleep(Duration::from_millis(70));
    }
    let _ = child.kill();
    let _ = child.wait();
    false
}

fn launch(app: &Path, stage: &str) -> Result<Child> {
    // CreateProcess can block on a system dialog for a malformed image before it
    // returns a handle, outside the watchdog timeout.
    #[cfg(windows)]
    {
        use std::os::windows::ffi::OsStrExt;
        use windows_sys::Win32::{
            Storage::FileSystem::GetBinaryTypeW, System::WindowsProgramming::SCS_64BIT_BINARY,
        };
        let path: Vec<_> = app.as_os_str().encode_wide().chain([0]).collect();
        let mut kind = 0;
        ensure!(
            unsafe { GetBinaryTypeW(path.as_ptr(), &mut kind) } != 0 && kind == SCS_64BIT_BINARY,
            t!(
                "Нужна 64-разрядная версия для Windows",
                "A 64-bit Windows build is required"
            )
        );
    }
    Ok(Command::new(app)
        .arg("--confirm-upgrade")
        .arg(std::process::id().to_string())
        .arg(stage)
        .spawn()?)
}

fn watch(backup: &Path) -> Result<()> {
    let dir = backup
        .parent()
        .context(t!("Нет папки обновления", "Update folder not found"))?;
    let stage = dir
        .file_name()
        .and_then(|n| n.to_str())
        .filter(|n| n.starts_with(PREFIX))
        .context(t!(
            "Неизвестная папка обновления",
            "Unrecognized update folder"
        ))?;
    let app = dir
        .parent()
        .context(t!("Нет папки приложения", "Application folder not found"))?
        .join(backup.file_name().unwrap());
    if !launch(&app, stage).is_ok_and(|c| confirmed(c, &dir.join(READY))) {
        fs::rename(backup, &app)?;
        let _ = fs::remove_dir(dir);
        Command::new(app).arg("--rolled-back").spawn()?;
    }
    Ok(())
}

pub fn before_start() -> Result<bool> {
    let mut args = env::args_os().skip(1);
    let mode = args.next();
    let mode = mode.as_deref().and_then(|s| s.to_str());
    if !matches!(
        mode,
        Some("--watch-upgrade" | "--after-upgrade" | "--confirm-upgrade")
    ) {
        return Ok(false);
    }
    let pid = args
        .next()
        .and_then(|n| n.to_str()?.parse::<u32>().ok())
        .filter(|n| *n > 0)
        .context(t!(
            "Не указан процесс обновления",
            "No update process specified"
        ))?;
    let app = env::current_exe()?;
    if mode == Some("--confirm-upgrade") {
        let folder = args
            .next()
            .context(t!("Нет папки обновления", "Update folder not found"))?;
        let name = folder
            .to_str()
            .and_then(|n| n.strip_prefix(PREFIX))
            .context(t!("Неверное имя папки", "Invalid folder name"))?;
        ensure!(
            !name.is_empty() && name.bytes().all(|b| b.is_ascii_alphanumeric()),
            t!("Неверная папка обновления", "Invalid update folder")
        );
        let dir = app.with_file_name(folder);
        ensure!(
            dir.symlink_metadata()?.is_dir(),
            t!("Нет папки обновления", "Update folder not found")
        );
        let _ = ACK.set((dir, pid));
        return Ok(false);
    }
    wait_for_exit(pid)?;
    if mode == Some("--watch-upgrade") {
        watch(&app)?;
        return Ok(true);
    }
    Ok(false)
}

pub fn window_ready() {
    let Some((dir, pid)) = ACK.get() else { return };
    let ready = dir.join(READY);
    if fs::File::create_new(&ready).is_err() {
        return;
    }
    let _ = thread::Builder::new()
        .name("vgn-cleanup".into())
        .spawn(move || {
            if wait_for_exit(*pid).is_ok()
                && let Ok(app) = env::current_exe()
            {
                let _ = fs::remove_file(dir.join(app.file_name().unwrap()));
                let _ = fs::remove_file(ready);
                let _ = fs::remove_dir(dir);
            }
        });
}
