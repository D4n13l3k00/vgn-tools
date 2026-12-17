use crate::core::{catalog::identify, device::Link, model::*};
use anyhow::{Context, Result, bail, ensure};
use std::{
    io,
    thread::sleep,
    time::{Duration, Instant},
};

// The Hub catalog says report 0, but its KC2 driver uses two numbered reports.
const LONG: u8 = 0xb3;
const SHORT: u8 = 0xb5;
const REPLY_MS: i32 = 600;
const RATES: [i32; 7] = [125, 500, 1000, 2000, 4000, 8000, 250];
const RATE_CHOICES: [i32; 7] = [125, 250, 500, 1000, 2000, 4000, 8000];
const DEBOUNCE_MS: [i32; 7] = [0, 1, 2, 5, 8, 15, 20];
const SLEEP_SECONDS: [i32; 6] = [60, 180, 300, 420, 540, 600];
const FPS: Key = Key::Extra("Режим сенсора 20 000 кадров/с");
const DYNAMIC: Key = Key::Extra("Динамическая чувствительность DPI");
const CURVE_SPEED: [Key; 5] = [
    Key::Extra("Динамический DPI: скорость 1"),
    Key::Extra("Динамический DPI: скорость 2"),
    Key::Extra("Динамический DPI: скорость 3"),
    Key::Extra("Динамический DPI: скорость 4"),
    Key::Extra("Динамический DPI: скорость 5"),
];
const CURVE_GAIN: [Key; 5] = [
    Key::Extra("Динамический DPI: множитель 1 (×0,1)"),
    Key::Extra("Динамический DPI: множитель 2 (×0,1)"),
    Key::Extra("Динамический DPI: множитель 3 (×0,1)"),
    Key::Extra("Динамический DPI: множитель 4 (×0,1)"),
    Key::Extra("Динамический DPI: множитель 5 (×0,1)"),
];
const TRIGGER: [Key; 2] = [
    Key::Extra("Точка срабатывания левой кнопки"),
    Key::Extra("Точка срабатывания правой кнопки"),
];
const QUICK: [Key; 2] = [
    Key::Extra("Быстрый триггер левой кнопки"),
    Key::Extra("Быстрый триггер правой кнопки"),
];
const TACTILE: Key = Key::Extra("Тактильная отдача кнопок");

fn send<const N: usize>(link: &Link, id: u8, prefix: &[u8]) -> Result<()> {
    let mut packet = [0; N];
    packet[..prefix.len()].copy_from_slice(prefix);
    link.send(id, &packet)
}

fn reply(
    link: &Link,
    command: u8,
    echo: Option<(usize, u8)>,
    min: usize,
    timeout: i32,
) -> Result<Option<Vec<u8>>> {
    let start = Instant::now();
    loop {
        let remaining = timeout.saturating_sub(start.elapsed().as_millis() as i32);
        if remaining <= 0 {
            return Ok(None);
        }
        // WebHID's input event strips the report ID. Match commands on the payload,
        // including where the receiver sends unsolicited 0xe2 status reports.
        let (_, data) = match link.recv(remaining) {
            Ok(report) => report,
            Err(err)
                if err
                    .downcast_ref::<io::Error>()
                    .is_some_and(|e| e.kind() == io::ErrorKind::TimedOut) =>
            {
                return Ok(None);
            }
            Err(err) => return Err(err),
        };
        if data.first() != Some(&command) {
            continue;
        }
        ensure!(
            data.len() >= min,
            "{}",
            tf!(
                "KC2: короткий ответ команды {command:#04x}",
                "KC2: Short response to command {command:#04x}"
            )
        );
        if echo.is_none_or(|(offset, value)| data.get(offset) == Some(&value)) {
            return Ok(Some(data));
        }
    }
}

