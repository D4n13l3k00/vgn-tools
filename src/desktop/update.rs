mod apply;
mod restart;

use anyhow::{Context, Result, ensure};
pub use apply::{Outcome, install, save_as};
use ed25519_dalek::{Signature, VerifyingKey};
pub use restart::{before_start, window_ready};
use semver::Version;
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::{self, Read, Seek, Write},
    path::Path,
    process::{Command, Stdio},
    sync::LazyLock,
};
use tempfile::NamedTempFile;

pub const VERSION: &str = env!("CARGO_PKG_VERSION");
// Only the build may select an update source. Never take it from an imported profile.
pub const REPO: Option<&str> = option_env!("VGN_UPDATE_REPO");
const MAX_SIZE: u64 = 128 * 1024 * 1024;
const PUBLIC_KEY: &str = include_str!("../../packaging/update-key.hex");

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Channel {
    Portable,
    #[cfg(windows)]
    Setup,
    #[cfg(unix)]
    Deb,
    #[cfg(unix)]
    Rpm,
}

pub fn channel() -> Channel {
    static CHANNEL: LazyLock<Channel> = LazyLock::new(|| {
        let Ok(path) = std::env::current_exe() else {
            return Channel::Portable;
        };
        #[cfg(windows)]
        if path
            .file_name()
            .is_some_and(|s| s.eq_ignore_ascii_case(std::ffi::OsStr::new("vgn-tools.exe")))
            && fs::read_to_string(path.with_file_name("vgn-tools.install"))
                .is_ok_and(|s| s.trim_start_matches('\u{feff}').trim() == "setup")
        {
            return Channel::Setup;
        }
        #[cfg(unix)]
        if path == Path::new("/usr/bin/vgn-tools") {
            match fs::read_to_string("/usr/share/vgn-tools/vgn-tools.install")
                .unwrap_or_default()
                .trim()
            {
                "deb" => return Channel::Deb,
                "rpm" => return Channel::Rpm,
                _ => {}
            }
        }
        Channel::Portable
    });
    *CHANNEL
}

impl Channel {
    fn asset_name(self, version: &Version) -> String {
        let suffix = match self {
            Self::Portable if cfg!(windows) => "windows-x86_64.exe",
            Self::Portable => "linux-x86_64",
            #[cfg(windows)]
            Self::Setup => "windows-x86_64-setup.exe",
            #[cfg(unix)]
            Self::Deb => "linux-x86_64.deb",
            #[cfg(unix)]
            Self::Rpm => "linux-x86_64.rpm",
        };
        format!("vgn-tools-{version}-{suffix}")
    }
}

#[derive(Deserialize)]
struct Release {
    tag_name: String,
    body: Option<String>,
    prerelease: bool,
    draft: bool,
    assets: Vec<Asset>,
}

#[derive(Deserialize)]
struct Asset {
    name: String,
    size: u64,
    digest: Option<String>,
}

#[derive(Clone, Debug)]
pub struct Update {
    pub version: Version,
    pub notes: std::sync::Arc<str>,
    pub size: u64,
    pub name: String,
    hash: [u8; 32],
}

fn signed_hash(manifest: &[u8], signature: &[u8], name: &str, key: &[u8; 32]) -> Result<[u8; 32]> {
    VerifyingKey::from_bytes(key)?
        .verify_strict(manifest, &Signature::from_slice(signature)?)
        .context(t!(
            "Подпись обновления не прошла проверку",
            "Could not verify the update signature"
        ))?;
    let mut matched = std::str::from_utf8(manifest)?
        .lines()
        .filter_map(|line| line.split_once("  "))
        .filter(|(_, file)| *file == name);
    let (digest, _) = matched.next().context(t!(
        "Файл отсутствует в подписанном списке",
        "File is missing from the signed manifest"
    ))?;
    ensure!(
        matched.next().is_none(),
        t!(
            "Имя файла повторяется в списке обновлений",
            "Duplicate filename in the update manifest"
        )
    );
    let mut hash = [0; 32];
    hex::decode_to_slice(digest, &mut hash)?;
    Ok(hash)
}

