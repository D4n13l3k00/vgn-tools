use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail, ensure};

use crate::core::{device::Link, model::*};

const REPORT: u8 = 32;
const HEADER: usize = 7;
const PAYLOAD: usize = 56;
const BUTTONS: usize = 6;
const STAGES: u8 = 6;
const MACRO_CHUNK: usize = PAYLOAD - 1;
const MACRO_SLOTS: usize = (PAYLOAD - 2) / 4; // Exclude opcode and directory length.
const MACRO_EVENTS: usize = 60;
const MACRO_MARKER: u8 = 119;

const DEVICE_INFO: u8 = 1;
const DONGLE_INFO: u8 = 4;
const GET_CONFIG: u8 = 8;
const GET_DPI: u8 = 9;
const GET_KEYS: u8 = 64;
const GET_MACRO: u8 = 65;
const RESET: u8 = 129;
const SET_CONFIG: u8 = 136;
const SET_DPI: u8 = 137;
const SET_KEYS: u8 = 192;
const SET_MACRO: u8 = 193;
const SET_MACRO_LOOP: u8 = 203;

const RATES: &[i32] = &[1000, 2000, 4000, 8000];
const LODS: &[i32] = &[7, 10, 20];
const SLEEP: &[i32] = &[30, 60, 120, 300, 600];
const DEBOUNCE: &[i32] = &[0, 1, 2, 4, 8, 10, 15, 20];
const MEDIA: &[(u8, u16)] = &[
    (168, 0x00e2),
    (169, 0x00e9),
    (170, 0x00ea),
    (171, 0x00b5),
    (172, 0x00b6),
    (173, 0x00b7),
    (174, 0x00cd),
    (175, 0x0183),
    (177, 0x018a),
    (178, 0x0192),
    (179, 0x0194),
    (180, 0x0221),
    (181, 0x0223),
    (182, 0x0224),
    (183, 0x0225),
    (184, 0x0226),
    (185, 0x0227),
    (186, 0x022a),
    (189, 0x006f),
    (190, 0x0070),
];

fn send(link: &Link, body: &[u8], part: u16, total: u16) -> Result<()> {
    ensure!(
        !body.is_empty() && body.len() <= PAYLOAD,
        t!(
            "King: неверная длина команды",
            "King: Invalid command length"
        )
    );
    let mut packet = [0; HEADER + PAYLOAD];
    packet[0] = 17;
    packet[2] = body.len() as u8;
    packet[3..5].copy_from_slice(&part.to_le_bytes());
    packet[5..7].copy_from_slice(&total.to_le_bytes());
    packet[HEADER..HEADER + body.len()].copy_from_slice(body);
    link.send(REPORT, &packet).with_context(|| {
        tf!(
            "King: отправка команды 0x{:02x}",
            "King: Sending command 0x{:02x}",
            body[0]
        )
    })
}

fn receive(link: &Link, opcode: u8, min: usize) -> Result<Vec<u8>> {
    let deadline = Instant::now() + Duration::from_secs(1);
    loop {
        let remaining = deadline.saturating_duration_since(Instant::now());
        ensure!(
            !remaining.is_zero(),
            "{}",
            tf!(
                "King не ответил на команду 0x{opcode:02x}",
                "King did not respond to command 0x{opcode:02x}"
            )
        );
        let (id, mut packet) = link
            .recv(remaining.as_millis().max(1) as i32)
            .with_context(|| {
                tf!(
                    "King: ожидание ответа на команду 0x{opcode:02x}",
                    "King: Waiting for a response to command 0x{opcode:02x}"
                )
            })?;
        if id != REPORT || packet.get(HEADER) != Some(&opcode) {
            continue;
        }
        ensure!(
            packet.len() >= HEADER + min,
            "{}",
            tf!(
                "King: неполный ответ на команду 0x{opcode:02x}",
                "King: Incomplete response to command 0x{opcode:02x}"
            )
        );
        packet.drain(..HEADER);
        packet.truncate(PAYLOAD);
        return Ok(packet);
    }
}