fn query<const N: usize>(
    link: &Link,
    id: u8,
    request: &[u8],
    echo: Option<(usize, u8)>,
    min: usize,
) -> Result<Vec<u8>> {
    send::<N>(link, id, request)?;
    reply(link, request[0], echo, min, REPLY_MS)?.with_context(|| {
        tf!(
            "KC2: нет ответа на команду {:#04x}. Разбудите мышь",
            "KC2: No response to command {:#04x}. Wake the mouse",
            request[0]
        )
    })
}

fn info(link: &Link) -> Result<Vec<u8>> {
    query::<63>(
        link,
        LONG,
        &[0x06],
        None,
        if sensor_3950(link.pid) { 56 } else { 62 },
    )
}

fn sensor_3950(pid: u16) -> bool {
    matches!(
        pid,
        6718 | 4165 | 4162 | 6715 | 4156 | 6709 | 4131 | 6688 | 4133 | 6690
    )
}

fn sensor_mode(pid: u16) -> bool {
    matches!(pid, 4165 | 6718 | 4134 | 6691 | 4132 | 6689 | 4157 | 6710)
}

fn word(data: &[u8], offset: usize) -> u16 {
    u16::from_le_bytes([data[offset], data[offset + 1]])
}

fn set_word(data: &mut [u8], offset: usize, value: u16) {
    data[offset..offset + 2].copy_from_slice(&value.to_le_bytes());
}

fn dpi(link: &Link) -> Result<Vec<u8>> {
    let data = query::<63>(link, LONG, &[0x49], None, 5)?;
    let stages = usize::from(data[4]);
    ensure!(
        (1..=8).contains(&stages) && usize::from(data[1]) < stages && data.len() >= 21 + 2 * stages,
        t!("KC2: неверная таблица DPI", "KC2: Invalid DPI table")
    );
    Ok(data)
}

fn version(link: &Link, receiver: bool) -> Result<String> {
    let data = query::<63>(link, LONG, &[0x04, u8::from(receiver)], None, 7)?;
    let text = std::str::from_utf8(&data[2..7])?.trim_matches(['\0', ' ']);
    ensure!(
        !text.is_empty() && text.bytes().all(|c| c.is_ascii_graphic()),
        t!(
            "KC2: неверная версия прошивки",
            "KC2: Invalid firmware version"
        )
    );
    Ok(text.to_owned())
}

fn button_id(index: usize) -> Result<u8> {
    [0, 2, 1, 3, 4]
        .get(index)
        .copied()
        .context(t!("KC2: кнопка не найдена", "KC2: Button not found"))
}

const MEDIA: &[(u16, [u8; 4])] = &[
    (111, [8, 12, 111, 0]),
    (112, [8, 12, 112, 0]),
    (394, [8, 12, 138, 1]),
    (547, [8, 12, 35, 2]),
    (551, [8, 7, 0, 62]),
    (402, [8, 12, 146, 1]),
    (404, [8, 12, 148, 1]),
    (387, [3, 131, 1, 0]),
    (183, [3, 183, 0, 0]),
    (205, [3, 205, 0, 0]),
    (182, [3, 182, 0, 0]),
    (181, [3, 181, 0, 0]),
    (226, [3, 226, 0, 0]),
    (233, [3, 233, 0, 0]),
    (234, [3, 234, 0, 0]),
];

fn decode_binding(index: usize, raw: [u8; 4]) -> Binding {
    use Binding::*;
    match raw {
        [0, ..] => Mouse(index as u8 + 1),
        [1, mask, _, _] if mask.is_power_of_two() && mask <= 16 => {
            Mouse(mask.trailing_zeros() as u8 + 1)
        }
        [1, 0, 2, 0] => WheelUp,
        [1, 0, 254, 0] => WheelDown,
        [1, 0, 0, 254] => WheelLeft,
        [1, 0, 0, 2] => WheelRight,
        [2, 0, code @ 224..=231, _] => Keyboard {
            modifiers: 1 << (code - 224),
            code: 0,
        },
        [2, modifiers, code, _] if code != 0 || modifiers != 0 => Keyboard { modifiers, code },
        [4, ..] => Unknown("Макрос: мышь возвращает только тип назначения".into()),
        [5, 1, ..] => DpiCycle,
        [5, 2, ..] => DpiUp,
        [5, 3, ..] => DpiDown,
        [9, ..] => Disabled,
        _ => MEDIA.iter().find(|(_, wire)| *wire == raw).map_or_else(
            || Unknown(format!("KC2: {raw:02x?}")),
            |(usage, _)| Media(*usage),
        ),
    }
}

