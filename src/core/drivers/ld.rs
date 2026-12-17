use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail, ensure};

use crate::core::{device::Link, model::*};

const REPORT: u8 = 0xa0;
const DEVICE_INFO: u8 = 0x02;
const SET_RATE: u8 = 0x40;
const GET_RATE: u8 = 0x41;
const SET_SLEEP: u8 = 0x42;
const GET_SLEEP: u8 = 0x43;
const SET_KEY: u8 = 0x48;
const GET_KEYS: u8 = 0x49;
const SET_MACRO: u8 = 0x4a;
const SET_LOD: u8 = 0x4c;
const GET_LOD: u8 = 0x4d;
const SET_DEBOUNCE: u8 = 0x4e;
const GET_DEBOUNCE: u8 = 0x4f;
const SET_CONFIG: u8 = 0x65;
const GET_CONFIG: u8 = 0x66;
const SET_LEDS: u8 = 0xb2;
const GET_LEDS: u8 = 0xb3;
const SET_RF: u8 = 0xb4;
const GET_RF: u8 = 0xb5;
const SET_DPI: u8 = 0xb6;
const GET_DPI: u8 = 0xb7;
const SET_CURVE: u8 = 0xb8;
const GET_CURVE: u8 = 0xb9;
const DONGLE: u8 = 0xff;

const RATES: &[i32] = &[125, 250, 500, 1000, 2000, 4000, 8000];
const DEBOUNCE: &[i32] = &[0, 1, 2, 4, 8, 10, 15, 20];
const SLEEP: &[i32] = &[60, 120, 300, 600];
const LOD_3950: &[i32] = &[7, 10, 20];
const LEDS: [Key; 3] = [
    Key::ReceiverLed,
    Key::Extra("Индикатор приёмника B"),
    Key::Extra("Индикатор приёмника C"),
];
const CURVE_MODE: Key = Key::Extra("Режим динамической чувствительности DPI");
const CURVE_SPEED: [Key; 5] = [
    Key::Extra("Скорость точки 1 (отсчёты/мс)"),
    Key::Extra("Скорость точки 2 (отсчёты/мс)"),
    Key::Extra("Скорость точки 3 (отсчёты/мс)"),
    Key::Extra("Скорость точки 4 (отсчёты/мс)"),
    Key::Extra("Скорость точки 5 (отсчёты/мс)"),
];
const CURVE_GAIN: [Key; 5] = [
    Key::Extra("Множитель точки 1 (×0,1)"),
    Key::Extra("Множитель точки 2 (×0,1)"),
    Key::Extra("Множитель точки 3 (×0,1)"),
    Key::Extra("Множитель точки 4 (×0,1)"),
    Key::Extra("Множитель точки 5 (×0,1)"),
];
// (Input counts/ms, multiplier in tenths), from the Hub's mode presets.
const CURVES: [[(u8, u8); 5]; 5] = [
    [(0, 0), (5, 0), (10, 0), (20, 0), (50, 0)],
    [(0, 10), (20, 11), (40, 12), (55, 13), (70, 14)],
    [(0, 10), (11, 14), (20, 15), (35, 15), (100, 15)],
    [(0, 10), (9, 10), (21, 15), (24, 15), (100, 15)],
    [(0, 10), (20, 11), (40, 12), (70, 13), (100, 15)],
];
const CONFIG_TOGGLES: [(Key, u8); 3] =
    [(Key::MotionSync, 1), (Key::Ripple, 2), (Key::AngleSnap, 3)];
const MEDIA: &[u16] = &[
    111, 112, 181, 182, 183, 205, 226, 233, 234, 387, 394, 402, 545, 547, 551,
];
const MOUSE_MASKS: [u8; 5] = [1, 2, 4, 8, 16];
const BUTTON_COUNT: usize = 6;
const DPI_STAGES: usize = 7;
const DPI_MIN: i32 = 100;
const DPI_COLOR: i32 = 0xb500ec;
const MACRO_CHUNK: usize = 55;

fn send(link: &Link, header: &[u8], data: &[u8]) -> Result<()> {
    if data.is_empty() && header.len() >= 32 {
        return link.send(REPORT, header);
    }
    let mut packet = [0; 63];
    let len = header.len() + data.len();
    packet[..header.len()].copy_from_slice(header);
    packet[header.len()..len].copy_from_slice(data);
    link.send(REPORT, &packet[..len.max(32)])
}