fn exchange(link: &Link, body: &[u8], min: usize) -> Result<Vec<u8>> {
    send(link, body, 1, 1)?;
    receive(link, body[0], min)
}

fn config(link: &Link) -> Result<Vec<u8>> {
    let mut request = [0; 40];
    request[0] = GET_CONFIG;
    exchange(link, &request, 41)
}

fn is_wired(cfg: &[u8]) -> bool {
    cfg[8] & 2 == 0
}

fn version(link: &Link, command: u8) -> Result<[u8; 3]> {
    let reply = exchange(link, &[command], 8)?;
    Ok([reply[7], reply[6], reply[5]])
}

fn dpi(link: &Link) -> Result<Vec<u8>> {
    let mut request = [0; PAYLOAD];
    request[0] = GET_DPI;
    let reply = exchange(link, &request, 3)?;
    ensure!(
        (1..=STAGES).contains(&reply[1]),
        "{}",
        tf!(
            "King: неверное число уровней DPI: {}",
            "King: Invalid number of DPI levels: {}",
            reply[1]
        )
    );
    ensure!(
        (1..=reply[1]).contains(&reply[2]),
        "{}",
        tf!(
            "King: неверный активный уровень DPI: {}",
            "King: Invalid active DPI level: {}",
            reply[2]
        )
    );
    ensure!(
        reply.len() >= dpi_offset(reply[1]),
        t!("King: неполная таблица DPI", "King: Incomplete DPI table")
    );
    Ok(reply)
}

fn dpi_offset(stage: u8) -> usize {
    3 + usize::from(stage) * 7
}

fn keys(link: &Link) -> Result<[Option<[u8; 2]>; BUTTONS]> {
    let mut request = [0; PAYLOAD];
    request[..4].copy_from_slice(&[GET_KEYS, 0, BUTTONS as u8, 0]);
    for i in 0..BUTTONS {
        request[5 + 4 * i] = (i + 1) as u8;
    }
    let reply = exchange(link, &request, 4 + 4 * BUTTONS)?;
    let mut keys = [None; BUTTONS];
    for row in reply[4..4 + 4 * BUTTONS].chunks_exact(4) {
        if row[1] == 0 {
            continue;
        }
        let key = keys.get_mut(usize::from(row[1] - 1)).context(t!(
            "King: неверный номер кнопки",
            "King: Invalid button number"
        ))?;
        ensure!(
            key.is_none(),
            "{}",
            tf!(
                "King: номер кнопки {} повторяется",
                "King: Duplicate button number {}",
                row[1]
            )
        );
        *key = Some([row[2], row[3]]);
    }
    Ok(keys)
}

fn decode_key([code, mode]: [u8; 2]) -> Binding {
    if mode == 0 {
        if let Some(&(_, usage)) = MEDIA.iter().find(|&&(raw, _)| raw == code) {
            return Binding::Media(usage);
        }
    }
    match (code, mode) {
        (_, MACRO_MARKER) => Binding::Unknown(format!("Макрос {code} (режим повтора неизвестен)")),
        (1, 0) => Binding::Disabled,
        (209..=213, 0) => Binding::Mouse(code - 208),
        (214, 0) => Binding::DpiCycle,
        (221, 0) => Binding::DpiUp,
        (222, 0) => Binding::DpiDown,
        (218, 0) => Binding::WheelUp,
        (217, 0) => Binding::WheelDown,
        (219, 0) => Binding::WheelLeft,
        (220, 0) => Binding::WheelRight,
        (215..=216, 0) => Binding::Unknown(format!("Действие King 0x{code:02x}")),
        (4..=164 | 176..=221 | 224..=231, 0 | 128..=143) => Binding::Keyboard {
            modifiers: mode & 15,
            code,
        },
        _ => Binding::Unknown(format!("Код кнопки King {code:02x}/{mode:02x}")),
    }
}

