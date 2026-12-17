use std::time::{Duration, Instant};

// VHUB 4.0.10: voltage knots at five percentage point intervals.
const MV: [u16; 21] = [
    3050, 3420, 3480, 3540, 3600, 3660, 3720, 3760, 3800, 3840, 3880, 3920, 3940, 3960, 3980, 4000,
    4020, 4040, 4060, 4080, 4110,
];

fn estimate(mv: u16, charging: bool) -> u8 {
    if mv <= MV[0] {
        return 1;
    }
    let i = MV.partition_point(|&v| v <= mv) - 1;
    if i == 20 {
        return if charging { 99 } else { 100 };
    }
    if mv == MV[3] {
        return 16;
    }
    let span = MV[i + 1] - MV[i];
    (i * 5) as u8 + (((mv - MV[i]) * 5 + span / 2) / span) as u8
}

pub struct Gauge {
    shown: u8,
    tick: Instant,
    ticks: u8,
    full: u8,
    low: bool,
    target: u8,
    charging: bool,
}

impl Gauge {
    pub fn sample(
        gauge: &mut Option<Self>,
        raw: u8,
        voltage: Option<u16>,
        charging: bool,
        now: Instant,
    ) -> u8 {
        let target = voltage.map_or(raw, |v| estimate(v, charging));
        let g = gauge.get_or_insert(Self {
            shown: target,
            tick: now,
            ticks: 0,
            full: 0,
            low: false,
            target,
            charging,
        });
        // Advance the previous sample before applying the new one. Never count UI redraws.
        let step = Duration::from_secs(10);
        while now.duration_since(g.tick) >= step {
            g.tick += step;
            g.ticks = (g.ticks + 1) % 6;
            if !g.charging {
                if g.shown > g.target {
                    g.shown -= 1;
                }
            } else if g.shown >= 85 && g.target >= 95 {
                if g.ticks == 0 && g.shown < 99 {
                    g.shown += 1;
                }
            } else if g.target < 100 && g.target > g.shown + 10 {
                g.shown += 1;
            }
        }
        g.target = target;
        g.charging = charging;
        if charging {
            g.low = false;
            g.full = if raw == 100 {
                g.full.saturating_add(1)
            } else {
                0
            };
            if g.full >= 8 {
                g.shown = 100;
            }
        } else {
            g.full = 0;
            if raw == 0 {
                g.shown = 0;
            } else if raw <= 15 && !g.low && g.shown >= 15 {
                g.low = true;
                g.shown = 15;
            }
        }
        g.shown
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn voltage_curve_and_smoothing() {
        assert_eq!(estimate(4032, false), 83);
        assert_eq!(estimate(3540, false), 16);
        assert_eq!(estimate(4110, false), 100);
        assert_eq!(estimate(4200, true), 99);
        let mut g = None;
        let t = Instant::now();
        let mut read =
            |s, raw, mv| Gauge::sample(&mut g, raw, Some(mv), false, t + Duration::from_secs(s));
        assert_eq!(read(0, 80, 4032), 83);
        assert_eq!(read(5, 80, 4000), 83);
        assert_eq!(read(10, 80, 4000), 82);
        assert_eq!(read(15, 15, 3600), 15);
        assert_eq!(read(20, 0, 3500), 0);
    }
    #[test]
    fn no_voltage_and_charge_completion() {
        let mut g = None;
        let t = Instant::now();
        assert_eq!(Gauge::sample(&mut g, 95, None, true, t), 95);
        for i in 1..=8 {
            assert_eq!(
                Gauge::sample(&mut g, 100, None, true, t + Duration::from_secs(i * 5)),
                if i < 8 { 95 } else { 100 }
            );
        }
    }
}