fn query(link: &Link, command: &[u8], prefix: &[u8], len: usize) -> Result<Vec<u8>> {
    send(link, command, &[])?;
    let deadline = Instant::now() + Duration::from_millis(500);
    loop {
        let remaining = deadline.saturating_duration_since(Instant::now());
        ensure!(
            !remaining.is_zero(),
            "{}",
            tf!(
                "LD не ответил на команду {command:02x?}",
                "LD did not respond to command {command:02x?}"
            )
        );
        let (_, reply) = link
            .recv(remaining.as_millis().max(1) as i32)
            .with_context(|| {
                tf!(
                    "LD: чтение ответа на команду {command:02x?}",
                    "LD: Reading the response to command {command:02x?}"
                )
            })?;
        if reply.starts_with(prefix) {
            ensure!(
                reply.len() >= len,
                "{}",
                tf!(
                    "LD: неполный ответ на {command:02x?}, байт: {}",
                    "LD: Incomplete response to {command:02x?}, bytes: {}",
                    reply.len()
                )
            );
            return Ok(reply);
        }
        // Wireless status updates (0x50) are unsolicited and may arrive between replies.
    }
}

fn get(link: &Link, command: &[u8], len: usize) -> Result<Vec<u8>> {
    query(link, command, command, len)
}

fn item(link: &Link, opcode: u8) -> Result<i32> {
    Ok(i32::from(get(link, &[opcode], 2)?[1]))
}

fn word(bytes: &[u8]) -> u16 {
    u16::from_le_bytes([bytes[0], bytes[1]])
}

fn choice_index(choices: &[i32], value: i32) -> Result<u8> {
    choices
        .iter()
        .position(|&n| n == value)
        .map(|i| i as u8)
        .with_context(|| {
            tf!(
                "LD не поддерживает значение {value}",
                "LD does not support the value {value}"
            )
        })
}

fn range(value: i32, min: i32, max: i32) -> Result<u8> {
    ensure!(
        (min..=max).contains(&value),
        "{}",
        tf!(
            "LD: значение {value} вне диапазона {min}..={max}",
            "LD value {value} is outside {min}..={max}"
        )
    );
    Ok(value as u8)
}

fn sensor_3955(link: &Link) -> bool {
    matches!(link.pid, 4151 | 6697)
}

fn model_name(link: &Link) -> &'static str {
    match link.pid {
        4123 => "Dragonfly F1 V2 Extreme",
        6680 => "Dragonfly F1 V2 Extreme 2.4G",
        4142 => "Falcon3 Extreme",
        6698 => "Falcon3 Extreme 2.4G",
        4151 => "Falcon3 Extreme+",
        6697 => "Falcon3 Extreme+ 2.4G",
        _ => "",
    }
}

fn dpi_scale(link: &Link) -> (i32, i32) {
    if sensor_3955(link) {
        (1, 50_000)
    } else {
        (50, 42_000)
    }
}

// The read response inserts five header bytes before the writable DPI table.
struct DpiTable([u8; 52]);

impl DpiTable {
    fn from_reply(reply: &[u8]) -> Result<Self> {
        ensure!(
            reply.len() >= 57,
            t!("LD: неполная таблица DPI", "LD: Incomplete DPI table")
        );
        let mut bytes = [0; 52];
        bytes[0] = SET_DPI;
        bytes[1] = reply[1];
        bytes[2..].copy_from_slice(&reply[7..57]);
        Ok(Self(bytes))
    }

    fn read(link: &Link) -> Result<Self> {
        Self::from_reply(&get(link, &[GET_DPI], 57)?)
    }

    fn axes(&self, stage: usize) -> (u16, u16) {
        let i = 2 + 4 * stage;
        (word(&self.0[i..]), word(&self.0[i + 2..]))
    }

    fn count(&self) -> usize {
        (0..DPI_STAGES)
            .rfind(|&stage| self.axes(stage) != (0, 0))
            .map_or(0, |i| i + 1)
    }

