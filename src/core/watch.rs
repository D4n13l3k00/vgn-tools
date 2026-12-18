use super::{device::Device, drivers::jm};
use std::{
    sync::{Arc, Mutex, mpsc},
    time::{Duration, Instant},
};

const WAKE: Duration = Duration::from_millis(500);
const BATTERY: Duration = Duration::from_secs(30);
const ESTIMATE: Duration = Duration::from_secs(5);
const DPI: Duration = Duration::from_secs(1);

pub type Sample = (Option<u8>, bool);

pub enum Update {
    Battery(Sample, Option<u16>),
    Dpi(u8),
}

pub enum Command {
    TrackDpi(bool),
    Recalculate(bool),
}

#[derive(Debug, PartialEq)]
pub(super) enum Event {
    Online,
    Changed { dpi: bool, battery: bool },
    Sample(Option<u8>, bool),
}

fn interval(receiver: bool, level: Option<u8>, estimate: bool) -> Duration {
    if receiver && level.is_none() {
        WAKE
    } else if estimate && level.is_some() {
        ESTIMATE
    } else {
        BATTERY
    }
}

struct Polling {
    jm: bool,
    estimate: bool,
    sampled_at: Instant,
    dpi_at: Option<Instant>,
}

impl Polling {
    fn new(jm: bool, estimate: bool, now: Instant) -> Self {
        Self {
            jm,
            estimate: jm && estimate,
            sampled_at: now,
            dpi_at: None,
        }
    }

    fn command(&mut self, command: Command) {
        match command {
            Command::TrackDpi(show) => self.dpi_at = show.then(Instant::now),
            Command::Recalculate(enabled) => self.estimate = self.jm && enabled,
        }
    }

    fn power_at(&self, receiver: bool, last: Sample) -> Instant {
        self.sampled_at + interval(receiver, last.0, self.estimate)
    }
}

enum Action {
    Wait,
    Query { battery: bool, dpi: bool },
    Update(Sample, Option<u16>),
}

fn on_report(last: Sample, report: &[u8], track_dpi: bool) -> Action {
    match jm::event(report) {
        Some(Event::Changed { dpi, battery }) if dpi || battery => {
            let battery = battery || last.0.is_none();
            let dpi = dpi && track_dpi;
            if battery || dpi {
                Action::Query { battery, dpi }
            } else {
                Action::Wait
            }
        }
        Some(Event::Sample(level, charging)) if level.is_some() || (level, charging) != last => {
            Action::Update(
                (level, charging),
                level.and_then(|_| jm::voltage(&report[1..])),
            )
        }
        Some(Event::Online) if last.0.is_none() => Action::Query {
            battery: true,
            dpi: false,
        },
        _ => Action::Wait,
    }
}

pub struct Watch {
    pub tracking: mpsc::Sender<Command>,
    pub updates: async_channel::Receiver<Update>,
}

impl Watch {
    pub fn start(
        device: Device,
        io: Arc<Mutex<()>>,
        initial: Sample,
        recalculate: bool,
    ) -> std::io::Result<Self> {
        let (tx, updates) = async_channel::bounded(2);
        let (tracking, commands) = mpsc::channel();
        std::thread::Builder::new()
            .name("vgn-hid".into())
            .spawn(move || monitor(device, io, initial, recalculate, tx, commands))?;
        Ok(Self { tracking, updates })
    }
}

