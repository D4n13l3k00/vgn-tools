use anyhow::{Context, Result, ensure};
use std::{
    io::{self, Read, Write},
    path::Path,
    process::{Child, Command, ExitStatus, Stdio},
    sync::{Arc, Mutex},
    thread,
    time::{Duration, Instant},
};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Stage {
    Downloading,
    Canceling,
    Verifying,
    Saving,
    Installing,
    Restarting,
}

#[derive(Clone, Copy)]
pub struct Progress {
    pub stage: Stage,
    pub received: u64,
}

struct State {
    progress: Progress,
    child: Option<Child>,
}

impl State {
    fn check_active(&self) -> Result<()> {
        ensure!(
            self.progress.stage != Stage::Canceling,
            t!("Загрузка отменена", "Download canceled")
        );
        Ok(())
    }
}

#[derive(Clone)]
pub struct Control(Arc<Mutex<State>>);

impl Control {
    pub fn progress(&self) -> Progress {
        self.0.lock().unwrap().progress
    }

    pub fn cancel(&self) {
        let mut state = self.0.lock().unwrap();
        if state.progress.stage == Stage::Downloading {
            state.progress.stage = Stage::Canceling;
            if let Some(child) = &mut state.child {
                // Interrupt even a stalled read. The worker reaps curl and removes the partial file.
                let _ = child.kill();
            }
        }
    }
}

pub struct Transfer {
    control: Control,
    changed: async_channel::Sender<()>,
}

impl Transfer {
    pub fn new() -> (Self, Control, async_channel::Receiver<()>) {
        let control = Control(Arc::new(Mutex::new(State {
            progress: Progress {
                stage: Stage::Downloading,
                received: 0,
            },
            child: None,
        })));
        let (changed, changes) = async_channel::bounded(1);
        (
            Self {
                control: control.clone(),
                changed,
            },
            control,
            changes,
        )
    }

    fn attach(&self, mut child: Child) {
        let mut state = self.control.0.lock().unwrap();
        if state.progress.stage == Stage::Canceling {
            let _ = child.kill();
        }
        state.child = Some(child);
    }

    fn wait(&self, abort: bool) -> io::Result<ExitStatus> {
        loop {
            let mut state = self.control.0.lock().unwrap();
            if abort || state.progress.stage == Stage::Canceling {
                let mut child = state.child.take().unwrap();
                drop(state);
                return reap(&mut child, true);
            }
            // After EOF, don't hold the lock in wait(): Cancel must still reach curl.
            match state.child.as_mut().unwrap().try_wait() {
                Ok(Some(status)) => {
                    state.child = None;
                    return Ok(status);
                }
                Ok(None) => {}
                Err(error) => {
                    let mut child = state.child.take().unwrap();
                    drop(state);
                    let _ = reap(&mut child, true);
                    return Err(error);
                }
            }
            drop(state);
            thread::sleep(Duration::from_millis(10));
        }
    }

    fn received(&self, bytes: u64) -> Result<()> {
        let mut state = self.control.0.lock().unwrap();
        state.check_active()?;
        state.progress.received = bytes;
        drop(state);
        let _ = self.changed.try_send(());
        Ok(())
    }

    pub(super) fn verifying(&self, bytes: u64) -> Result<()> {
        let mut state = self.control.0.lock().unwrap();
        state.check_active()?;
        state.progress = Progress {
            stage: Stage::Verifying,
            received: bytes,
        };
        drop(state);
        let _ = self.changed.try_send(());
        Ok(())
    }

    pub(super) fn stage(&self, stage: Stage) {
        self.control.0.lock().unwrap().progress.stage = stage;
        let _ = self.changed.try_send(());
    }
}

fn curl(url: &str) -> Result<Child> {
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
    let mut cmd = Command::new(Path::new("/usr/bin/curl"));
    cmd.args([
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
    ))
}

fn reap(child: &mut Child, abort: bool) -> io::Result<ExitStatus> {
    if abort {
        let _ = child.kill();
    }
    child.wait()
}

pub(super) fn fetch(
    url: &str,
    limit: u64,
    out: &mut impl Write,
    transfer: Option<&Transfer>,
) -> Result<u64> {
    if let Some(transfer) = transfer {
        transfer.control.0.lock().unwrap().check_active()?;
    }
    let mut child = curl(url)?;
    let mut stdout = child.stdout.take().unwrap();
    let (copied, status) = if let Some(transfer) = transfer {
        transfer.attach(child);
        let mut next_report = Instant::now();
        let copied = copy_bounded(&mut stdout, out, limit, |received| {
            let now = Instant::now();
            if now >= next_report {
                transfer.received(received)?;
                next_report = now + Duration::from_millis(50);
            }
            Ok(())
        });
        drop(stdout);
        let status = transfer.wait(copied.is_err());
        (copied, status)
    } else {
        let copied = copy_bounded(&mut stdout, out, limit, |_| Ok(()));
        drop(stdout);
        let status = reap(&mut child, copied.is_err());
        (copied, status)
    };
    let copied = copied?;
    let status = status?;
    ensure!(
        status.success(),
        tf!(
            "Не удалось скачать данные с GitHub ({status})",
            "Could not download data from GitHub ({status})"
        )
    );
    Ok(copied)
}

fn copy_bounded(
    from: &mut impl Read,
    to: &mut impl Write,
    limit: u64,
    mut report: impl FnMut(u64) -> Result<()>,
) -> Result<u64> {
    let mut bytes = 0;
    let mut buf = [0; 32 * 1024];
    loop {
        let n = match from.read(&mut buf) {
            Ok(0) => return Ok(bytes),
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            other => other?,
        };
        ensure!(
            n as u64 <= limit - bytes,
            t!(
                "Ответ GitHub слишком большой",
                "GitHub response is too large"
            )
        );
        to.write_all(&buf[..n])?;
        bytes += n as u64;
        report(bytes)?;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reports_bytes_written_and_does_not_write_past_the_limit() -> Result<()> {
        let mut reports = Vec::new();
        let mut file = Vec::new();
        let mut exact = b"ab".as_slice().chain(b"cde".as_slice());
        let written = copy_bounded(&mut exact, &mut file, 5, |n| {
            reports.push(n);
            Ok(())
        })?;
        assert_eq!(written, 5);
        assert_eq!(file, b"abcde");
        assert_eq!(reports, [2, 5]);

        let mut oversized = b"abcde".as_slice().chain(b"f".as_slice());
        file.clear();
        reports.clear();
        assert!(
            copy_bounded(&mut oversized, &mut file, 5, |n| {
                reports.push(n);
                Ok(())
            })
            .is_err()
        );
        assert_eq!(file, b"abcde");
        assert_eq!(reports, [5]);
        Ok(())
    }

    #[test]
    fn cancellation_and_verification_are_mutually_exclusive() -> Result<()> {
        let (transfer, control, _changes) = Transfer::new();
        transfer.received(7)?;
        control.cancel();
        assert!(transfer.verifying(10).is_err());
        assert!(control.progress().stage == Stage::Canceling);
        assert_eq!(control.progress().received, 7);

        let (transfer, control, _changes) = Transfer::new();
        transfer.verifying(10)?;
        control.cancel();
        assert!(control.progress().stage == Stage::Verifying);
        assert_eq!(control.progress().received, 10);
        Ok(())
    }
}