    fn active(&self) -> Result<usize> {
        let i = self.0[1].checked_sub(1).context(t!(
            "LD: неверный активный уровень DPI",
            "LD: Invalid active DPI level"
        ))? as usize;
        ensure!(
            i < self.count() && self.axes(i) != (0, 0),
            "{}",
            tf!(
                "LD: неверный активный уровень DPI {i}",
                "LD: Invalid active DPI level {i}"
            )
        );
        Ok(i)
    }

    fn color(&self, stage: usize) -> i32 {
        let i = 31 + 3 * stage;
        i32::from_be_bytes([0, self.0[i], self.0[i + 1], self.0[i + 2]])
    }

    fn set_axis(&mut self, stage: usize, y: bool, value: u16) {
        let i = 2 + 4 * stage + if y { 2 } else { 0 };
        self.0[i..i + 2].copy_from_slice(&value.to_le_bytes());
    }

    fn set_color(&mut self, stage: usize, value: i32) {
        let i = 31 + 3 * stage;
        self.0[i..i + 3].copy_from_slice(&value.to_be_bytes()[1..]);
    }

    fn settings(&self, link: &Link, settings: &mut Vec<Setting>) -> Result<()> {
        let count = self.count();
        let active = self.active()?;
        settings.push(Setting::range(
            Key::DpiCount,
            count as i32,
            active as i32 + 1,
            DPI_STAGES as i32,
            1,
        ));
        let stages = (0..count).filter(|&stage| self.axes(stage) != (0, 0));
        let mut active_setting =
            Setting::range(Key::ActiveDpi, active as i32, 0, count as i32 - 1, 1);
        // Do not allow selecting an unpopulated slot if the device reports holes.
        if stages.clone().count() != count {
            active_setting
                .choices
                .extend(stages.clone().map(|stage| stage as i32));
        }
        settings.push(active_setting);
        let (step, max) = dpi_scale(link);
        for stage in stages {
            let (x, y) = self.axes(stage);
            let n = stage as u8;
            settings.push(Setting::range(
                Key::DpiX(n),
                i32::from(x) * step,
                DPI_MIN,
                max,
                step,
            ));
            settings.push(Setting::range(
                Key::DpiY(n),
                i32::from(y) * step,
                DPI_MIN,
                max,
                step,
            ));
            settings.push(Setting::range(
                Key::Color(n),
                self.color(stage),
                0,
                0xffffff,
                1,
            ));
        }
        Ok(())
    }

    fn set(&mut self, link: &Link, key: Key, value: i32) -> Result<()> {
        let count = self.count();
        let (step, max) = dpi_scale(link);
        match key {
            Key::ActiveDpi => {
                let stage = range(value, 0, count as i32 - 1)? as usize;
                ensure!(
                    self.axes(stage) != (0, 0),
                    t!("LD: уровень DPI выключен", "LD: The DPI level is disabled")
                );
                self.0[1] = stage as u8 + 1;
            }
            Key::DpiCount => {
                let active = self.active()?;
                let new = range(value, active as i32 + 1, DPI_STAGES as i32)? as usize;
                for stage in count.min(new)..count.max(new) {
                    let dpi = if stage < new {
                        (DPI_MIN / step) as u16
                    } else {
                        0
                    };
                    self.set_axis(stage, false, dpi);
                    self.set_axis(stage, true, dpi);
                    self.set_color(stage, if stage < new { DPI_COLOR } else { 0xfd7e00 });
                }
            }
            Key::DpiX(n) | Key::DpiY(n) => {
                let stage = usize::from(n);
                ensure!(
                    stage < count && self.axes(stage) != (0, 0),
                    t!("LD: уровень DPI выключен", "LD: The DPI level is disabled")
                );
                ensure!(
                    (DPI_MIN..=max).contains(&value) && value % step == 0,
                    "{}",
                    tf!(
                        "LD: недопустимое значение DPI {value}",
                        "LD: Invalid DPI value {value}"
                    )
                );
                self.set_axis(stage, matches!(key, Key::DpiY(_)), (value / step) as u16);
            }
            Key::Color(n) => {
                let stage = usize::from(n);
                ensure!(
                    stage < count && self.axes(stage) != (0, 0),
                    t!("LD: уровень DPI выключен", "LD: The DPI level is disabled")
                );
                ensure!(
                    (0..=0xffffff).contains(&value),
                    t!(
                        "LD: неверный цвет уровня DPI",
                        "LD: Invalid DPI level color"
                    )
                );
                self.set_color(stage, value);
            }
            _ => bail!(
                "{}",
                tf!(
                    "LD: настройка {} не относится к DPI",
                    "LD: The setting {} is not a DPI setting",
                    key.label()
                )
            ),
        }
        Ok(())
    }
}