// Listen on the selected interface without locking out settings writes.
// The timer is also a fallback for firmware that does not send change events.
fn monitor(
    device: Device,
    io: Arc<Mutex<()>>,
    mut last: Sample,
    recalculate: bool,
    tx: async_channel::Sender<Update>,
    commands: mpsc::Receiver<Command>,
) {
    let receiver = device.product.receiver;
    let is_jm = matches!(device.product.family, "vgn-f1-pm" | "vgn-y2");
    let link = if is_jm {
        let Ok(link) = device.open() else { return };
        Some(link)
    } else {
        None
    };
    let mut polling = Polling::new(is_jm, recalculate, Instant::now());
    let mut report = [0; 64];
    let mut active = None;
    while !tx.is_closed() {
        loop {
            match commands.try_recv() {
                Ok(command) => polling.command(command),
                Err(mpsc::TryRecvError::Disconnected) => return,
                Err(mpsc::TryRecvError::Empty) => break,
            }
        }
        if polling.dpi_at.is_none() {
            active = None;
        }
        let now = Instant::now();
        let power_at = polling.power_at(receiver, last);
        let dpi_due = polling.dpi_at.filter(|_| !receiver || last.0.is_some());
        let deadline = dpi_due.map_or(power_at, |d| d.min(power_at));
        let action = if now >= deadline {
            Action::Query {
                battery: now >= power_at,
                dpi: dpi_due.is_some_and(|d| now >= d),
            }
        } else if let Some(link) = &link {
            let timeout = (deadline - now).min(WAKE).as_millis().max(1) as i32;
            let Ok(n) = link.read_report(&mut report, timeout) else {
                return;
            };
            on_report(last, &report[..n], polling.dpi_at.is_some())
        } else {
            match commands.recv_timeout(deadline - now) {
                Ok(command) => polling.command(command),
                Err(mpsc::RecvTimeoutError::Disconnected) => return,
                Err(mpsc::RecvTimeoutError::Timeout) => (),
            }
            continue;
        };
        let (next, mv, queried) = match action {
            Action::Wait => continue,
            Action::Update(value, mv) => (value, mv, false),
            Action::Query { battery, dpi } => {
                let guard = io.lock().unwrap();
                if tx.is_closed() {
                    return;
                }
                let opened;
                let source = if let Some(link) = &link {
                    link
                } else {
                    let Ok(fresh) = device.open() else { return };
                    opened = fresh;
                    &opened
                };
                let (sample, mv) = if !battery {
                    (last, None)
                } else if link.is_some() {
                    jm::read_power(source).unwrap_or(((None, false), None))
                } else {
                    (source.power().unwrap_or((None, false)), None)
                };
                let level = if dpi && (!receiver || sample.0.is_some()) {
                    source.active_dpi().ok()
                } else {
                    None
                };
                drop(guard);
                if dpi && polling.dpi_at.is_some() {
                    polling.dpi_at = Some(Instant::now() + DPI);
                }
                if let Some(level) = level
                    && active != Some(level)
                {
                    if tx.send_blocking(Update::Dpi(level)).is_err() {
                        return;
                    }
                    active = Some(level);
                }
                if !battery {
                    continue;
                }
                (sample, mv, true)
            }
        };
        let now = Instant::now();
        if receiver && last.0.is_none() && next.0.is_some() && polling.dpi_at.is_some() {
            polling.dpi_at = Some(now);
        }
        // A raw event without voltage must not keep pushing back an estimator poll.
        if queried || !polling.estimate || mv.is_some() || next.0.is_none() || last.0.is_none() {
            polling.sampled_at = now;
        }
        if (last != next || next.0.is_some())
            && tx.send_blocking(Update::Battery(next, mv)).is_err()
        {
            return;
        }
        last = next;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wake_queries_battery_without_waiting_for_the_next_tick() {
        let awake = (Some(65), false);
        let asleep = (None, false);
        let online = &[8, 3, 0, 0, 0, 1, 1];
        assert!(matches!(
            on_report(awake, &[8, 3, 0, 0, 0, 1, 0], false),
            Action::Update((None, false), None)
        ));
        assert!(matches!(
            on_report(asleep, online, false),
            Action::Query {
                battery: true,
                dpi: false
            }
        ));
        assert!(matches!(
            on_report(asleep, &[8, 4, 0, 0, 0, 2, 65, 0], false),
            Action::Update((Some(65), false), None)
        ));
        assert!(matches!(
            on_report(awake, &[8, 4, 0, 0, 0, 4, 65, 0, 0x0f, 0xc0], false),
            Action::Update((Some(65), false), Some(4032))
        ));
        assert!(matches!(
            on_report(awake, &[8, 4, 0, 0, 0, 2, 95, 0, 15, 248], false),
            Action::Update((Some(95), false), Some(4088))
        ));
        assert!(matches!(
            on_report(awake, &[8, 4, 0, 0, 0, 4, 65, 0, 0xff, 0xff], false),
            Action::Update((Some(65), false), None)
        ));
        assert!(matches!(on_report(awake, online, false), Action::Wait));
    }

    #[test]
    fn hardware_dpi_event_reads_only_the_requested_registers() {
        let change = |flags| on_report((Some(65), false), &[8, 10, 0, 0, 0, 1, flags], true);
        assert!(matches!(
            change(1),
            Action::Query {
                dpi: true,
                battery: false
            }
        ));
        assert!(matches!(
            change(65),
            Action::Query {
                dpi: true,
                battery: true
            }
        ));
        assert!(matches!(
            change(64),
            Action::Query {
                dpi: false,
                battery: true
            }
        ));
        assert!(matches!(change(2), Action::Wait));
    }

    #[test]
    fn untracked_dpi_events_do_not_poll_but_still_detect_wake_and_battery() {
        let change = |sample, flags| on_report(sample, &[8, 10, 0, 0, 0, 1, flags], false);
        assert!(matches!(change((Some(65), false), 1), Action::Wait));
        for action in [change((None, false), 1), change((Some(65), false), 65)] {
            assert!(matches!(
                action,
                Action::Query {
                    dpi: false,
                    battery: true
                }
            ));
        }
    }

    #[test]
    fn estimator_preference_changes_only_the_awake_jm_fallback() {
        let now = Instant::now();
        let awake = (Some(0), false);
        let asleep = (None, false);
        let mut polling = Polling::new(true, true, now);
        assert_eq!(
            polling.power_at(true, asleep),
            now + Duration::from_millis(500)
        );
        assert_eq!(polling.power_at(true, awake), now + Duration::from_secs(5));
        polling.command(Command::Recalculate(false));
        assert_eq!(polling.power_at(true, awake), now + Duration::from_secs(30));
        assert_eq!(
            polling.power_at(true, asleep),
            now + Duration::from_millis(500)
        );
        polling.command(Command::Recalculate(true));
        assert_eq!(polling.power_at(true, awake), now + Duration::from_secs(5));
        let mut polling = Polling::new(false, false, now);
        polling.command(Command::Recalculate(true));
        assert_eq!(
            polling.power_at(false, awake),
            now + Duration::from_secs(30)
        );
    }

    #[test]
    fn jm_distinguishes_sleep_wake_and_battery_from_irrelevant_reports() {
        assert_eq!(
            jm::event(&[8, 3, 0, 0, 0, 1, 0]),
            Some(Event::Sample(None, false))
        );
        assert_eq!(jm::event(&[8, 3, 0, 0, 0, 1, 1]), Some(Event::Online));
        assert_eq!(
            jm::event(&[8, 4, 0, 0, 0, 2, 65, 1]),
            Some(Event::Sample(Some(65), true))
        );
        for packet in [
            [8, 4, 0, 0, 0, 2, 255, 0],
            [8, 3, 1, 0, 0, 1, 0, 0],
            [1, 3, 0, 0, 0, 1, 1, 0],
        ] {
            assert_eq!(jm::event(&packet), None);
        }
        assert_eq!(jm::event(&[8, 4, 0]), None);
    }
}