fn encode_binding(binding: &Binding) -> Result<[u8; 4]> {
    use Binding::*;
    Ok(match *binding {
        Disabled => [9, 0, 0, 0],
        Mouse(button @ 1..=5) => [1, 1 << (button - 1), 0, 0],
        WheelUp => [1, 0, 2, 0],
        WheelDown => [1, 0, 254, 0],
        WheelLeft => [1, 0, 0, 254],
        WheelRight => [1, 0, 0, 2],
        DpiCycle => [5, 1, 0, 0],
        DpiUp => [5, 2, 0, 0],
        DpiDown => [5, 3, 0, 0],
        Keyboard { modifiers, code: 0 } if modifiers.is_power_of_two() => {
            [2, 0, 224 + modifiers.trailing_zeros() as u8, 0]
        }
        Keyboard {
            modifiers,
            code: code @ 4..=0xa4,
        } => [2, modifiers, code, 0],
        Media(usage) => MEDIA
            .iter()
            .find(|(code, _)| *code == usage)
            .map(|(_, raw)| *raw)
            .context(t!(
                "KC2: мультимедийная команда не поддерживается",
                "KC2: Media command is not supported"
            ))?,
        _ => bail!(t!(
            "KC2: назначение не поддерживается",
            "KC2: Assignment is not supported"
        )),
    })
}

pub(crate) fn supports_action(binding: &Binding) -> bool {
    encode_binding(binding).is_ok()
}

fn dynamic_packet(link: &Link, profile: u8) -> Result<Option<Vec<u8>>> {
    send::<63>(link, LONG, &[0x4f, profile])?;
    let Some(data) = reply(link, 0x4f, None, 6, 180)? else {
        return Ok(None);
    };
    let count = usize::from(data[5]);
    let valid = match data[2] {
        0 => matches!(count, 0 | 5),
        1 => data[3] <= 3 && count == 5,
        _ => false,
    };
    Ok((valid && data.len() >= 6 + 4 * count).then_some(data))
}

fn dynamic_settings(data: &[u8], settings: &mut Vec<Setting>) {
    let mode = if data[2] == 0 { -1 } else { i32::from(data[3]) };
    settings.push(Setting::choice(DYNAMIC, mode, &[-1, 0, 1, 2, 3]));
    if mode == 0 {
        for i in 0..5 {
            let x = i32::from(word(data, 6 + i * 4));
            let gain = (i32::from(data[8 + i * 4]) * 10 + 8) / 16;
            let lo = if i == 0 {
                0
            } else {
                i32::from(word(data, 2 + i * 4)) + 2
            };
            let hi = if i == 4 {
                100
            } else {
                i32::from(word(data, 10 + i * 4)) - 2
            };
            if (lo..=hi).contains(&x) && (1..=15).contains(&gain) {
                settings.push(Setting::range(CURVE_SPEED[i], x, lo, hi, 1));
                settings.push(Setting::range(CURVE_GAIN[i], gain, 1, 15, 1));
            }
        }
    }
}