fn mouse_mask(button: u8) -> Result<u8> {
    button
        .checked_sub(1)
        .and_then(|i| MOUSE_MASKS.get(usize::from(i)))
        .copied()
        .context(t!(
            "LD: выберите кнопку от 1 до 5",
            "LD: Choose a button from 1 to 5"
        ))
}

fn decode_key(button: usize, bytes: &[u8]) -> Binding {
    match bytes {
        [0xff, 0xff, 0xff, ..] if button < 5 => Binding::Mouse(button as u8 + 1),
        [0xff, 0xff, 0xff, ..] => Binding::DpiCycle,
        [0, code, 0, 0, 0] => Binding::Keyboard {
            modifiers: 0,
            code: *code,
        },
        [2, lo, hi, 0, 0] => Binding::Media(u16::from_le_bytes([*lo, *hi])),
        [4, interval @ 3..=255, 0, 1, 0] => Binding::Burst {
            interval_ms: *interval,
            count: 0,
        },
        [4, interval @ 3..=255, 0, 0, count @ 1..=3] => Binding::Burst {
            interval_ms: *interval,
            count: *count,
        },
        [4, mask, _, 0, 0] if MOUSE_MASKS.contains(mask) => {
            Binding::Mouse(mask.trailing_zeros() as u8 + 1)
        }
        [5, modifiers, code, 0, 0] => Binding::Keyboard {
            modifiers: *modifiers,
            code: *code,
        },
        [8, 0, 0, 0, 0] => Binding::DpiUp,
        [8, 0, 1, 0, 0] => Binding::DpiDown,
        [8, 0, 3, 0, 0] => Binding::DpiCycle,
        [15, ..] => Binding::Disabled,
        [16, slot @ 1..=6, 119, 0, repeats] => Binding::Unknown(format!(
            "Макрос LD: ячейка {}, повторов {repeats}",
            *slot - 1
        )),
        [16, ..] => Binding::Unknown(format!("Макрос LD ({bytes:02x?})")),
        _ => Binding::Unknown(format!("LD {bytes:02x?}")),
    }
}

fn encode_key(binding: &Binding) -> Result<[u8; 5]> {
    Ok(match *binding {
        Binding::Mouse(button) => [4, mouse_mask(button)?, 0, 0, 0],
        Binding::Burst { interval_ms, count } => [4, interval_ms, 0, u8::from(count == 0), count],
        Binding::DpiCycle => [8, 0, 3, 0, 0],
        Binding::DpiUp => [8, 0, 0, 0, 0],
        Binding::DpiDown => [8, 0, 1, 0, 0],
        Binding::Disabled => [15, 0, 1, 0, 0],
        Binding::Keyboard { modifiers: 0, code } if (4..=0xa4).contains(&code) => {
            [0, code, 0, 0, 0]
        }
        Binding::Keyboard { modifiers, code }
            if modifiers != 0 && (code == 0 || (4..=0xa4).contains(&code)) =>
        {
            [5, modifiers, code, 0, 0]
        }
        Binding::Media(usage) if MEDIA.contains(&usage) => {
            let [lo, hi] = usage.to_le_bytes();
            [2, lo, hi, 0, 0]
        }
        _ => bail!(
            "{}",
            tf!(
                "LD не поддерживает назначение {binding:?}",
                "LD does not support the assignment {binding:?}"
            )
        ),
    })
}

pub(crate) fn supports_action(binding: &Binding) -> bool {
    encode_key(binding).is_ok()
}