fn encode_key(binding: &Binding) -> Result<[u8; 2]> {
    Ok(match *binding {
        Binding::Mouse(n @ 1..=5) => [208 + n, 0],
        Binding::DpiCycle => [214, 0],
        Binding::DpiUp => [221, 0],
        Binding::DpiDown => [222, 0],
        Binding::WheelUp => [218, 0],
        Binding::WheelDown => [217, 0],
        Binding::WheelLeft => [219, 0],
        Binding::WheelRight => [220, 0],
        Binding::Disabled => [1, 0],
        Binding::Keyboard { modifiers, code } => {
            ensure!(
                modifiers & !15 == 0,
                t!(
                    "King: в сочетаниях работают только левые модификаторы",
                    "King: Only left-side modifiers work in shortcuts"
                )
            );
            let raw = [code, 128 | modifiers];
            ensure!(
                decode_key(raw) == *binding,
                "{}",
                tf!(
                    "King не поддерживает клавишу {code}",
                    "King does not support key {code}"
                )
            );
            raw
        }
        Binding::Media(usage) => [
            MEDIA
                .iter()
                .find(|&&(_, id)| id == usage)
                .with_context(|| {
                    tf!(
                        "King не поддерживает медиакоманду 0x{usage:04x}",
                        "King does not support media command 0x{usage:04x}"
                    )
                })?
                .0,
            0,
        ],
        _ => bail!(
            "{}",
            tf!(
                "King не поддерживает назначение {binding:?}",
                "King does not support the assignment {binding:?}"
            )
        ),
    })
}

pub(crate) fn supports_action(binding: &Binding) -> bool {
    encode_key(binding).is_ok()
}

fn set_key(link: &Link, button: u8, raw: [u8; 2]) -> Result<()> {
    send(link, &[SET_KEYS, 0, 1, 0, 0, button, raw[0], raw[1]], 1, 1)?;
    std::thread::sleep(Duration::from_millis(40));
    let got = keys(link)?[usize::from(button - 1)].context(t!(
        "King не вернула данные изменённой кнопки",
        "King did not return data for the changed button"
    ))?;
    ensure!(
        got == raw || (raw[1] == 128 && got == [raw[0], 0] && decode_key(got) == decode_key(raw)),
        t!(
            "King не применила назначение кнопки",
            "King did not apply the button assignment"
        )
    );
    Ok(())
}

pub fn active_dpi(link: &Link) -> Result<u8> {
    Ok(dpi(link)?[2] - 1)
}

pub fn power(link: &Link) -> Result<(Option<u8>, bool)> {
    let level = config(link)?[9];
    Ok(((level <= 100).then_some(level), false))
}