fn dynamic_write(link: &Link, key: Key, value: i32) -> Result<()> {
    let profile = info(link)?[1];
    let mut data = dynamic_packet(link, profile)?.context(t!(
        "KC2: динамический DPI недоступен",
        "KC2: Dynamic DPI is unavailable"
    ))?;
    let mut settings = Vec::new();
    dynamic_settings(&data, &mut settings);
    ensure!(
        settings.iter().any(|s| s.key == key && s.accepts(value)),
        t!(
            "KC2: недопустимое значение динамического DPI",
            "KC2: Invalid dynamic DPI value"
        )
    );
    data.resize(63, 0);
    data[0] = 0x4e;
    data[1] = profile;
    if key == DYNAMIC {
        let mode = [-1, 0, 1, 2, 3].iter().position(|m| *m == value).unwrap();
        const CURVES: [[(u16, u8); 5]; 5] = [
            [(0, 0); 5],
            [(0, 16), (10, 16), (20, 16), (50, 16), (80, 16)],
            [(0, 16), (20, 17), (40, 19), (55, 20), (70, 22)],
            [(0, 16), (11, 22), (20, 24), (35, 24), (100, 24)],
            [(0, 16), (9, 16), (21, 24), (24, 24), (100, 24)],
        ];
        if data[2] == u8::from(mode != 0) && data[3] == value as u8 {
            return Ok(());
        }
        data[2] = u8::from(mode != 0);
        data[3] = value as u8;
        data[4] = 0;
        data[5] = 5;
        for (i, (speed, gain)) in CURVES[mode].into_iter().enumerate() {
            set_word(&mut data, 6 + i * 4, speed);
            data[8 + i * 4] = gain;
            data[9 + i * 4] = 0;
        }
    } else if let Some(i) = CURVE_SPEED.iter().position(|k| *k == key) {
        set_word(&mut data, 6 + i * 4, value as u16);
    } else if let Some(i) = CURVE_GAIN.iter().position(|k| *k == key) {
        data[8 + i * 4] = (value * 16 / 10) as u8;
    }
    link.send(LONG, &data)
}

fn magnetic_packet(link: &Link) -> Result<Option<Vec<u8>>> {
    if !matches!(link.pid, 4165 | 6718) {
        return Ok(None);
    }
    send::<63>(link, LONG, &[0x65])?;
    reply(link, 0x65, None, 46, 180)
}

fn magnetic_settings(data: &[u8], settings: &mut Vec<Setting>) {
    for (i, base) in [2, 24].into_iter().enumerate() {
        let trigger = word(data, base + 5);
        if !(10..=65).contains(&trigger) || trigger % 5 != 0 {
            continue;
        }
        let trigger = i32::from(trigger) / 5 - 1;
        let distance = word(data, base + 13);
        settings.push(Setting::range(TRIGGER[i], trigger, 1, 12, 1));
        let quick = match (data[base + 12], distance) {
            (2, _) => 0,
            (18, 5..=55) if distance % 5 == 0 => i32::from(distance) / 5,
            _ => continue,
        };
        settings.push(Setting::range(QUICK[i], quick, 0, 12 - trigger, 1));
    }
}

fn set_quick(data: &mut [u8], base: usize, value: i32) {
    let distance = if value == 0 { 1 } else { value as u16 * 5 };
    data[base + 12] = if value == 0 { 2 } else { 18 };
    set_word(data, base + 13, distance);
    set_word(data, base + 15, distance);
}

fn magnetic_write(link: &Link, key: Key, value: i32) -> Result<()> {
    let mut data = magnetic_packet(link)?.context(t!(
        "KC2: магнитные кнопки недоступны",
        "KC2: Magnetic buttons are unavailable"
    ))?;
    let mut settings = Vec::new();
    magnetic_settings(&data, &mut settings);
    ensure!(
        settings.iter().any(|s| s.key == key && s.accepts(value)),
        t!(
            "KC2: недопустимое значение магнитной кнопки",
            "KC2: Invalid magnetic button value"
        )
    );
    data.resize(63, 0);
    data[0] = 0x55;
    if let Some(i) = TRIGGER.iter().position(|k| *k == key) {
        let base = 2 + 22 * i;
        let threshold = (value as u16 + 1) * 5;
        set_word(&mut data, base + 5, threshold);
        set_word(
            &mut data,
            base + 7,
            if threshold == 10 { 5 } else { threshold - 10 },
        );
        if data[base + 12] == 18 && i32::from(word(&data, base + 13)) > 5 * (12 - value) {
            set_quick(&mut data, base, 12 - value);
        }
    } else if let Some(i) = QUICK.iter().position(|k| *k == key) {
        set_quick(&mut data, 2 + 22 * i, value);
    }
    link.send(LONG, &data)
}