fn select(release: Release, current: &Version) -> Result<Option<Update>> {
    if release.draft || release.prerelease {
        return Ok(None);
    }
    let version = Version::parse(release.tag_name.strip_prefix('v').context(t!(
        "Неизвестный формат версии",
        "Unrecognized version format"
    ))?)?;
    if !version.pre.is_empty() || !version.build.is_empty() || &version <= current {
        return Ok(None);
    }
    let name = channel().asset_name(&version);
    let asset = release
        .assets
        .into_iter()
        .find(|a| a.name == name)
        .context(t!(
            "В релизе нет сборки для этой системы",
            "This release does not have a build for your system"
        ))?;
    ensure!(
        (1..=MAX_SIZE).contains(&asset.size),
        t!("Неверный размер обновления", "Invalid update size")
    );
    let hex = asset
        .digest
        .as_deref()
        .and_then(|d| d.strip_prefix("sha256:"))
        .context(t!(
            "GitHub не сообщил SHA-256 файла",
            "GitHub did not provide the file's SHA-256 checksum"
        ))?;
    let mut hash = [0; 32];
    hex::decode_to_slice(hex, &mut hash)?;
    Ok(Some(Update {
        version,
        name,
        notes: release.body.unwrap_or_default().into(),
        size: asset.size,
        hash,
    }))
}

fn repo() -> Result<&'static str> {
    let repo = REPO.context(t!(
        "Источник обновлений не задан",
        "No update source configured"
    ))?;
    let parts = repo.split('/');
    ensure!(
        cfg!(target_arch = "x86_64")
            && parts.clone().count() == 2
            && parts.into_iter().all(|s| !matches!(s, "" | "." | "..")
                && s.bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))),
        t!("Неверный источник обновлений", "Invalid update source")
    );
    Ok(repo)
}