pub fn read(link: &Link) -> Result<State> {
    let cfg = config(link)?;
    let wired = is_wired(&cfg);
    let first = version(link, DEVICE_INFO)?;
    let table = dpi(link)?;
    let matrix = keys(link)?;
    let (device, dongle) = if wired {
        (first, None)
    } else {
        (version(link, DONGLE_INFO)?, Some(first))
    };
    let [major, minor, patch] = device;
    let mut firmware = format!("{major}.{minor}.{patch}");
    if let Some([a, b, c]) = dongle {
        firmware.push_str(&format!(" / RX {a}.{b}.{c}"));
    }
    let rate = cfg[if wired { 1 } else { 3 }];
    let rate = *RATES.get(usize::from(rate.wrapping_sub(4))).context(t!(
        "King: неизвестный код частоты опроса",
        "King: Unknown polling rate code"
    ))?;
    let lod = *LODS.get(usize::from(cfg[13])).context(t!(
        "King: неизвестный код высоты отрыва",
        "King: Unknown lift-off distance code"
    ))?;
    let flags = cfg[12];
    let mut settings = vec![
        Setting::choice(Key::Rate, rate, RATES),
        Setting::choice(Key::Lod, lod, LODS),
        Setting::choice(Key::Sleep, i32::from(cfg[11]) * 30, SLEEP),
        Setting::choice(Key::Debounce, i32::from(cfg[7]), DEBOUNCE),
        Setting::toggle(Key::Ripple, flags & 1 != 0),
        Setting::toggle(Key::AngleSnap, flags & 2 != 0),
        Setting::toggle(Key::MotionSync, flags & 4 != 0),
        Setting::toggle(Key::Performance, flags & 8 != 0),
        Setting::range(Key::DpiCount, i32::from(table[1]), 1, i32::from(STAGES), 1),
        Setting::range(
            Key::ActiveDpi,
            i32::from(table[2] - 1),
            0,
            i32::from(table[1] - 1),
            1,
        ),
    ];
    for stage in 0..table[1] {
        let i = dpi_offset(stage);
        let value = u16::from_le_bytes([table[i], table[i + 1]]);
        settings.push(Setting::range(
            Key::DpiX(stage),
            i32::from(value),
            50,
            42_000,
            50,
        ));
    }
    let macros = device != [3, 2, 9] && matrix.iter().all(Option::is_some);
    let buttons = matrix
        .into_iter()
        .map(|raw| {
            raw.map(decode_key)
                .unwrap_or_else(|| Binding::Unknown("King: данные кнопки отсутствуют".into()))
        })
        .collect();
    Ok(State {
        battery: (cfg[9] <= 100).then_some(cfg[9]),
        model: "VGN Dragonfly King".into(),
        firmware,
        settings,
        buttons,
        reset: true,
        macros,
        ..State::default()
    })
}

fn option(values: &[i32], value: i32) -> Result<u8> {
    values
        .iter()
        .position(|&n| n == value)
        .map(|i| i as u8)
        .with_context(|| {
            tf!(
                "King не поддерживает значение {value}",
                "King does not support the value {value}"
            )
        })
}

fn set_config(link: &Link, key: Key, value: i32) -> Result<()> {
    let mut cfg = config(link)?;
    let (index, new) = match key {
        Key::Rate => (
            if is_wired(&cfg) { 1 } else { 3 },
            4 + option(RATES, value)?,
        ),
        Key::Lod => (13, option(LODS, value)?),
        Key::Sleep => {
            option(SLEEP, value)?;
            (11, (value / 30) as u8)
        }
        Key::Debounce => {
            option(DEBOUNCE, value)?;
            (7, value as u8)
        }
        Key::Ripple | Key::AngleSnap | Key::MotionSync | Key::Performance => {
            ensure!(
                value == 0 || value == 1,
                t!("King: неверный флаг сенсора", "King: Invalid sensor flag")
            );
            let mask = match key {
                Key::Ripple => 1,
                Key::AngleSnap => 2,
                Key::MotionSync => 4,
                _ => 8,
            };
            (12, (cfg[12] & !mask) | if value == 1 { mask } else { 0 })
        }
        _ => bail!(
            "{}",
            tf!(
                "King не поддерживает настройку {}",
                "King does not support the setting {}",
                key.label()
            )
        ),
    };
    if cfg[index] != new {
        cfg[0] = SET_CONFIG;
        cfg[index] = new;
        let reply = exchange(link, &cfg[..41], 41)?;
        ensure!(
            reply[index] == new,
            "{}",
            tf!(
                "King не применила настройку {}",
                "King did not apply the setting {}",
                key.label()
            )
        );
    }
    Ok(())
}