pub fn active_dpi(link: &Link) -> Result<u8> {
    Ok(dpi(link)?[1])
}

pub fn power(link: &Link) -> Result<(Option<u8>, bool)> {
    if link.receiver && query::<63>(link, SHORT, &[0x03], None, 7)?[6] != 1 {
        return Ok((None, false));
    }
    let level = info(link)?[19] & 127;
    Ok(((level <= 100).then_some(level), false))
}

pub fn read(link: &Link) -> Result<State> {
    let receiver_version = if link.receiver {
        let status = query::<63>(link, SHORT, &[0x03], None, 7)?;
        ensure!(
            status[6] == 1,
            t!(
                "KC2: мышь не подключена к приёмнику или спит",
                "KC2: The mouse is not connected to the receiver or is asleep"
            )
        );
        Some(version(link, true)?)
    } else {
        None
    };
    let data = info(link)?;
    let flags = data[15];
    let rate_code = data[if link.receiver { 3 } else { 2 }] >> 4;
    let rate = *RATES.get(usize::from(rate_code)).context(t!(
        "KC2: неверный код частоты опроса",
        "KC2: Invalid polling rate code"
    ))?;
    let profile = data[1];
    let debounce = i32::from(data[30]);
    let sleep_time = query::<20>(link, SHORT, &[0x0a, 2], None, 3)?;
    let mut settings = vec![
        Setting::range(Key::Profile, i32::from(profile), 0, 3, 1),
        Setting::choice(Key::Rate, rate, &RATE_CHOICES),
        Setting::choice(Key::Sleep, i32::from(sleep_time[2]) * 60, &SLEEP_SECONDS),
        Setting::choice(
            Key::Debounce,
            if debounce <= 4 {
                debounce - 2
            } else {
                debounce
            },
            &DEBOUNCE_MS,
        ),
        Setting::toggle(Key::Ripple, flags & 4 != 0),
        Setting::toggle(Key::AngleSnap, flags & 8 != 0),
        Setting::toggle(Key::MotionSync, flags & 16 != 0),
        Setting::toggle(FPS, data[52] == 1),
        Setting::range(Key::Rotation, i32::from(data[55] as i8), -90, 90, 1),
    ];
    if sensor_mode(link.pid) {
        settings.push(Setting::choice(
            Key::SensorMode,
            if flags & 128 != 0 { 2 } else { 0 },
            &[0, 2],
        ));
    } else {
        settings.push(Setting::toggle(Key::Performance, flags & 128 != 0));
    }
    if sensor_3950(link.pid) {
        if let Some(lod) = [10, 20, 7].get(usize::from(flags & 3).wrapping_sub(1)) {
            settings.push(Setting::choice(Key::Lod, *lod, &[7, 10, 20]));
        }
    } else if (1..=11).contains(&data[61]) {
        settings.push(Setting::range(Key::Lod, i32::from(data[61]) + 6, 7, 17, 1));
    }
    let dpi = dpi(link)?;
    settings.push(Setting::range(
        Key::ActiveDpi,
        i32::from(dpi[1]),
        0,
        i32::from(dpi[4]) - 1,
        1,
    ));
    let (min, max, step) = if sensor_3950(link.pid) {
        (50, 42000, 50)
    } else {
        (1, 50000, 1)
    };
    for i in 0..dpi[4] {
        let offset = 2 * usize::from(i);
        settings.push(Setting::range(
            Key::DpiX(i),
            i32::from(word(&dpi, 5 + offset)),
            min,
            max,
            step,
        ));
        settings.push(Setting::range(
            Key::DpiY(i),
            i32::from(word(&dpi, 21 + offset)),
            min,
            max,
            step,
        ));
    }
    let mut buttons = Vec::with_capacity(5);
    for index in 0..5 {
        let id = button_id(index)?;
        let key = query::<63>(link, LONG, &[0x62, id], Some((1, id)), 7)?;
        buttons.push(decode_binding(index, key[3..7].try_into().unwrap()));
    }
    if let Some(dynamic) = dynamic_packet(link, profile)? {
        dynamic_settings(&dynamic, &mut settings);
    }
    if let Some(magnetic) = magnetic_packet(link)? {
        magnetic_settings(&magnetic, &mut settings);
        send::<20>(link, SHORT, &[0x69])?;
        if let Some(feedback) = reply(link, 0x69, None, 4, 180)?
            && feedback[3] <= 5
        {
            settings.push(Setting::range(TACTILE, i32::from(feedback[3]), 0, 5, 1));
        }
    }
    let mut firmware = version(link, false)?;
    if let Some(receiver) = receiver_version {
        firmware.push_str(t!(" / приёмник ", " / receiver "));
        firmware.push_str(&receiver);
    }
    Ok(State {
        battery: Some(data[19] & 127).filter(|level| *level <= 100),
        firmware,
        model: identify(link.vid, link.pid, 0xffc1, 1)
            .context(t!("Неизвестная модель KC2", "Unknown KC2 model"))?
            .name
            .to_owned(),
        settings,
        buttons,
        reset: true,
        macros: true,
        ..State::default()
    })
}