fn fetch(url: &str, limit: u64, out: &mut impl Write) -> Result<()> {
    #[cfg(windows)]
    let mut cmd = {
        use std::os::windows::process::CommandExt;
        let system = std::env::var_os("SystemRoot").context(t!(
            "Не найден каталог Windows",
            "Could not find the Windows directory"
        ))?;
        let mut cmd = Command::new(Path::new(&system).join("System32\\curl.exe"));
        cmd.creation_flags(0x08000000);
        cmd
    };
    #[cfg(target_os = "linux")]
    let mut cmd = Command::new("/usr/bin/curl");
    let mut child = cmd
        .args([
            "--disable",
            "--silent",
            "--fail",
            "--location",
            "--proto",
            "=https",
            "--proto-redir",
            "=https",
            "--max-redirs",
            "4",
            "--connect-timeout",
            "8",
            "--max-time",
            "120",
            "--user-agent",
            concat!("VGN-Tools/", env!("CARGO_PKG_VERSION")),
            url,
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .spawn()
        .context(t!(
            "Не удалось запустить системный curl",
            "Could not run the system curl"
        ))?;
    let copied = io::copy(&mut child.stdout.take().unwrap().take(limit + 1), out);
    let status = child.wait()?;
    ensure!(
        copied? <= limit,
        t!(
            "Ответ GitHub слишком большой",
            "GitHub response is too large"
        )
    );
    ensure!(
        status.success(),
        t!(
            "Не удалось скачать данные с GitHub",
            "Could not download data from GitHub"
        )
    );
    Ok(())
}

pub fn check() -> Result<Option<Update>> {
    let mut json = Vec::new();
    fetch(
        &format!("https://api.github.com/repos/{}/releases/latest", repo()?),
        2 * 1024 * 1024,
        &mut json,
    )?;
    let Some(update) = select(serde_json::from_slice(&json)?, &Version::parse(VERSION)?)? else {
        return Ok(None);
    };
    let mut manifest = Vec::new();
    let mut signature = Vec::new();
    fetch(&update.url("SHA256SUMS")?, 8192, &mut manifest)?;
    fetch(&update.url("SHA256SUMS.sig")?, 64, &mut signature)?;
    let mut key = [0; 32];
    hex::decode_to_slice(PUBLIC_KEY.trim(), &mut key)?;
    ensure!(
        signed_hash(&manifest, &signature, &update.name, &key)? == update.hash,
        t!(
            "Файл на GitHub не совпадает с подписанным релизом",
            "The file on GitHub does not match the signed release"
        )
    );
    Ok(Some(update))
}

impl Update {
    fn url(&self, file: &str) -> Result<String> {
        Ok(format!(
            "https://github.com/{}/releases/download/v{}/{file}",
            repo()?,
            self.version
        ))
    }

    fn download(&self, dir: &Path) -> Result<NamedTempFile> {
        let mut file = NamedTempFile::new_in(dir)?;
        fetch(&self.url(&self.name)?, self.size, &mut file)?;
        verify(&mut file, self)?;
        #[cfg(unix)]
        if channel() == Channel::Portable {
            use std::os::unix::fs::PermissionsExt;
            file.as_file()
                .set_permissions(fs::Permissions::from_mode(0o755))?;
        }
        file.as_file().sync_all()?;
        Ok(file)
    }
}

fn verify(file: &mut NamedTempFile, update: &Update) -> Result<()> {
    ensure!(
        file.as_file().metadata()?.len() == update.size,
        t!("Загрузка прервалась", "Download was interrupted")
    );
    file.rewind()?;
    let mut hasher = Sha256::new();
    let mut buf = [0; 32768];
    loop {
        let n = file.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    ensure!(
        hasher.finalize()[..] == update.hash,
        t!(
            "SHA-256 не совпадает. Обновление отменено",
            "SHA-256 checksum does not match. Update canceled"
        )
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    fn release(tag: &str) -> Release {
        let version = Version::parse("1.10.0").unwrap();
        Release {
            tag_name: tag.into(),
            body: Some("## Что нового\n- **Быстрый** запуск".into()),
            draft: false,
            prerelease: false,
            assets: vec![Asset {
                name: channel().asset_name(&version),
                size: 3,
                digest: Some(
                    "sha256:ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
                        .into(),
                ),
            }],
        }
    }
    #[test]
    fn only_new_stable_releases_for_this_platform() {
        let next = select(release("v1.10.0"), &Version::new(1, 9, 9))
            .unwrap()
            .unwrap();
        assert_eq!(&*next.notes, "## Что нового\n- **Быстрый** запуск");
        let current = Version::parse("1.9.9").unwrap();
        for tag in ["v1.9.8", "v1.9.9", "v1.10.0-beta.1"] {
            assert!(select(release(tag), &current).unwrap().is_none());
        }
        let mut r = release("v1.10.0");
        r.prerelease = true;
        assert!(select(r, &current).unwrap().is_none());
        let mut r = release("v1.10.0");
        r.assets[0].digest = None;
        assert!(select(r, &current).is_err());
        let mut r = release("v1.10.0");
        r.assets[0].name.push_str(".xz");
        assert!(select(r, &current).is_err());
    }
    #[test]
    fn corrupt_or_partial_files_never_replace_the_app() -> Result<()> {
        let d = tempfile::tempdir()?;
        let app = d.path().join("vgn-tools");
        fs::write(&app, b"old")?;
        let update = select(release("v1.10.0"), &Version::parse("1.9.9")?)?.unwrap();
        let stage = |data: &[u8]| -> Result<()> {
            let mut f = NamedTempFile::new_in(d.path())?;
            f.write_all(data)?;
            verify(&mut f, &update)?;
            f.persist(&app)?;
            Ok(())
        };
        for data in [b"ab".as_slice(), b"abd", b"abcd"] {
            assert!(stage(data).is_err());
            assert_eq!(fs::read(&app)?, b"old");
        }
        stage(b"abc")?;
        assert_eq!(fs::read(&app)?, b"abc");
        Ok(())
    }
    #[test]
    fn signature_binds_filename_version_and_contents() {
        use ed25519_dalek::{Signer, SigningKey};
        let secret = SigningKey::from_bytes(&[0x13; 32]);
        let key = secret.verifying_key().to_bytes();
        let mut manifest = format!("{}  app-v2\n", "a3".repeat(32)).into_bytes();
        let sig = secret.sign(&manifest).to_bytes();
        assert_eq!(
            signed_hash(&manifest, &sig, "app-v2", &key).unwrap(),
            [0xa3; 32]
        );
        assert!(signed_hash(&manifest, &sig, "app-v3", &key).is_err());
        manifest[1] = b'5';
        assert!(signed_hash(&manifest, &sig, "app-v2", &key).is_err());
    }
}