fn set_dpi(link: &Link, key: Key, value: i32) -> Result<()> {
    let mut table = dpi(link)?;
    let count = table[1];
    let offset;
    let size;
    match key {
        Key::DpiCount => {
            ensure!(
                (1..=i32::from(STAGES)).contains(&value),
                t!(
                    "King: неверное число уровней DPI",
                    "King: Invalid number of DPI levels"
                )
            );
            let count = value as u8;
            ensure!(
                table.len() >= dpi_offset(count),
                t!(
                    "King не вернула новые уровни DPI",
                    "King did not return the new DPI levels"
                )
            );
            table[1] = count;
            table[2] = table[2].min(count);
            offset = 1;
            size = 2;
        }
        Key::ActiveDpi => {
            ensure!(
                (0..i32::from(count)).contains(&value),
                t!("King: неверный уровень DPI", "King: Invalid DPI level")
            );
            table[2] = value as u8 + 1;
            offset = 2;
            size = 1;
        }
        Key::DpiX(stage) => {
            ensure!(
                stage < count,
                t!("King: неверный уровень DPI", "King: Invalid DPI level")
            );
            ensure!(
                (50..=42_000).contains(&value) && value % 50 == 0,
                t!("King: недопустимое значение DPI", "King: Invalid DPI value")
            );
            let bytes = (value as u16).to_le_bytes();
            offset = dpi_offset(stage);
            table[offset..offset + 2].copy_from_slice(&bytes);
            table[offset + 2..offset + 4].copy_from_slice(&bytes);
            size = 4;
        }
        _ => bail!(
            "{}",
            tf!(
                "King не поддерживает настройку DPI {}",
                "King does not support the DPI setting {}",
                key.label()
            )
        ),
    }
    table[0] = SET_DPI;
    let changed = offset..offset + size;
    let reply = exchange(link, &table, changed.end)?;
    ensure!(
        reply[changed.clone()] == table[changed],
        "{}",
        tf!(
            "King не применила настройку DPI {}",
            "King did not apply the DPI setting {}",
            key.label()
        )
    );
    Ok(())
}

fn encode_stroke(stroke: &Stroke) -> Result<[u8; 4]> {
    let [hi, lo] = stroke.delay_ms.max(1).to_be_bytes();
    let up = if stroke.down { 0 } else { 128 };
    if stroke.mouse {
        ensure!(
            (1..=5).contains(&stroke.code),
            t!(
                "King: неверная кнопка мыши в макросе",
                "King: Invalid mouse button in macro"
            )
        );
        Ok([up | 32, hi, lo, 1 << (stroke.code - 1)])
    } else {
        ensure!(
            matches!(stroke.code, 4..=164 | 176..=221 | 224..=231),
            t!(
                "King: неверная клавиша в макросе",
                "King: Invalid key in macro"
            )
        );
        Ok([up, hi, lo, stroke.code])
    }
}

fn macro_directory(bytes: &[u8]) -> Result<Vec<std::ops::Range<usize>>> {
    ensure!(
        !bytes.is_empty() && bytes[0] % 4 == 0,
        t!(
            "King: неверный размер каталога макросов",
            "King: Invalid macro directory size"
        )
    );
    let size = usize::from(bytes[0]);
    ensure!(
        size <= 4 * MACRO_SLOTS && bytes.len() > size,
        t!(
            "King: каталог макросов не помещается в ответ",
            "King: The macro directory does not fit in the response"
        )
    );
    let mut next = size;
    let mut entries = Vec::with_capacity(size / 4);
    for row in bytes[1..size + 1].chunks_exact(4) {
        let start = usize::from(u16::from_le_bytes([row[0], row[1]]));
        let len = usize::from(u16::from_le_bytes([row[2], row[3]]));
        ensure!(
            start == next && len > 0,
            t!(
                "King: неверная запись в каталоге макросов",
                "King: Invalid macro directory entry"
            )
        );
        next = start + len;
        entries.push(start..next);
    }
    ensure!(
        next <= usize::from(u16::MAX),
        t!(
            "King: смещение в таблице макросов превышает 16 бит",
            "King: Macro table offset exceeds 16 bits"
        )
    );
    Ok(entries)
}