fn encode_macro(data: &Macro) -> Result<([u8; 250], usize)> {
    ensure!(
        (1..=250).contains(&data.repeats),
        t!(
            "LD: задайте от 1 до 250 повторов",
            "LD: Set 1 to 250 repeats"
        )
    );
    ensure!(
        (1..=50).contains(&data.events.len()),
        t!(
            "LD: в макросе должно быть от 1 до 50 событий",
            "LD: A macro must contain 1 to 50 events"
        )
    );
    ensure!(
        data.events.last().is_some_and(|event| event.delay_ms == 0),
        t!(
            "LD: поставьте задержку 0 после последнего события макроса",
            "LD: Set the delay to 0 after the last macro event"
        )
    );
    let mut bytes = [0; 250];
    let mut delay = 0u16;
    let mut held_mouse = None;
    for (event, record) in data.events.iter().zip(bytes.chunks_exact_mut(5)) {
        let down = if event.down { 0x80 } else { 0 };
        let key = if event.mouse {
            let mask = mouse_mask(event.code)?;
            if event.down {
                ensure!(
                    held_mouse.is_none(),
                    t!(
                        "LD: нельзя зажать сразу несколько кнопок мыши",
                        "LD: You cannot hold down multiple mouse buttons at once"
                    )
                );
                held_mouse = Some(event.code);
                [4, mask, 0]
            } else {
                ensure!(
                    held_mouse.take() == Some(event.code),
                    t!(
                        "LD: отпустите ту же кнопку, которую нажали",
                        "LD: Release the same button you pressed"
                    )
                );
                [4, 0, 0]
            }
        } else if (0xe0..=0xe7).contains(&event.code) {
            [1, 1 << (event.code - 0xe0), down]
        } else {
            ensure!(
                (4..=0x7f).contains(&event.code),
                "{}",
                tf!(
                    "LD не поддерживает клавишу {:#x} в макросе",
                    "LD does not support key {:#x} in a macro",
                    event.code
                )
            );
            [0, event.code | down, 0]
        };
        record[..3].copy_from_slice(&key);
        record[3..].copy_from_slice(&delay.to_le_bytes());
        delay = event.delay_ms;
    }
    Ok((bytes, 5 * data.events.len()))
}

fn bind(link: &Link, button: usize, binding: &Binding) -> Result<()> {
    ensure!(
        button < BUTTON_COUNT,
        "{}",
        tf!("У LD нет кнопки {button}", "LD has no button {button}")
    );
    let index = button as u8;
    let packet = match binding {
        Binding::Macro(data) => {
            let (mode, count) = match data.playback {
                Playback::Count => (0, data.repeats),
                Playback::Held => (39, 18),
                Playback::AnyKey => (39, 17),
                Playback::SameKey => bail!(t!(
                    "LD не позволяет остановить макрос повторным нажатием",
                    "LD does not let you stop a macro by pressing the same button again"
                )),
            };
            let (bytes, len) = encode_macro(data)?;
            // Hub uploads to the zero-based button slot and binds it with a one-based index.
            for offset in (0..=len).step_by(MACRO_CHUNK) {
                send(
                    link,
                    &[SET_MACRO, index, offset as u8, len as u8],
                    &bytes[offset..(offset + MACRO_CHUNK).min(len)],
                )?;
                std::thread::sleep(Duration::from_millis(25));
            }
            [16, index + 1, 119, mode, count]
        }
        _ => encode_key(binding)?,
    };
    send(link, &[SET_KEY, index + 1], &packet)
}

fn gain_bytes(tenths: u8) -> [u8; 2] {
    [(tenths % 10) * 10, tenths / 10]
}

fn curve(link: &Link) -> Result<Vec<u8>> {
    let data = get(link, &[GET_CURVE], 3)?;
    ensure!(
        usize::from(data[1]) < CURVES.len() && data[2] <= 20,
        t!(
            "LD: неверный заголовок кривой чувствительности",
            "LD: Invalid sensitivity curve header"
        )
    );
    ensure!(
        data.len() >= 3 + usize::from(data[2]) * 3,
        t!(
            "LD: неполные данные кривой чувствительности",
            "LD: Incomplete sensitivity curve data"
        )
    );
    Ok(data)
}

fn speed_bounds(data: &[u8], point: usize) -> (i32, i32) {
    let min = if point == 0 {
        0
    } else {
        i32::from(data[3 * point]) + 2
    };
    let max = if point == 4 {
        105
    } else {
        i32::from(data[6 + 3 * point]) - 2
    };
    (min, max)
}