fn performance(link: &Link, key: Key, value: i32) -> Result<()> {
    let data = info(link)?;
    let flags = data[15];
    let old_sensor = sensor_3950(link.pid);
    let mut packet = [0; 20];
    packet[..12].copy_from_slice(&[
        0x42,
        if old_sensor { flags & 3 } else { 0 },
        if flags & 4 == 0 { 2 } else { 1 },
        if flags & 8 == 0 { 2 } else { 1 },
        if flags & 16 == 0 { 2 } else { 1 },
        0,
        1,
        1 + u8::from(flags & 128 != 0),
        1 + u8::from(data[52] == 1),
        2,
        data[55],
        if old_sensor { flags & 3 } else { data[61] },
    ]);
    let (offset, raw) = match key {
        Key::Lod if old_sensor => (
            1,
            match value {
                7 => 3,
                10 => 1,
                20 => 2,
                _ => bail!(t!(
                    "KC2: недопустимый LOD",
                    "KC2: Invalid lift-off distance"
                )),
            },
        ),
        Key::Lod if (7..=17).contains(&value) => (11, (value - 6) as u8),
        Key::Ripple | Key::AngleSnap | Key::MotionSync if (0..=1).contains(&value) => (
            match key {
                Key::Ripple => 2,
                Key::AngleSnap => 3,
                _ => 4,
            },
            2 - value as u8,
        ),
        Key::Performance if !sensor_mode(link.pid) && (0..=1).contains(&value) => {
            (7, 1 + value as u8)
        }
        Key::SensorMode if sensor_mode(link.pid) && matches!(value, 0 | 2) => {
            (7, 1 + u8::from(value == 2))
        }
        FPS if (0..=1).contains(&value) => (8, 1 + value as u8),
        Key::Rotation if (-90..=90).contains(&value) => (10, value as i8 as u8),
        _ => bail!(t!(
            "KC2: недопустимая настройка сенсора",
            "KC2: Invalid sensor setting"
        )),
    };
    packet[offset] = raw;
    if key == Key::Lod && old_sensor {
        packet[11] = raw;
    }
    link.send(SHORT, &packet)
}