fn read_macros(link: &Link) -> Result<Vec<Vec<u8>>> {
    let mut request = [0; PAYLOAD];
    request[0] = GET_MACRO;
    let directory = exchange(link, &request, 2)?;
    let entries = macro_directory(&directory[1..])?;
    let Some(last) = entries.last() else {
        return Ok(Vec::new());
    };
    let size = last.end;
    let parts = size.div_ceil(MACRO_CHUNK) as u16;
    let mut data = Vec::with_capacity(size);
    while data.len() < size {
        let len = (size - data.len()).min(MACRO_CHUNK);
        // Unlike the upload header, the read header carries this chunk's length.
        send(link, &request[..len], len as u16, parts)?;
        let reply = receive(link, GET_MACRO, 1 + len)?;
        data.extend_from_slice(&reply[1..1 + len]);
    }
    let dir_size = 4 * entries.len();
    ensure!(
        data[..dir_size] == directory[2..2 + dir_size],
        t!(
            "King: таблица макросов не совпадает с каталогом",
            "King: The macro table does not match the directory"
        )
    );
    entries
        .into_iter()
        .map(|entry| {
            let raw = &data[entry];
            let name_end = 1 + usize::from(raw[0]);
            ensure!(
                raw.len() >= name_end && (raw.len() - name_end) % 4 == 0,
                t!(
                    "King: повреждена запись макроса",
                    "King: Corrupt macro record"
                )
            );
            Ok(raw.to_vec())
        })
        .collect()
}

fn upload_macros(link: &Link, entries: &[Vec<u8>]) -> Result<()> {
    let mut offset = 4 * entries.len();
    let len = offset + entries.iter().map(Vec::len).sum::<usize>();
    ensure!(
        len <= usize::from(u16::MAX),
        t!(
            "King: смещение в таблице макросов превышает 16 бит",
            "King: Macro table offset exceeds 16 bits"
        )
    );
    let mut table = Vec::with_capacity(len);
    for entry in entries {
        table.extend_from_slice(&(offset as u16).to_le_bytes());
        table.extend_from_slice(&(entry.len() as u16).to_le_bytes());
        offset += entry.len();
    }
    for entry in entries {
        table.extend_from_slice(entry);
    }
    let parts = table.len().div_ceil(MACRO_CHUNK) as u16;
    let mut packet = [0; PAYLOAD];
    packet[0] = SET_MACRO;
    for (i, chunk) in table.chunks(MACRO_CHUNK).enumerate() {
        packet[1..1 + chunk.len()].copy_from_slice(chunk);
        send(link, &packet[..1 + chunk.len()], i as u16 + 1, parts)?;
        std::thread::sleep(Duration::from_millis(50));
    }
    std::thread::sleep(Duration::from_millis(30));
    Ok(())
}