fn curve_settings(link: &Link, settings: &mut Vec<Setting>) -> Result<()> {
    let data = curve(link)?;
    settings.push(Setting::range(CURVE_MODE, i32::from(data[1]), 0, 4, 1));
    if data[1] == 4 && data[2] == 5 {
        for point in 0..5 {
            let i = 3 + 3 * point;
            let (min, max) = speed_bounds(&data, point);
            if min <= max {
                settings.push(Setting::range(
                    CURVE_SPEED[point],
                    i32::from(data[i]),
                    min,
                    max,
                    1,
                ));
            }
            let tenths = i32::from(data[i + 2]) * 10 + i32::from(data[i + 1]) / 10;
            settings.push(Setting::range(CURVE_GAIN[point], tenths, 1, 15, 1));
        }
    }
    Ok(())
}

fn write_curve(link: &Link, key: Key, value: i32) -> Result<()> {
    let data = curve(link)?;
    let mut packet = [0; 63];
    packet[0] = SET_CURVE;
    if key == CURVE_MODE {
        let mode = range(value, 0, 4)?;
        if data[1] == mode {
            return Ok(());
        }
        let preset = CURVES[usize::from(mode)];
        packet[1] = mode;
        packet[2] = preset.len() as u8;
        if mode > 0 {
            for (record, (speed, gain)) in packet[3..].chunks_exact_mut(3).zip(preset) {
                record[0] = speed;
                record[1..3].copy_from_slice(&gain_bytes(gain));
            }
        }
    } else {
        ensure!(
            data[1] == 4 && data[2] == 5,
            t!(
                "LD: выберите свою кривую из пяти точек",
                "LD: Select a custom curve with five points"
            )
        );
        packet[1..18].copy_from_slice(&data[1..18]);
        if let Some(point) = CURVE_SPEED.iter().position(|&k| k == key) {
            let (min, max) = speed_bounds(&data, point);
            packet[3 + 3 * point] = range(value, min, max)?;
        } else if let Some(point) = CURVE_GAIN.iter().position(|&k| k == key) {
            packet[4 + 3 * point..6 + 3 * point].copy_from_slice(&gain_bytes(range(value, 1, 15)?));
        } else {
            bail!(
                "{}",
                tf!(
                    "LD: настройка {} не относится к чувствительности",
                    "LD: The setting {} is not a sensitivity setting",
                    key.label()
                )
            );
        }
    }
    send(link, &packet, &[])
}

pub fn active_dpi(link: &Link) -> Result<u8> {
    Ok(DpiTable::read(link)?.active()? as u8)
}

pub fn power(link: &Link) -> Result<(Option<u8>, bool)> {
    let level = get(link, &[DEVICE_INFO, 37], 3)?[2];
    Ok(((level <= 100).then_some(level), false))
}

