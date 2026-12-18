use super::{Channel, Stage, Transfer, Update, channel, restart};
use anyhow::{Context, Result, ensure};
use std::{
    env,
    path::{Path, PathBuf},
    process::Command,
};

pub enum Outcome {
    Restart,
    Saved(PathBuf),
}

pub fn save_as(update: &Update, path: PathBuf, transfer: &Transfer) -> Result<Outcome> {
    ensure!(
        !path.try_exists()?,
        t!(
            "Выберите другое имя: файл уже существует",
            "Choose a different name: the file already exists"
        )
    );
    let dir = path.parent().context(t!(
        "Выберите папку для сохранения",
        "Choose a folder for the download"
    ))?;
    let file = update.download(dir, transfer)?;
    transfer.stage(Stage::Saving);
    file.persist_noclobber(&path)
        .context(t!("Не удалось сохранить файл", "Could not save the file"))?;
    Ok(Outcome::Saved(path))
}

pub fn install(update: &Update, transfer: &Transfer) -> Result<Outcome> {
    let app = env::current_exe()?;
    let dir = app.parent().context(t!(
        "Не найден каталог приложения",
        "Could not find the application folder"
    ))?;
    if channel() == Channel::Portable {
        let stage = tempfile::Builder::new()
            .prefix(restart::PREFIX)
            .tempdir_in(dir)
            .context(t!(
                "Нет доступа к папке приложения. Сохраните обновление в другую папку",
                "Cannot access the application folder. Save the update to a different folder"
            ))?;
        let download = update.download(stage.path(), transfer)?;
        transfer.stage(Stage::Restarting);
        restart::portable(&app, stage, download)?;
    } else {
        package(&app, update, transfer)?;
    }
    Ok(Outcome::Restart)
}

#[cfg(windows)]
fn package(app: &Path, update: &Update, transfer: &Transfer) -> Result<()> {
    // Inno waits for this process and starts the installed copy. Keep the verified
    // installer in a per-user cache, not next to an executable on a removable disk.
    let cache = directories::ProjectDirs::from("", "", "vgn-tools")
        .context(t!("Нет каталога кэша", "No cache directory found"))?
        .cache_dir()
        .join("updates");
    std::fs::create_dir_all(&cache)?;
    let installer = cache.join("setup.exe");
    let download = update.download(&cache, transfer)?;
    transfer.stage(Stage::Installing);
    download.persist(&installer)?;
    let mut target = std::ffi::OsString::from("/DIR=");
    target.push(app.parent().unwrap());
    Command::new(installer)
        .args([
            "/VERYSILENT",
            "/SUPPRESSMSGBOXES",
            "/NORESTART",
            "/SP-",
            "/OTA=1",
        ])
        .arg(format!("/WAITPID={}", std::process::id()))
        .arg(target)
        .spawn()
        .context(t!(
            "Не удалось запустить установщик",
            "Could not start the installer"
        ))?;
    Ok(())
}

#[cfg(unix)]
fn package(app: &Path, update: &Update, transfer: &Transfer) -> Result<()> {
    let (manager, args) = match channel() {
        Channel::Deb => ("/usr/bin/apt-get", &["-y", "install"][..]),
        Channel::Rpm if Path::new("/usr/bin/dnf").is_file() => {
            ("/usr/bin/dnf", &["-y", "install"][..])
        }
        Channel::Rpm => ("/usr/bin/rpm", &["-U"][..]),
        Channel::Portable => unreachable!(),
    };
    ensure!(
        Path::new(manager).is_file() && Path::new("/usr/bin/pkexec").is_file(),
        t!(
            "Сохраните пакет и откройте его в менеджере приложений",
            "Save the package and open it in your software manager"
        )
    );
    let stage = tempfile::tempdir()?;
    let package = stage.path().join(&update.name);
    let download = update.download(stage.path(), transfer)?;
    transfer.stage(Stage::Installing);
    download.persist(&package)?;
    let result = Command::new("/usr/bin/pkexec")
        .arg(manager)
        .args(args)
        .arg(&package)
        .status()
        .context(t!(
            "Не удалось открыть менеджер пакетов",
            "Could not open the package manager"
        ))?;
    ensure!(
        result.success(),
        t!(
            "Менеджер пакетов не установил обновление",
            "The package manager did not install the update"
        )
    );
    transfer.stage(Stage::Restarting);
    Command::new(app)
        .arg("--after-upgrade")
        .arg(std::process::id().to_string())
        .spawn()
        .context(t!(
            "Обновление установлено, но не удалось перезапустить VGN Tools",
            "The update was installed, but could not restart VGN Tools"
        ))?;
    Ok(())
}
