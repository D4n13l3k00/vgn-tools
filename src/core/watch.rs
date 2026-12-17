use super::{device::Device, drivers::jm};
use std::{
    sync::{Arc, Mutex, mpsc},
    time::{Duration, Instant},
};

const WAKE: Duration = Duration::from_millis(500);
const ACTIVE: Duration = Duration::from_secs(30);

pub type Sample = (Option<u8>, bool);

pub enum Update {
    Battery(Sample, Option<u16>),
    Dpi(u8),
}

#[derive(Debug, PartialEq)]
pub(super) enum Event {
    Online,
    Changed { dpi: bool, battery: bool },
    Sample(Option<u8>, bool),
}

fn interval(receiver: bool, level: Option<u8>) -> Duration {
    if receiver && level.is_none() {
        WAKE
    } else {
        ACTIVE
    }
}

enum Action {
    Wait,
    Query { battery: bool, dpi: bool },
    Update(Sample, Option<u16>),
}

fn on_report(last: Sample, report: &[u8]) -> Action {
    match jm::event(report) {
        Some(Event::Changed { dpi, battery }) if dpi || battery => Action::Query {
            battery: battery || last.0.is_none(),
            dpi,
        },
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
    pub tracking: mpsc::Sender<bool>,
    pub updates: async_channel::Receiver<Update>,
}

impl Watch {
    pub fn start(device: Device, io: Arc<Mutex<()>>, initial: Sample) -> std::io::Result<Self> {
        let (tx, updates) = async_channel::bounded(2);
        let (tracking, commands) = mpsc::channel();
        std::thread::Builder::new()
            .name("vgn-hid".into())
            .spawn(move || monitor(device, io, initial, tx, commands))?;
        Ok(Self { tracking, updates })
    }
}

// Listen on the selected interface without locking out settings writes.
// The timer is also a fallback for firmware that does not send change events.
fn monitor(
    device: Device,
    io: Arc<Mutex<()>>,
    mut last: Sample,
    tx: async_channel::Sender<Update>,
    commands: mpsc::Receiver<bool>,
) {
    let receiver = device.product.receiver;
    let link = if matches!(device.product.family, "vgn-f1-pm" | "vgn-y2") {
        let Ok(link) = device.open() else { return };
        Some(link)
    } else {
        None
    };
    let interval = |receiver, level: Option<u8>| {
        if link.is_some() && level.is_some() {
            Duration::from_secs(5)
        } else {
            interval(receiver, level)
        }
    };
    let mut power_at = Instant::now() + interval(receiver, last.0);
    let mut dpi_at = None;
    let mut active = None;
    while !tx.is_closed() {
        match commands.try_recv() {
            Ok(show) => dpi_at = show.then(Instant::now),
            Err(mpsc::TryRecvError::Disconnected) => return,
            Err(mpsc::TryRecvError::Empty) => (),
        }
        let now = Instant::now();
        let dpi_due = dpi_at.filter(|_| !receiver || last.0.is_some());
        let deadline = dpi_due.map_or(power_at, |d| d.min(power_at));
        let action = if now >= deadline {
            Action::Query {
                battery: now >= power_at,
                dpi: dpi_due.is_some_and(|d| now >= d),
            }
        } else if let Some(link) = &link {
            let mut report = [0; 64];
            let timeout = (deadline - now).min(WAKE).as_millis().max(1) as i32;
            let Ok(n) = link.read_report(&mut report, timeout) else {
                return;
            };
            on_report(last, &report[..n])
        } else {
            match commands.recv_timeout(deadline - now) {
                Ok(show) => dpi_at = show.then(Instant::now),
                Err(mpsc::RecvTimeoutError::Disconnected) => return,
                Err(mpsc::RecvTimeoutError::Timeout) => (),
            }
            continue;
        };
        let (next, mv) = match action {
            Action::Wait => continue,
            Action::Update(value, mv) => (value, mv),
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
                if dpi && dpi_at.is_some() {
                    dpi_at = Some(Instant::now() + Duration::from_secs(1));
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
                (sample, mv)
            }
        };
        if last != next || (link.is_some() && next.0.is_some()) {
            if tx.send_blocking(Update::Battery(next, mv)).is_err() {
                return;
            }
            last = next;
        }
        power_at = Instant::now() + interval(receiver, last.0);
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
            on_report(awake, &[8, 3, 0, 0, 0, 1, 0]),
            Action::Update((None, false), None)
        ));
        assert!(matches!(
            on_report(asleep, online),
            Action::Query {
                battery: true,
                dpi: false
            }
        ));
        assert!(matches!(
            on_report(asleep, &[8, 4, 0, 0, 0, 2, 65, 0]),
            Action::Update((Some(65), false), None)
        ));
        assert!(matches!(
            on_report(awake, &[8, 4, 0, 0, 0, 4, 65, 0, 0x0f, 0xc0]),
            Action::Update((Some(65), false), Some(4032))
        ));
        assert!(matches!(
            on_report(awake, &[8, 4, 0, 0, 0, 2, 95, 0, 15, 248]),
            Action::Update((Some(95), false), Some(4088))
        ));
        assert!(matches!(
            on_report(awake, &[8, 4, 0, 0, 0, 4, 65, 0, 0xff, 0xff]),
            Action::Update((Some(65), false), None)
        ));
        assert!(matches!(on_report(awake, online), Action::Wait));
    }

    #[test]
    fn hardware_dpi_event_reads_only_the_requested_registers() {
        let change = |flags| on_report((Some(65), false), &[8, 10, 0, 0, 0, 1, flags]);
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
    fn lost_receiver_sample_enables_fast_poll_until_battery_returns() {
        assert_eq!(interval(true, None), Duration::from_millis(500));
        assert_eq!(interval(true, Some(0)), Duration::from_secs(30));
        assert_eq!(interval(false, None), Duration::from_secs(30));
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