pub fn read(link: &Link) -> Result<State> {
    let version = get(link, &[DEVICE_INFO, 16], 12)?;
    let mut state = State {
        firmware: format!("{}.{}", version[9], version[11]),
        model: model_name(link).to_owned(),
        reset: true,
        macros: true,
        ..State::default()
    };
    if link.receiver {
        let dongle = query(link, &[DONGLE, 1, 252, 252], &[DONGLE, 4], 5)?;
        use std::fmt::Write as _;
        write!(
            &mut state.firmware,
            "{}{:x}.{:x}",
            t!(" / приёмник ", " / receiver "),
            dongle[3],
            dongle[4]
        )?;
        let leds = get(link, &[GET_LEDS], 5)?;
        for (key, &value) in LEDS.into_iter().zip(&leds[2..5]) {
            state
                .settings
                .push(Setting::range(key, i32::from(value), 0, 3, 1));
        }
        state.settings.push(Setting::choice(
            Key::LongRange,
            item(link, GET_RF)?,
            &[0, 1],
        ));
    }
    state.battery = power(link)?.0;
    let keys = query(
        link,
        &[GET_KEYS, 0, 0, 32],
        &[GET_KEYS],
        4 + 5 * BUTTON_COUNT,
    )?;
    state.buttons = keys[4..4 + 5 * BUTTON_COUNT]
        .chunks_exact(5)
        .enumerate()
        .map(|(index, bytes)| decode_key(index, bytes))
        .collect();
    DpiTable::read(link)?.settings(link, &mut state.settings)?;

    let rate = *RATES.get(item(link, GET_RATE)? as usize).context(t!(
        "LD: неизвестная частота опроса",
        "LD: Unknown polling rate"
    ))?;
    let debounce = item(link, GET_DEBOUNCE)?;
    let lod = item(link, GET_LOD)?;
    let sleep = i32::from(word(&get(link, &[GET_SLEEP], 3)?[1..]));
    let settings = &mut state.settings;
    settings.push(Setting::choice(Key::Rate, rate, RATES));
    settings.push(Setting::choice(Key::Debounce, debounce, DEBOUNCE));
    settings.push(if sensor_3955(link) {
        Setting::range(Key::Lod, lod + 7, 7, 17, 1)
    } else {
        let lod = *LOD_3950.get(lod as usize).context(t!(
            "LD: неизвестная высота отрыва",
            "LD: Unknown lift-off distance"
        ))?;
        Setting::choice(Key::Lod, lod, LOD_3950)
    });
    settings.push(Setting::choice(Key::Sleep, sleep, SLEEP));
    for (key, sub) in CONFIG_TOGGLES {
        settings.push(Setting::toggle(
            key,
            get(link, &[GET_CONFIG, sub], 3)?[2] == 1,
        ));
    }
    let performance = get(link, &[GET_CONFIG, 4], 3)?[2] == 1;
    settings.push(if sensor_3955(link) {
        Setting::choice(Key::SensorMode, if performance { 2 } else { 0 }, &[0, 2])
    } else {
        Setting::toggle(Key::Performance, performance)
    });
    let rotation = get(link, &[GET_CONFIG, 7], 5)?[4] as i8;
    settings.push(Setting::range(
        Key::Rotation,
        i32::from(rotation),
        -30,
        30,
        1,
    ));
    curve_settings(link, settings)?;
    Ok(state)
}

fn set(link: &Link, key: Key, value: i32) -> Result<()> {
    match key {
        Key::Rate => send(link, &[SET_RATE, choice_index(RATES, value)?], &[]),
        Key::Debounce => {
            choice_index(DEBOUNCE, value)?;
            send(link, &[SET_DEBOUNCE, value as u8], &[])
        }
        Key::Lod => {
            let lod = if sensor_3955(link) {
                range(value, 7, 17)? - 7
            } else {
                choice_index(LOD_3950, value)?
            };
            send(link, &[SET_LOD, lod], &[])
        }
        Key::Sleep => {
            choice_index(SLEEP, value)?;
            send(link, &[SET_SLEEP], &(value as u16).to_le_bytes())
        }
        Key::Rotation => {
            ensure!(
                (-30..=30).contains(&value),
                t!(
                    "LD: задайте угол от −30° до 30°",
                    "LD: Set an angle from −30° to 30°"
                )
            );
            send(link, &[SET_CONFIG, 7, 1, 1], &(value as i16).to_le_bytes())
        }
        Key::Performance if !sensor_3955(link) => {
            send(link, &[SET_CONFIG, 4, range(value, 0, 1)?], &[])
        }
        Key::SensorMode if sensor_3955(link) => {
            send(link, &[SET_CONFIG, 4, choice_index(&[0, 2], value)?], &[])
        }
        Key::LongRange if link.receiver => {
            let rf = range(value, 0, 1)?;
            send(link, &[SET_RF, rf, 2 * rf, 61 * rf], &[])
        }
        Key::DpiCount | Key::ActiveDpi | Key::DpiX(_) | Key::DpiY(_) | Key::Color(_) => {
            let mut table = DpiTable::read(link)?;
            table.set(link, key, value)?;
            send(link, &table.0, &[])
        }
        _ => {
            if let Some((_, sub)) = CONFIG_TOGGLES.into_iter().find(|&(k, _)| k == key) {
                return send(link, &[SET_CONFIG, sub, range(value, 0, 1)?], &[]);
            }
            if link.receiver
                && let Some(index) = LEDS.iter().position(|&k| k == key)
            {
                let reply = get(link, &[GET_LEDS], 5)?;
                let mut leds = [reply[2], reply[3], reply[4]];
                leds[index] = range(value, 0, 3)?;
                return send(link, &[SET_LEDS, 3], &leds);
            }
            if key == CURVE_MODE || CURVE_SPEED.contains(&key) || CURVE_GAIN.contains(&key) {
                return write_curve(link, key, value);
            }
            bail!(
                "{}",
                tf!(
                    "LD не поддерживает настройку {}",
                    "LD does not support the setting {}",
                    key.label()
                )
            )
        }
    }
}

