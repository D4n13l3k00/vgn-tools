use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use std::{
    collections::VecDeque,
    fs::{self, File},
    io::{BufWriter, Read, Write},
    path::{Path, PathBuf},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

const DAY: u64 = 24 * 60 * 60;
const BUCKET: u64 = 15 * 60;
const MONTH: u64 = 30 * DAY;
const MAX_BUCKETS: usize = (MONTH / BUCKET) as usize + 1;
const MAX_DEVICES: usize = 8;
const MAX_BYTES: u64 = 4 * 1024 * 1024;
const SAVE_EVERY: Duration = Duration::from_secs(5 * 60);
// Both the 5 s and 30 s watch intervals have some HID and scheduling overhead.
pub(super) const MAX_GAP: Duration = Duration::from_secs(45);

#[derive(Serialize, Deserialize)]
struct Bucket {
    at: u64,
    level: u8,
    joined: bool,
    active: u16,
    drain: i32,
}

#[derive(Default, Serialize, Deserialize)]
struct DeviceHistory {
    key: String,
    last_charge: Option<u64>,
    buckets: VecDeque<Bucket>,
}

impl DeviceHistory {
    fn updated(&self) -> u64 {
        self.buckets
            .back()
            .map_or_else(|| self.last_charge.unwrap_or(0), |b| b.at)
    }

    fn valid(&self) -> bool {
        !self.key.is_empty()
            && self.key.len() <= 128
            && self.buckets.len() <= MAX_BUCKETS
            && self.buckets.iter().all(|b| {
                b.level <= 100
                    && u64::from(b.active) <= BUCKET + MAX_GAP.as_secs()
                    && b.drain.unsigned_abs() <= 100 * BUCKET as u32
            })
            && self
                .buckets
                .iter()
                .zip(self.buckets.iter().skip(1))
                .all(|(a, b)| a.at / BUCKET < b.at / BUCKET)
    }
}

enum Target {
    Saved(usize),
    New(String),
}

#[derive(Clone, Copy)]
struct Sample {
    wall: u64,
    tick: Instant,
    level: u8,
    charging: bool,
}

impl Sample {
    fn active_seconds_since(self, previous: Self) -> Option<u16> {
        let elapsed = self.wall.checked_sub(previous.wall)?;
        let ticks = self.tick.checked_duration_since(previous.tick)?;
        // Unlike Instant on some platforms, wall time includes system suspend.
        (elapsed <= MAX_GAP.as_secs() && ticks <= MAX_GAP && elapsed.abs_diff(ticks.as_secs()) <= 2)
            .then_some(elapsed as u16)
    }
}

#[derive(Default)]
pub(super) struct Observation {
    pub continuous: bool,
    pub changed: bool,
}

pub(super) struct ChartPoint {
    pub x: f32,
    pub level: u8,
    pub joined: bool,
}

#[derive(Default)]
pub(super) struct Chart {
    pub points: Vec<ChartPoint>,
    pub drain_per_hour: Option<f64>,
    pub last_charge_age: Option<u64>,
}

#[derive(Default)]
pub(super) struct History {
    devices: Vec<DeviceHistory>,
    target: Option<Target>,
    previous: Option<Sample>,
    last_save: Option<Instant>,
    dirty: bool,
    pub warning: Option<String>,
}

impl History {
    pub fn load() -> Self {
        match history_path().and_then(|path| read(&path)) {
            Ok(devices) => Self {
                devices,
                ..Self::default()
            },
            Err(e) => Self {
                warning: Some(tf!(
                    "Не удалось прочитать историю заряда: {e}",
                    "Could not read battery history: {e}"
                )),
                ..Self::default()
            },
        }
    }

    pub fn select(&mut self, key: Option<String>) {
        self.disconnect();
        self.target = key.map(|key| {
            self.devices
                .iter()
                .position(|d| d.key == key)
                .map_or_else(|| Target::New(key), Target::Saved)
        });
    }

    pub fn disconnect(&mut self) {
        self.previous = None;
    }

    pub fn has_data(&self) -> bool {
        matches!(self.target, Some(Target::Saved(_)))
    }

    pub fn observe(&mut self, level: Option<u8>, charging: bool, tick: Instant) -> Observation {
        match (level, wall_time()) {
            (Some(level), Some(wall)) => self.record(Sample {
                wall,
                tick,
                level,
                charging,
            }),
            _ => {
                self.disconnect();
                Observation::default()
            }
        }
    }

    fn record(&mut self, sample: Sample) -> Observation {
        let Some(target) = self.target.take() else {
            return Observation::default();
        };
        let index = match target {
            Target::Saved(index) => index,
            Target::New(key) => {
                let device = DeviceHistory {
                    key,
                    ..DeviceHistory::default()
                };
                if self.devices.len() < MAX_DEVICES {
                    self.devices.push(device);
                    self.devices.len() - 1
                } else {
                    let (oldest, _) = self
                        .devices
                        .iter()
                        .enumerate()
                        .min_by_key(|(_, d)| d.updated())
                        .unwrap();
                    self.devices[oldest] = device;
                    oldest
                }
            }
        };
        self.target = Some(Target::Saved(index));
        let previous = self.previous.replace(sample);
        let pair =
            previous.and_then(|p| sample.active_seconds_since(p).map(|elapsed| (p, elapsed)));
        let device = &mut self.devices[index];
        let oldest = sample.wall.saturating_sub(MONTH);
        while device.buckets.front().is_some_and(|b| b.at < oldest) {
            device.buckets.pop_front();
        }
        // A backwards wall clock jump must not leave new samples behind future buckets.
        while device.buckets.back().is_some_and(|b| b.at > sample.wall) {
            device.buckets.pop_back();
        }
        let completed =
            pair.is_some_and(|(p, _)| p.charging && p.level < 100 && sample.level == 100);
        let was_charged_at = device.last_charge;
        if sample.charging && sample.level < 100 || completed {
            device.last_charge = Some(sample.wall);
        } else if device.last_charge.is_some_and(|at| at > sample.wall) {
            device.last_charge = None;
        }
        let slot = sample.wall / BUCKET;
        let same_bucket = device.buckets.back().is_some_and(|b| b.at / BUCKET == slot);
        if !same_bucket {
            device.buckets.push_back(Bucket {
                at: sample.wall,
                level: sample.level,
                joined: pair.is_some(),
                active: 0,
                drain: 0,
            });
        }
        let bucket = device.buckets.back_mut().unwrap();
        let changed = !same_bucket
            || bucket.level != sample.level
            || (bucket.joined && pair.is_none())
            || was_charged_at.is_none() != device.last_charge.is_none()
            || previous.is_some_and(|p| p.wall / 60 != sample.wall / 60);
        bucket.at = sample.wall;
        bucket.level = sample.level;
        bucket.joined &= pair.is_some();
        if let Some((old, seconds)) = pair
            && !old.charging
            && !sample.charging
        {
            bucket.active += seconds;
            // Signed deltas cancel out normal readings that oscillate near a boundary.
            bucket.drain += i32::from(old.level) - i32::from(sample.level);
        }
        self.dirty = true;
        Observation {
            changed,
            continuous: pair.is_some(),
        }
    }

    pub fn chart(&self, days: u8) -> Chart {
        let (Some(Target::Saved(index)), Some(now)) = (&self.target, wall_time()) else {
            return Chart::default();
        };
        self.devices[*index].chart(days, now)
    }

    pub fn save_if_due(&mut self, now: Instant) -> bool {
        if !self.dirty
            || self
                .last_save
                .is_some_and(|last| now.duration_since(last) < SAVE_EVERY)
        {
            return false;
        }
        self.last_save = Some(now);
        let warning = self.flush().err().map(|e| {
            tf!(
                "Не удалось сохранить историю заряда: {e}",
                "Could not save battery history: {e}"
            )
        });
        let changed = self.warning != warning;
        self.warning = warning;
        changed
    }

    pub fn flush(&mut self) -> Result<()> {
        if self.dirty {
            write(&history_path()?, &self.devices)?;
            self.dirty = false;
        }
        Ok(())
    }
}

impl DeviceHistory {
    fn chart(&self, days: u8, now: u64) -> Chart {
        let span = u64::from(days) * DAY;
        let start = now.saturating_sub(span);
        let first = self.buckets.partition_point(|b| b.at < start);
        let end = self.buckets.partition_point(|b| b.at <= now);
        let mut points = Vec::with_capacity(end - first);
        let (mut active, mut drain, mut falling) = (0_u64, 0_i64, 0);
        for b in self.buckets.range(first..end) {
            points.push(ChartPoint {
                x: 1. - (now - b.at) as f32 / span as f32,
                level: b.level,
                joined: !points.is_empty() && b.joined,
            });
            active += u64::from(b.active);
            drain += i64::from(b.drain);
            falling += u32::from(b.drain > 0);
        }
        // Resist a brief burst of noisy readings or a single coarse step in the gauge.
        let drain_per_hour = (active >= 3600 && drain >= 5 && falling >= 2)
            .then(|| drain as f64 * 3600. / active as f64);
        Chart {
            points,
            drain_per_hour,
            last_charge_age: self.last_charge.and_then(|at| now.checked_sub(at)),
        }
    }
}

fn history_path() -> Result<PathBuf> {
    Ok(crate::storage::directory()?.join("battery-history.json"))
}

fn wall_time() -> Option<u64> {
    Some(SystemTime::now().duration_since(UNIX_EPOCH).ok()?.as_secs())
}

fn read(path: &Path) -> Result<Vec<DeviceHistory>> {
    let file = match File::open(path) {
        Ok(file) => file,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(e.into()),
    };
    let mut bytes = Vec::new();
    file.take(MAX_BYTES + 1).read_to_end(&mut bytes)?;
    ensure!(
        bytes.len() as u64 <= MAX_BYTES,
        t!("Файл истории слишком большой", "History file is too large")
    );
    let devices: Vec<DeviceHistory> = serde_json::from_slice(&bytes)?;
    ensure!(
        devices.len() <= MAX_DEVICES && devices.iter().all(DeviceHistory::valid),
        t!(
            "Неверные записи в истории заряда",
            "Invalid battery history records"
        )
    );
    Ok(devices)
}

fn write(path: &Path, devices: &[DeviceHistory]) -> Result<()> {
    let dir = path
        .parent()
        .context(t!("Нет каталога данных", "No data directory found"))?;
    fs::create_dir_all(dir)?;
    let mut file = tempfile::NamedTempFile::new_in(dir)?;
    let mut buffered = BufWriter::new(file.as_file_mut());
    serde_json::to_writer(&mut buffered, devices)?;
    buffered.flush()?;
    drop(buffered);
    file.persist(path).map_err(|e| e.error)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const START: u64 = 40 * DAY;

    fn sample(
        history: &mut History,
        clock: Instant,
        offset: u64,
        level: u8,
        charging: bool,
    ) -> Observation {
        history.record(Sample {
            wall: START + offset,
            tick: clock + Duration::from_secs(offset),
            level,
            charging,
        })
    }

    #[test]
    fn derives_drain_from_confirmed_awake_time_only() {
        let mut history = History::default();
        let clock = Instant::now();
        history.select(Some("mouse".into()));
        // An hour of confirmations at mixed watch cadences with a six-point net drop.
        for i in 0..=120 {
            for j in [0, 5] {
                if i == 120 && j == 5 {
                    break;
                }
                sample(&mut history, clock, i * 30 + j, 90 - (i / 20) as u8, false);
            }
        }
        history.disconnect();
        // An unobserved drop while asleep and a charge session contribute no drain.
        assert!(!sample(&mut history, clock, 9000, 50, false).continuous);
        sample(&mut history, clock, 9030, 50, true);
        sample(&mut history, clock, 9060, 99, true);
        sample(&mut history, clock, 9090, 100, false);
        let chart = history.devices[0].chart(1, START + 9100);
        assert_eq!(chart.drain_per_hour, Some(6.));
        assert_eq!(chart.last_charge_age, Some(10));
        assert!(!chart.points.last().unwrap().joined);
    }

    #[test]
    fn rejects_one_large_drop_and_ignores_clock_discontinuities() {
        let mut history = History::default();
        let clock = Instant::now();
        history.select(Some("mouse".into()));
        for i in 0..=130 {
            sample(
                &mut history,
                clock,
                i * 30,
                if i < 80 { 90 } else { 75 },
                false,
            );
        }
        assert_eq!(
            history.devices[0].chart(1, START + 3900).drain_per_hour,
            None
        );
        let asleep = history.record(Sample {
            wall: START + DAY,
            tick: clock + Duration::from_secs(3905),
            level: 20,
            charging: false,
        });
        assert!(!asleep.continuous);
        let reset = history.record(Sample {
            wall: START + 3950,
            tick: clock + Duration::from_secs(3935),
            level: 70,
            charging: false,
        });
        assert!(!reset.continuous);
        assert_eq!(history.devices[0].buckets.back().unwrap().at, START + 3950);
    }

    #[test]
    fn round_trip_retains_a_month_of_distinct_device_histories() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let file = dir.path().join("history.json");
        let mut history = History::default();
        let clock = Instant::now();
        history.select(Some("a".into()));
        for i in 0..=MAX_BUCKETS as u64 {
            sample(&mut history, clock, i * BUCKET, 81, false);
        }
        history.select(Some("b".into()));
        sample(&mut history, clock, MONTH, 23, true);
        write(&file, &history.devices)?;
        let restored = read(&file)?;
        let now = START + MAX_BUCKETS as u64 * BUCKET;
        assert_eq!(restored[0].buckets.len(), MAX_BUCKETS);
        for days in [1, 7, 30] {
            let chart = restored[0].chart(days, now);
            assert_eq!(
                chart.points.len(),
                (u64::from(days) * DAY / BUCKET + 1) as usize
            );
            assert_eq!(chart.points[0].level, 81);
        }
        assert_eq!(restored[1].chart(1, now).points[0].level, 23);
        fs::write(&file, b"[{\"key\":\"a\",\"buckets\":[{\"at\":0,\"level\":255,\"joined\":false,\"active\":0,\"drain\":0}]}]")?;
        assert!(read(&file).is_err());
        Ok(())
    }
}