fn bind_macro(link: &Link, button: u8, program: &Macro) -> Result<()> {
    ensure!(
        (1..=250).contains(&program.repeats),
        t!(
            "King: задайте от 1 до 250 повторов",
            "King: Set 1 to 250 repeats"
        )
    );
    ensure!(
        (1..=MACRO_EVENTS).contains(&program.events.len()),
        "{}",
        tf!(
            "King: в макросе должно быть от 1 до {MACRO_EVENTS} событий",
            "King: A macro must contain 1 to {MACRO_EVENTS} events"
        )
    );
    let name = b"VGN Tools";
    let mut entry = Vec::with_capacity(1 + name.len() + 4 * program.events.len());
    entry.push(name.len() as u8);
    entry.extend_from_slice(name);
    for stroke in &program.events {
        entry.extend_from_slice(&encode_stroke(stroke)?);
    }
    let wired = is_wired(&config(link)?);
    ensure!(
        version(link, if wired { DEVICE_INFO } else { DONGLE_INFO })? != [3, 2, 9],
        t!(
            "Прошивка King 3.2.9 не позволяет задать число повторов",
            "King firmware 3.2.9 does not let you set the repeat count"
        )
    );
    let keys = keys(link)?;
    ensure!(
        keys.iter().all(Option::is_some),
        t!(
            "King: не все кнопки прочитаны. Менять макросы небезопасно",
            "King: Some button assignments could not be read. Changing macros is unsafe"
        )
    );
    let mut entries = read_macros(link)?;
    ensure!(
        keys.iter()
            .flatten()
            .all(|&[slot, mode]| mode != MACRO_MARKER || (slot as usize) < entries.len()),
        t!(
            "King: кнопки ссылаются на макросы за пределами таблицы",
            "King: Button assignments refer to macros outside the table"
        )
    );
    let slot = if let Some(existing) = entries
        .iter()
        .position(|other| other[1 + usize::from(other[0])..] == entry[1 + name.len()..])
    {
        existing
    } else {
        let slot = entries.len();
        ensure!(
            slot < MACRO_SLOTS,
            t!(
                "King: нет свободной ячейки для макроса",
                "King: No free macro slot"
            )
        );
        entries.push(entry);
        upload_macros(link, &entries)?;
        ensure!(
            read_macros(link)? == entries,
            t!(
                "King не сохранила таблицу макросов",
                "King did not save the macro table"
            )
        );
        slot
    } as u8;
    let (mode, count) = match program.playback {
        Playback::Count => (1, program.repeats),
        Playback::Held => (2, 0),
        Playback::SameKey => (3, 0),
        Playback::AnyKey => (4, 0),
    };
    send(
        link,
        &[
            SET_MACRO_LOOP,
            0,
            1,
            0,
            0,
            button,
            slot,
            MACRO_MARKER,
            mode,
            count,
            0,
            0,
        ],
        1,
        1,
    )?;
    std::thread::sleep(Duration::from_millis(50));
    set_key(link, button, [slot, MACRO_MARKER])
}

pub fn write(link: &Link, change: &Change) -> Result<()> {
    match change {
        Change::Set(key @ (Key::DpiCount | Key::ActiveDpi | Key::DpiX(_)), value) => {
            set_dpi(link, *key, *value)
        }
        Change::Set(key, value) => set_config(link, *key, *value),
        Change::Bind(button, binding) => {
            ensure!(
                *button < BUTTONS,
                t!("King: неверный номер кнопки", "King: Invalid button number")
            );
            let button = *button as u8 + 1;
            match binding {
                Binding::Macro(program) => bind_macro(link, button, program),
                _ => set_key(link, button, encode_key(binding)?),
            }
        }
        Change::Reset => {
            let mut command = [0; 41];
            command[..8].copy_from_slice(&[RESET, 0, 1, 1, 1, 0, 3, 0]);
            send(link, &command, 1, 1)?;
            if link.receiver {
                std::thread::sleep(Duration::from_millis(4500));
            }
            Ok(())
        }
        Change::Pair => bail!(t!(
            "King не поддерживает сопряжение по HID",
            "King does not support pairing over HID"
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shortcut_mode_distinguishes_overlapping_consumer_and_keyboard_codes() {
        let keyboard = Binding::Keyboard {
            modifiers: 2,
            code: 189,
        };
        assert_eq!(decode_key(encode_key(&keyboard).unwrap()), keyboard);
        assert_eq!(decode_key([189, 0]), Binding::Media(0x006f));
        assert!(
            encode_key(&Binding::Keyboard {
                modifiers: 32,
                code: 4
            })
            .is_err()
        );
    }

    #[test]
    fn macro_releases_keep_the_high_delay_byte_and_mouse_mask() {
        let stroke = Stroke {
            mouse: true,
            code: 4,
            down: false,
            delay_ms: 0x1234,
        };
        assert_eq!(encode_stroke(&stroke).unwrap(), [0xa0, 0x12, 0x34, 8]);
    }

    #[test]
    fn macro_directory_requires_nonoverlapping_contiguous_entries() {
        assert_eq!(
            macro_directory(&[8, 8, 0, 7, 0, 15, 0, 1, 0]).unwrap(),
            vec![8..15, 15..16]
        );
        assert!(macro_directory(&[8, 8, 0, 7, 0, 14, 0, 1, 0]).is_err());
        assert!(macro_directory(&[8, 8, 0, 7, 0]).is_err());
    }
}