pub fn write(link: &Link, change: &Change) -> Result<()> {
    match change {
        Change::Set(key, value) => set(link, *key, *value),
        Change::Bind(button, binding) => bind(link, *button, binding),
        Change::Reset => {
            send(link, &[DONGLE, 1, 254, 254], &[])?;
            std::thread::sleep(Duration::from_secs(1));
            if link.receiver && item(link, GET_RF)? != 0 {
                set(link, Key::LongRange, 0)?;
            }
            Ok(())
        }
        Change::Pair => bail!(t!(
            "LD не поддерживает сопряжение по HID",
            "LD does not support pairing over HID"
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dpi_axis_update_preserves_color_other_axis_and_trailing_fields() -> Result<()> {
        let mut reply = [0x9a; 57];
        reply[1] = 2;
        reply[7..11].copy_from_slice(&[0x90, 0x01, 0x20, 0x03]);
        reply[36..39].copy_from_slice(&[0x01, 0x23, 0x45]);
        let mut table = DpiTable::from_reply(&reply)?;
        assert_eq!(table.axes(0), (400, 800));
        assert_eq!(table.color(0), 0x012345);
        table.set_axis(0, true, 50_000);
        assert_eq!(table.axes(0), (400, 50_000));
        assert_eq!(table.color(0), 0x012345);
        assert_eq!(&table.0[6..], &reply[11..]);
        Ok(())
    }

    #[test]
    fn binding_parser_distinguishes_consumer_usage_and_keyboard_modifiers() -> Result<()> {
        let keyboard = Binding::Keyboard {
            modifiers: 0x21,
            code: 4,
        };
        assert_eq!(decode_key(0, &[5, 0x21, 4, 0, 0]), keyboard);
        assert_eq!(encode_key(&keyboard)?, [5, 0x21, 4, 0, 0]);
        assert_eq!(encode_key(&Binding::Media(547))?, [2, 0x23, 2, 0, 0]);
        assert_eq!(decode_key(0, &[2, 0x23, 2, 0, 0]), Binding::Media(547));
        Ok(())
    }

    #[test]
    fn macro_encodes_delay_before_next_event_and_modifier_separately() -> Result<()> {
        let data = Macro {
            playback: Playback::Count,
            repeats: 8,
            events: vec![
                Stroke {
                    mouse: false,
                    code: 0xe5,
                    down: true,
                    delay_ms: 0x1234,
                },
                Stroke {
                    mouse: false,
                    code: 0x04,
                    down: true,
                    delay_ms: 0xabcd,
                },
                Stroke {
                    mouse: false,
                    code: 0x04,
                    down: false,
                    delay_ms: 255,
                },
                Stroke {
                    mouse: false,
                    code: 0xe5,
                    down: false,
                    delay_ms: 0,
                },
            ],
        };
        let (encoded, len) = encode_macro(&data)?;
        assert_eq!(
            &encoded[..len],
            &[
                1, 32, 128, 0, 0, 0, 132, 0, 0x34, 0x12, 0, 4, 0, 0xcd, 0xab, 1, 32, 0, 255, 0
            ]
        );
        Ok(())
    }

    #[test]
    fn macro_rejects_timing_and_mouse_holds_the_device_cannot_keep() -> Result<()> {
        let mut data = Macro {
            playback: Playback::Count,
            repeats: 1,
            events: vec![
                Stroke {
                    mouse: true,
                    code: 1,
                    down: true,
                    delay_ms: 10,
                },
                Stroke {
                    mouse: true,
                    code: 1,
                    down: false,
                    delay_ms: 10,
                },
            ],
        };
        assert!(encode_macro(&data).is_err());
        data.events[1].delay_ms = 0;
        let (encoded, len) = encode_macro(&data)?;
        assert_eq!(&encoded[..len], &[4, 1, 0, 0, 0, 4, 0, 0, 10, 0]);
        data.events[1].code = 2;
        data.events[1].down = true;
        assert!(encode_macro(&data).is_err());
        Ok(())
    }
}