fn macro_payload(id: u8, binding: &Macro) -> Result<Vec<u8>> {
    binding.validate()?;
    let count = binding.events.len();
    ensure!(
        count <= 127 && binding.repeats <= 250,
        t!(
            "KC2: макрос ограничен 127 событиями и 250 повторами",
            "KC2: Macros are limited to 127 events and 250 repeats"
        )
    );
    let mut packet = vec![0; 11 + 8 * count];
    packet[0] = 0x54;
    packet[1] = id;
    set_word(&mut packet, 3, (6 + 8 * count) as u16);
    packet[5] = 0xb1;
    let mode = match binding.playback {
        Playback::Count => 0,
        Playback::Held => 1,
        Playback::AnyKey => 2,
        Playback::SameKey => 3,
    };
    set_word(&mut packet, 6, (mode << 13) | u16::from(binding.repeats));
    packet[10] = (count * 2) as u8;
    for (event, record) in binding.events.iter().zip(packet[11..].chunks_exact_mut(8)) {
        let (kind, code) = if event.mouse {
            (8, 1 << (event.code - 1))
        } else if (224..=231).contains(&event.code) {
            (2, 1 << (event.code - 224))
        } else {
            (1, event.code)
        };
        record[1] = kind | (u8::from(event.down) << 7);
        record[2] = code;
        record[5] = 15;
        set_word(record, 6, event.delay_ms);
    }
    Ok(packet)
}

fn macro_fragment(index: usize, content: &[u8], more: bool) -> [u8; 63] {
    let mut packet = [0; 63];
    packet[0] = 0x71;
    packet[1] = (index as u8) << 2 | u8::from(more);
    packet[2] = content.len() as u8;
    packet[3..3 + content.len()].copy_from_slice(content);
    packet
}

fn bind(link: &Link, index: usize, binding: &Binding) -> Result<()> {
    let id = button_id(index)?;
    if let Binding::Macro(binding) = binding {
        let packet = macro_payload(id, binding)?;
        if packet.len() <= 62 {
            return link.send(LONG, &packet);
        }
        let chunks = packet.chunks(59);
        let count = chunks.len();
        for (i, chunk) in chunks.enumerate() {
            link.send(LONG, &macro_fragment(i, chunk, i + 1 < count))?;
            sleep(Duration::from_millis(50));
        }
        return Ok(());
    }
    let mut packet = [0; 63];
    packet[0] = 0x52;
    packet[1] = id;
    packet[3..7].copy_from_slice(&encode_binding(binding)?);
    link.send(LONG, &packet)
}

fn profile_command(link: &Link, command: u8, value: u8) -> Result<()> {
    send::<20>(link, SHORT, &[command, value])?;
    reply(link, 0xe4, Some((2, command)), 3, 1200)?.context(t!(
        "KC2: мышь не подтвердила смену настроек профиля",
        "KC2: The mouse did not confirm the changes to the profile settings"
    ))?;
    sleep(Duration::from_millis(500));
    Ok(())
}

pub fn write(link: &Link, change: &Change) -> Result<()> {
    let (key, value) = match change {
        Change::Set(key, value) => (*key, *value),
        Change::Bind(index, binding) => return bind(link, *index, binding),
        Change::Reset => return profile_command(link, 0x0f, 0xff),
        Change::Pair => bail!(t!(
            "KC2: сопряжение не поддерживается",
            "KC2: Pairing is not supported"
        )),
    };
    match key {
        Key::Profile if (0..=3).contains(&value) => profile_command(link, 0x0e, value as u8),
        Key::Rate => {
            let rate = RATES.iter().position(|r| *r == value).context(t!(
                "KC2: недопустимая частота опроса",
                "KC2: Invalid polling rate"
            ))? as u8;
            send::<20>(link, SHORT, &[0x41, rate, rate, 0, 1, 2, 3, 4, 5, 7, 6])
        }
        Key::Debounce if DEBOUNCE_MS.contains(&value) => send::<20>(
            link,
            SHORT,
            &[
                0x43,
                if value <= 2 {
                    value as u8 + 2
                } else {
                    value as u8
                },
            ],
        ),
        Key::Sleep if SLEEP_SECONDS.contains(&value) => {
            let minutes = (value / 60) as u8;
            send::<20>(link, SHORT, &[0x0a, 1, minutes, 0, minutes])
        }
        Key::ActiveDpi | Key::DpiX(_) | Key::DpiY(_) => {
            let mut data = dpi(link)?;
            data.resize(63, 0);
            data[0] = 0x48;
            match key {
                Key::ActiveDpi if (0..i32::from(data[4])).contains(&value) => {
                    data[1..4].fill(value as u8)
                }
                Key::DpiX(i) | Key::DpiY(i) if i < data[4] => {
                    let valid = if sensor_3950(link.pid) {
                        (50..=42000).contains(&value) && value % 50 == 0
                    } else {
                        (1..=50000).contains(&value)
                    };
                    ensure!(
                        valid,
                        t!("KC2: недопустимое значение DPI", "KC2: Invalid DPI value")
                    );
                    let start = if matches!(key, Key::DpiX(_)) { 5 } else { 21 };
                    set_word(&mut data, start + 2 * usize::from(i), value as u16);
                }
                _ => bail!(t!(
                    "KC2: ступень DPI недоступна",
                    "KC2: DPI level is unavailable"
                )),
            }
            link.send(LONG, &data)
        }
        Key::Lod
        | Key::Ripple
        | Key::AngleSnap
        | Key::MotionSync
        | Key::Performance
        | Key::SensorMode
        | Key::Rotation
        | FPS => performance(link, key, value),
        TACTILE if matches!(link.pid, 4165 | 6718) && (0..=5).contains(&value) => {
            let v = value as u8;
            send::<20>(link, SHORT, &[0x59, 6, v, v, v, v])
        }
        k if k == DYNAMIC || CURVE_SPEED.contains(&k) || CURVE_GAIN.contains(&k) => {
            dynamic_write(link, key, value)
        }
        k if TRIGGER.contains(&k) || QUICK.contains(&k) => magnetic_write(link, key, value),
        _ => bail!(t!(
            "KC2: настройка не поддерживается",
            "KC2: Setting is not supported"
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn binding_reports_distinguish_right_middle_and_modifier_only() {
        assert_eq!(button_id(1).unwrap(), 2);
        assert_eq!(button_id(2).unwrap(), 1);
        assert_eq!(decode_binding(1, [0; 4]), Binding::Mouse(2));
        let alt = Binding::Keyboard {
            modifiers: 64,
            code: 0,
        };
        assert_eq!(encode_binding(&alt).unwrap(), [2, 0, 230, 0]);
        assert_eq!(decode_binding(3, [2, 0, 230, 0]), alt);
        assert_eq!(decode_binding(3, [8, 7, 0, 62]), Binding::Media(551));
    }

    #[test]
    fn fragmented_macro_keeps_mouse_bit_and_full_delays() {
        let events = (0..8)
            .map(|i| Stroke {
                mouse: true,
                code: 4,
                down: i % 2 == 0,
                delay_ms: 0x1234,
            })
            .collect();
        let data = macro_payload(
            4,
            &Macro {
                playback: Playback::Count,
                repeats: 250,
                events,
            },
        )
        .unwrap();
        assert_eq!(&data[..11], &[0x54, 4, 0, 70, 0, 0xb1, 250, 0, 0, 0, 16]);
        assert_eq!(&data[11..19], &[0, 136, 8, 0, 0, 15, 0x34, 0x12]);
        let chunks: Vec<_> = data.chunks(59).collect();
        assert_eq!(&macro_fragment(0, chunks[0], true)[..3], &[0x71, 1, 59]);
        let second = macro_fragment(1, chunks[1], false);
        assert_eq!(&second[..3], &[0x71, 4, 16]);
        assert_eq!(&second[3..19], &data[59..]);
    }

    #[test]
    fn quick_trigger_changes_only_selected_channel() {
        let mut data = [0x55; 63];
        set_quick(&mut data, 24, 11);
        assert_eq!(&data[36..41], &[18, 55, 0, 55, 0]);
        assert_eq!(&data[14..19], &[0x55; 5]);
        set_quick(&mut data, 24, 0);
        assert_eq!(&data[36..41], &[2, 1, 0, 1, 0]);
    }
}
