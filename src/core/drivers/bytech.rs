use crate::core::{device::Link, model::*};
use anyhow::{Context, Result, bail, ensure};
use std::time::{Duration, Instant};

const REPORT: u8 = 8;
const TIMEOUT: Duration = Duration::from_secs(2);
const MAX_PACKETS: usize = 0xfff;
const RATES: [i32; 7] = [125, 250, 500, 1000, 2000, 4000, 8000];
const SLEEP: &[i32] = &[0, 10, 30, 60, 120, 300, 600];
const DPI_ROWS: usize = 7;
const DPI_SIZE: usize = DPI_ROWS * 7;
const SEPARATE_DPI: Key = Key::Extra("Раздельные DPI по осям");
const AUTO_DEBOUNCE: Key = Key::Extra("Автоматическое подавление дребезга");
const MACRO_KEY: u8 = 3;
const MACRO_REPEAT: u8 = 1;

fn checksum(data: &[u8]) -> u8 {
    !data
        .iter()
        .fold(REPORT, |sum, &byte| sum.wrapping_add(byte))
}

fn response(link: &Link, command: [u8; 2], deadline: Instant) -> Result<Vec<u8>> {
    loop {
        let remaining = deadline.saturating_duration_since(Instant::now());
        ensure!(
            !remaining.is_zero(),
            t!(
                "Истекло время ожидания ответа Bytech",
                "Timed out waiting for a Bytech response"
            )
        );
        let (id, data) = link.recv(remaining.as_millis().max(1) as i32)?;
        if id == REPORT && data.starts_with(&command) {
            return Ok(data);
        }
    }
}

fn short_frame(buffer: &mut [u8], command: [u8; 2], data: &[u8]) {
    buffer[..4].copy_from_slice(&[command[0], command[1], 0, data.len() as u8]);
    buffer[4..4 + data.len()].copy_from_slice(data);
    buffer[4 + data.len()] = checksum(&buffer[..4 + data.len()]);
}

fn long_frame(buffer: &mut [u8], command: [u8; 2], total: usize, index: usize, data: &[u8]) {
    buffer[..7].copy_from_slice(&[
        command[0],
        command[1],
        0x10,
        total as u8,
        index as u8,
        ((total >> 8) << 4 | index >> 8) as u8,
        data.len() as u8,
    ]);
    buffer[7..7 + data.len()].copy_from_slice(data);
    buffer[7 + data.len()] = checksum(&buffer[..7 + data.len()]);
}

enum Reply<'a> {
    Ack,
    Short(&'a [u8]),
    Long {
        total: usize,
        index: usize,
        data: &'a [u8],
    },
}

fn parse_reply(frame: &[u8]) -> Result<Reply<'_>> {
    let long = frame.get(2).context(t!(
        "Короткий заголовок Bytech",
        "Bytech header is too short"
    ))? & 0x10
        != 0;
    let header = if long { 7 } else { 4 };
    let len = *frame.get(header - 1).context(t!(
        "Короткий заголовок Bytech",
        "Bytech header is too short"
    ))?;
    if len & 0x80 != 0 {
        let status = *frame.get(header).context(t!(
            "Нет статуса команды Bytech",
            "Bytech command status is missing"
        ))?;
        ensure!(
            status == 0,
            "{}",
            tf!(
                "Устройство Bytech отклонило команду: {status:#04x}",
                "The Bytech device rejected the command: {status:#04x}"
            )
        );
        return Ok(Reply::Ack);
    }
    let data = frame
        .get(header..header + usize::from(len))
        .context(t!("Неполный ответ Bytech", "Incomplete Bytech response"))?;
    if long {
        let total = usize::from(frame[3]) | (usize::from(frame[5] & 0xf0) << 4);
        let index = usize::from(frame[4]) | (usize::from(frame[5] & 0x0f) << 8);
        ensure!(
            total > 0 && index < total,
            t!(
                "Неверная нумерация фрагмента Bytech",
                "Invalid Bytech fragment number"
            )
        );
        Ok(Reply::Long { total, index, data })
    } else {
        Ok(Reply::Short(data))
    }
}

struct Session<'a> {
    link: &'a Link,
    report_len: usize,
}

impl<'a> Session<'a> {
    fn open(link: &'a Link) -> Result<Self> {
        let command = [0xfd, 0];
        let mut frame = [0; 14];
        frame[..2].copy_from_slice(&command);
        frame[2] = checksum(&command);
        link.send(REPORT, &frame)?;
        let data = response(link, command, Instant::now() + Duration::from_secs(1)).context(t!(
            "Устройство Bytech не ответило на запрос протокола",
            "The Bytech device did not respond to the protocol query"
        ))?;
        ensure!(
            data.len() >= 13 && data[12] == checksum(&data[..12]),
            t!(
                "Неверный ответ инициализации Bytech",
                "Invalid Bytech initialization response"
            )
        );
        // The negotiated packet size includes the HID report ID; Link supplies it.
        let size = usize::from(data[11]);
        ensure!(
            size >= 10,
            "{}",
            tf!(
                "Неверный размер пакета Bytech: {size}",
                "Invalid Bytech packet size: {size}"
            )
        );
        Ok(Self {
            link,
            report_len: size - 1,
        })
    }

    fn send_short(&self, command: [u8; 2], data: &[u8]) -> Result<()> {
        let mut frame = [0; 255];
        let frame = &mut frame[..self.report_len];
        short_frame(frame, command, data);
        self.link.send(REPORT, frame)
    }

    fn get(&self, command: [u8; 2], min_len: usize) -> Result<Vec<u8>> {
        self.get_data(command, min_len).with_context(|| {
            tf!(
                "Чтение Bytech {:02x}:{:02x}",
                "Reading Bytech {:02x}:{:02x}",
                command[0],
                command[1]
            )
        })
    }

    fn get_data(&self, command: [u8; 2], min_len: usize) -> Result<Vec<u8>> {
        let deadline = Instant::now() + TIMEOUT;
        self.send_short(command, &[])?;
        let mut data = response(self.link, command, deadline)?;
        let first = parse_reply(&data)?;
        let output = match first {
            Reply::Ack => Vec::new(),
            Reply::Short(payload) => {
                let size = payload.len();
                data.copy_within(4..4 + size, 0);
                data.truncate(size);
                data
            }
            Reply::Long {
                total,
                index: 0,
                data,
            } => {
                let mut output = data.to_vec();
                for index in 1..total {
                    let bytes = (index as u16).to_be_bytes();
                    self.send_short(command, if total > 255 { &bytes } else { &bytes[1..] })?;
                    let frame = response(self.link, command, deadline)?;
                    match parse_reply(&frame)? {
                        Reply::Long {
                            total: n,
                            index: i,
                            data,
                        } if n == total && i == index => {
                            output.extend_from_slice(data);
                        }
                        _ => bail!(
                            "{}",
                            tf!(
                                "Устройство Bytech вернуло неверный фрагмент {index}/{total}",
                                "The Bytech device returned an invalid fragment {index}/{total}"
                            )
                        ),
                    }
                }
                output
            }
            Reply::Long { .. } => bail!(t!(
                "Устройство Bytech не вернуло первый фрагмент",
                "The Bytech device did not return the first fragment"
            )),
        };
        ensure!(
            output.len() >= min_len,
            t!(
                "Недостаточно данных в ответе Bytech",
                "Not enough data in the Bytech response"
            )
        );
        Ok(output)
    }

    fn set(&self, command: [u8; 2], data: &[u8]) -> Result<()> {
        self.set_data(command, data).with_context(|| {
            tf!(
                "Запись Bytech {:02x}:{:02x}",
                "Writing Bytech {:02x}:{:02x}",
                command[0],
                command[1]
            )
        })
    }

    fn set_data(&self, command: [u8; 2], data: &[u8]) -> Result<()> {
        let deadline = Instant::now() + TIMEOUT;
        let ack = || -> Result<()> {
            let reply = response(self.link, command, deadline)?;
            ensure!(
                matches!(parse_reply(&reply)?, Reply::Ack),
                t!(
                    "Устройство Bytech не подтвердило запись",
                    "The Bytech device did not acknowledge the write"
                )
            );
            Ok(())
        };
        if data.len() <= (self.report_len - 5).min(127) {
            self.send_short(command, data)?;
            return ack();
        }
        let capacity = (self.report_len - 8).min(127);
        let total = data.len().div_ceil(capacity);
        ensure!(
            total <= MAX_PACKETS,
            "{}",
            tf!(
                "Слишком много фрагментов Bytech: {total}",
                "Too many Bytech fragments: {total}"
            )
        );
        let mut frame = [0; 255];
        let frame = &mut frame[..self.report_len];
        for (index, chunk) in data.chunks(capacity).enumerate() {
            frame.fill(0);
            long_frame(frame, command, total, index, chunk);
            self.link.send(REPORT, frame)?;
            ack()?;
        }
        Ok(())
    }
}

fn be16(data: &[u8], offset: usize) -> u16 {
    u16::from_be_bytes([data[offset], data[offset + 1]])
}

fn le16(data: &[u8], offset: usize) -> usize {
    usize::from(u16::from_le_bytes([data[offset], data[offset + 1]]))
}

fn model(pid: u16) -> Result<&'static str> {
    Ok(match pid {
        4147 | 6702 => "Dragonfly F1 V2 SE+",
        4158 | 6711 => "Dragonfly F1 V2 Pro+",
        4179 | 6724 => "Dragonfly M3 SE+",
        4185 | 6730 => "Dragonfly 3 Plus",
        _ => bail!(
            "{}",
            tf!(
                "Неизвестная модель Bytech: {pid:#06x}",
                "Unknown Bytech model: {pid:#06x}"
            )
        ),
    })
}

fn high_sensor(pid: u16) -> bool {
    matches!(pid, 4158 | 6711 | 4185 | 6730)
}

fn supports_long_range(pid: u16, receiver: bool) -> bool {
    receiver && high_sensor(pid)
}

fn supports_rotation(pid: u16) -> bool {
    matches!(pid, 4158 | 6711)
}

fn dpi_max(pid: u16) -> i32 {
    if high_sensor(pid) { 36000 } else { 12000 }
}

fn button_order(semantic: bool) -> [u8; 6] {
    // The logical back/forward order differs from the semantic key-ID order.
    if semantic {
        [2, 3, 4, 6, 5, 7]
    } else {
        [2, 3, 4, 5, 6, 7]
    }
}

fn mouse_code(code: u8) -> Option<u8> {
    match code {
        1..=3 => Some(code),
        4 => Some(5),
        5 => Some(4),
        _ => None,
    }
}

struct Buttons {
    semantic: bool,
    write_targets: Vec<u8>,
    records: Vec<(u8, [u8; 4])>,
}

impl Buttons {
    fn read(session: &Session<'_>, basic: &[u8]) -> Result<Self> {
        let semantic = basic.get(42).is_some_and(|&byte| byte != 0);
        let button_data = if semantic {
            session.get([88, 255], 25)?
        } else {
            session.get([35, 28], 20)?
        };
        let stride = if semantic { 5 } else { 4 };
        ensure!(
            button_data.len() % stride == 0,
            t!(
                "Неполное назначение кнопки Bytech",
                "Incomplete Bytech button assignment"
            )
        );
        let records = button_data
            .chunks_exact(stride)
            .enumerate()
            .map(|(index, record)| {
                if semantic {
                    (record[0], record[1..].try_into().unwrap())
                } else {
                    ((index + 2) as u8, record.try_into().unwrap())
                }
            })
            .collect::<Vec<_>>();
        let mut write_targets = Vec::new();
        for id in button_order(semantic) {
            let count = records.iter().filter(|(key, _)| *key == id).count();
            if id == 7 && (count == 0 || !semantic && basic[25] < 6) {
                continue;
            }
            ensure!(
                count == 1,
                "{}",
                tf!(
                    "Отсутствующее или повторное назначение кнопки Bytech: {id}",
                    "Missing or duplicate Bytech button assignment: {id}"
                )
            );
            write_targets.push(id);
        }
        Ok(Self {
            semantic,
            write_targets,
            records,
        })
    }

    fn binding(&self, id: u8) -> [u8; 4] {
        self.records.iter().find(|(key, _)| *key == id).unwrap().1
    }
}

fn parse_macro_table(data: &[u8]) -> Result<Vec<&[u8]>> {
    if data.is_empty() || data.iter().all(|&b| b == 0) {
        return Ok(Vec::new());
    }
    ensure!(
        data.len() >= 4,
        t!(
            "Неполный каталог макросов Bytech",
            "Incomplete Bytech macro directory"
        )
    );
    let header = le16(data, 0);
    ensure!(
        header >= 4 && header % 4 == 0 && header <= data.len(),
        t!(
            "Неверный заголовок макросов Bytech",
            "Invalid Bytech macro header"
        )
    );
    let mut previous_end = header;
    let mut records = Vec::with_capacity(header / 4);
    for i in (0..header).step_by(4) {
        let start = le16(data, i);
        let events_len = le16(data, i + 2);
        ensure!(
            start == previous_end && events_len % 4 == 0,
            t!(
                "Неверное смещение макроса Bytech",
                "Invalid Bytech macro offset"
            )
        );
        let name_len = usize::from(*data.get(start).context(t!(
            "Отсутствует имя макроса Bytech",
            "Bytech macro name is missing"
        ))?);
        let end = start + 1 + name_len + events_len;
        let body = data
            .get(start..end)
            .context(t!("Неполный макрос Bytech", "Incomplete Bytech macro"))?;
        records.push(body);
        previous_end = end;
    }
    ensure!(
        data[previous_end..].iter().all(|&b| b == 0),
        t!(
            "Неизвестные данные в каталоге макросов Bytech",
            "Unknown data in the Bytech macro directory"
        )
    );
    Ok(records)
}

fn macro_event(data: &[u8]) -> Option<Stroke> {
    let delay = u32::from_be_bytes([0, data[0] & 15, data[1], data[2]]);
    let (mouse, code) = match (data[0] >> 4) & 7 {
        0 => (false, data[3]),
        2 if matches!(data[3], 1 | 2 | 4 | 8 | 16) => (true, data[3].trailing_zeros() as u8 + 1),
        _ => return None,
    };
    Some(Stroke {
        mouse,
        code,
        down: data[0] & 128 == 0,
        delay_ms: delay.try_into().ok()?,
    })
}

fn decode_binding(raw: [u8; 4], macros: &[&[u8]]) -> Binding {
    let [kind, a, b, c] = raw;
    match kind {
        0 if c == 0 => Binding::Keyboard {
            modifiers: a,
            code: b,
        },
        1 if b == 1 => {
            if let Some(code) = mouse_code(a) {
                return Binding::Mouse(code);
            }
            Binding::Unknown(format!("Bytech {raw:02x?}"))
        }
        2 => Binding::Media(u16::from_be_bytes([b, c])),
        MACRO_KEY if matches!(a, MACRO_REPEAT | 2 | 4 | 8) && b > 0 => {
            let playback = match a {
                2 => Playback::AnyKey,
                4 => Playback::Held,
                8 => Playback::SameKey,
                _ => Playback::Count,
            };
            if let Some(&body) = macros.get(c as usize) {
                let start = 1 + usize::from(body[0]);
                if let Some(events) = body[start..]
                    .chunks_exact(4)
                    .map(macro_event)
                    .collect::<Option<Vec<_>>>()
                {
                    return Binding::Macro(Macro {
                        playback,
                        repeats: b,
                        events,
                    });
                }
            }
            Binding::Unknown(format!("Bytech {raw:02x?}"))
        }
        5 if a == 4 => Binding::DpiCycle,
        5 if a == 1 => Binding::DpiUp,
        5 if a == 2 => Binding::DpiDown,
        17 if a == 3 => Binding::ProfileCycle,
        255 => Binding::Disabled,
        _ => Binding::Unknown(format!("Bytech {raw:02x?}")),
    }
}

fn encode_binding(binding: &Binding, basic: &[u8]) -> Result<[u8; 4]> {
    Ok(match *binding {
        Binding::Mouse(code) => [
            1,
            mouse_code(code).context(t!("Неизвестный код мыши", "Unknown mouse button code"))?,
            1,
            50,
        ],
        Binding::Keyboard { modifiers, code } => [0, modifiers, code, 0],
        Binding::Media(code) => {
            let [high, low] = code.to_be_bytes();
            [2, 0, high, low]
        }
        Binding::DpiUp => [5, 1, 0, 0],
        Binding::DpiDown => [5, 2, 0, 0],
        Binding::DpiCycle => [5, 4, 0, 0],
        Binding::ProfileCycle if basic.get(43).is_some_and(|&byte| byte & 1 != 0) => [17, 3, 0, 0],
        Binding::Disabled => [255, 0, 0, 0],
        _ => bail!(
            "{}",
            tf!(
                "Назначение {binding:?} не поддерживается Bytech",
                "Bytech does not support the assignment {binding:?}"
            )
        ),
    })
}

fn encode_macro_body(m: &Macro) -> Vec<u8> {
    // Macro records begin with the byte length of the name, which may be empty.
    let mut body = Vec::with_capacity(1 + m.events.len() * 4);
    body.push(0);
    for event in &m.events {
        let [high, low] = event.delay_ms.to_be_bytes();
        body.extend_from_slice(&[
            (u8::from(!event.down) << 7) | (u8::from(event.mouse) << 5),
            high,
            low,
            if event.mouse {
                1 << (event.code - 1)
            } else {
                event.code
            },
        ]);
    }
    body
}

fn encode_macro_table(records: &[&[u8]], capacity: usize) -> Result<Vec<u8>> {
    let header = records.len() * 4;
    let bytes = header + records.iter().map(|body| body.len()).sum::<usize>();
    ensure!(
        bytes <= capacity && bytes <= usize::from(u16::MAX),
        t!(
            "Недостаточно памяти для макроса Bytech",
            "Not enough memory for the Bytech macro"
        )
    );
    let mut output = Vec::with_capacity(bytes);
    let mut offset = header;
    for body in records {
        let events_len = body.len() - 1 - usize::from(body[0]);
        output.extend_from_slice(&(offset as u16).to_le_bytes());
        output.extend_from_slice(&(events_len as u16).to_le_bytes());
        offset += body.len();
    }
    for body in records {
        output.extend_from_slice(body);
    }
    Ok(output)
}

fn write_binding(session: &Session<'_>, button: usize, binding: &Binding) -> Result<()> {
    let basic = session.get([1, 1], 26)?;
    let buttons = Buttons::read(session, &basic)?;
    let &id = buttons
        .write_targets
        .get(button)
        .context(t!("Кнопка Bytech не найдена", "Bytech button not found"))?;
    let command = [if buttons.semantic { 89 } else { 36 }, id];
    if let Binding::Macro(m) = binding {
        m.validate()?;
        let capacity = usize::from(be16(&basic, 22));
        ensure!(
            capacity > 0 && m.events.len() <= capacity / 4,
            t!(
                "Недостаточно памяти для макроса Bytech",
                "Not enough memory for the Bytech macro"
            )
        );
        let saved = session.get([65, 0], 0)?;
        let mut records = parse_macro_table(&saved)?;
        let body = encode_macro_body(m);
        let candidate = records.iter().take(256).position(|record| {
            let actions = 1 + usize::from(record[0]);
            record[actions..] == body[1..]
        });
        let slot = if let Some(slot) = candidate {
            slot
        } else {
            // Other profiles can still reference existing slots.
            let slot = records.len();
            ensure!(
                slot < 256,
                t!(
                    "Нет свободной ячейки макроса Bytech",
                    "No free Bytech macro slot"
                )
            );
            records.push(&body);
            session.set([66, 0], &encode_macro_table(&records, capacity)?)?;
            slot
        };
        let mode = match m.playback {
            Playback::Count => MACRO_REPEAT,
            Playback::AnyKey => 2,
            Playback::Held => 4,
            Playback::SameKey => 8,
        };
        session.set(command, &[MACRO_KEY, mode, m.repeats, slot as u8])
    } else {
        session.set(command, &encode_binding(binding, &basic)?)
    }
}

fn dpi_offsets(stage: u8) -> Result<(usize, usize, usize)> {
    let stage = usize::from(stage);
    ensure!(
        stage < DPI_ROWS,
        t!(
            "Неверный номер ступени DPI Bytech",
            "Invalid Bytech DPI level number"
        )
    );
    Ok((
        2 * stage,
        2 * DPI_ROWS + 2 * stage,
        4 * DPI_ROWS + 3 * stage,
    ))
}

pub fn active_dpi(link: &Link) -> Result<u8> {
    let value = Session::open(link)?.get([33, 3], 1)?[0];
    let active = value >> 4;
    ensure!(
        (1..=value & 15).contains(&active),
        t!("Неверный уровень DPI", "Invalid DPI level")
    );
    Ok(active - 1)
}

pub fn power(link: &Link) -> Result<(Option<u8>, bool)> {
    let status = Session::open(link)?.get([2, 0], 4)?;
    if link.receiver && status[1] != 1 {
        return Ok((None, false));
    }
    Ok(decode_power(status[2]))
}

fn decode_power(status: u8) -> (Option<u8>, bool) {
    let level = status & 0x7f;
    ((level <= 100).then_some(level), status & 0x80 != 0)
}

pub fn read(link: &Link) -> Result<State> {
    let name = model(link.pid)?;
    let session = Session::open(link)?;
    let dongle = if link.receiver {
        Some(session.get([1, 2], 2)?)
    } else {
        None
    };
    let basic = session.get([1, 1], 26)?;
    let status = session.get([2, 0], 4)?;
    ensure!(
        !link.receiver || status[1] == 1,
        t!(
            "Мышь Bytech не подключена к приёмнику",
            "The Bytech mouse is not connected to the receiver"
        )
    );
    let sensor = session.get([33, 0], 5)?;
    let dpi = session.get([33, 13], DPI_SIZE)?;
    let buttons = Buttons::read(&session, &basic)?;
    let macro_capacity = be16(&basic, 22);
    let raw_macros = if buttons.records.iter().any(|(_, data)| data[0] == MACRO_KEY) {
        session.get([65, 0], 0)?
    } else {
        Vec::new()
    };
    let macros = parse_macro_table(&raw_macros)?;
    let (battery, charging) = decode_power(status[2]);
    let version = be16(&basic, 0);
    let mut state = State {
        model: name.into(),
        firmware: match dongle {
            Some(rf) => format!("{version:04x} / RF {:04x}", be16(&rf, 0)),
            None => format!("{version:04x}"),
        },
        battery,
        charging,
        reset: true,
        macros: macro_capacity > 0,
        profile_cycle: basic.get(43).is_some_and(|byte| byte & 1 != 0),
        buttons: buttons
            .write_targets
            .iter()
            .map(|&id| decode_binding(buttons.binding(id), &macros))
            .collect(),
        ..State::default()
    };
    let rate = if link.receiver {
        sensor[1] & 7
    } else {
        sensor[1] >> 4
    } as usize;
    let rate = *RATES.get(rate).context(t!(
        "Неизвестная частота опроса Bytech",
        "Unknown Bytech polling rate"
    ))?;
    let rate_cap = if link.receiver {
        basic[11] & 7
    } else {
        (basic[11] >> 4) & 7
    } as usize;
    let rates = &RATES[..=rate_cap.min(RATES.len() - 1)];
    let active = sensor[2] >> 4;
    let count = sensor[2] & 15;
    ensure!(
        count > 0 && usize::from(count) <= DPI_ROWS && (1..=count).contains(&active),
        t!(
            "Неверное число ступеней DPI Bytech",
            "Invalid number of Bytech DPI levels"
        )
    );
    let mut settings = vec![
        Setting::choice(Key::Rate, rate, rates),
        Setting::choice(
            Key::Sleep,
            i32::from(be16(&session.get([37, 3], 2)?, 0)),
            SLEEP,
        ),
        Setting::range(
            Key::Debounce,
            i32::from(be16(&session.get([35, 1], 2)?, 0)) / 1000,
            0,
            65,
            1,
        ),
        Setting::toggle(Key::Performance, sensor[4] >> 5 > 1),
        Setting::range(
            Key::DpiCount,
            i32::from(count),
            1,
            6.max(i32::from(count)),
            1,
        ),
        Setting::range(
            Key::ActiveDpi,
            i32::from(active - 1),
            0,
            i32::from(count - 1),
            1,
        ),
    ];
    if supports_long_range(link.pid, link.receiver) {
        let mode = session.get([37, 4], 1)?[0];
        settings.push(Setting::choice(
            Key::LongRange,
            i32::from(mode == 1),
            &[0, 1],
        ));
    }
    let profiles = basic[10] >> 4;
    let profile = basic[10] & 15;
    if profiles > 1 {
        ensure!(
            (1..=profiles).contains(&profile),
            t!("Неверный профиль Bytech", "Invalid Bytech profile")
        );
        settings.push(Setting::range(
            Key::Profile,
            i32::from(profile - 1),
            0,
            i32::from(profiles - 1),
            1,
        ));
    }
    if high_sensor(link.pid) {
        settings.extend([
            Setting::choice(Key::Lod, i32::from(sensor[3] & 127) * 10, &[10, 20]),
            Setting::toggle(Key::AngleSnap, sensor[4] & 1 != 0),
            Setting::toggle(Key::MotionSync, sensor[4] & 4 != 0),
            Setting::toggle(Key::Ripple, sensor[4] & 16 != 0),
        ]);
    }
    if supports_rotation(link.pid) {
        settings.push(Setting::range(
            Key::Rotation,
            i32::from(session.get([33, 24], 1)?[0] as i8),
            -30,
            30,
            1,
        ));
    }
    if basic[13] & 8 != 0 {
        settings.push(Setting::toggle(SEPARATE_DPI, sensor[3] & 128 != 0));
    }
    if basic.get(38).is_some_and(|&byte| byte != 0) {
        settings.push(Setting::toggle(
            AUTO_DEBOUNCE,
            session.get([35, 30], 1)?[0] != 0,
        ));
    }
    for stage in 0..count {
        let (x, y, color) = dpi_offsets(stage)?;
        settings.push(Setting::range(
            Key::DpiX(stage),
            i32::from(be16(&dpi, x)),
            50,
            dpi_max(link.pid),
            50,
        ));
        if high_sensor(link.pid) {
            settings.push(Setting::range(
                Key::DpiY(stage),
                i32::from(be16(&dpi, y)),
                50,
                dpi_max(link.pid),
                50,
            ));
        }
        let rgb = i32::from_be_bytes([0, dpi[color], dpi[color + 1], dpi[color + 2]]);
        settings.push(Setting::range(Key::Color(stage), rgb, 0, 0xffffff, 1));
    }
    state.settings = settings;
    Ok(state)
}

fn write_dpi(session: &Session<'_>, key: Key, stage: u8, value: i32) -> Result<()> {
    let (x, y, color) = dpi_offsets(stage)?;
    let mut dpi = session.get([33, 13], DPI_SIZE)?;
    match key {
        Key::DpiX(_) | Key::DpiY(_) => {
            ensure!(
                (50..=dpi_max(session.link.pid)).contains(&value) && value % 50 == 0,
                t!("Недопустимый DPI Bytech", "Invalid Bytech DPI value")
            );
            let bytes = (value as u16).to_be_bytes();
            if matches!(key, Key::DpiX(_)) {
                dpi[x..x + 2].copy_from_slice(&bytes);
            }
            if matches!(key, Key::DpiY(_)) || !high_sensor(session.link.pid) {
                dpi[y..y + 2].copy_from_slice(&bytes);
            }
        }
        Key::Color(_) => {
            ensure!(
                (0..=0xffffff).contains(&value),
                t!("Недопустимый цвет Bytech", "Invalid Bytech color")
            );
            dpi[color..color + 3].copy_from_slice(&value.to_be_bytes()[1..]);
        }
        _ => unreachable!(),
    }
    session.set([34, 13], &dpi[..DPI_SIZE])
}

fn write_setting(session: &Session<'_>, key: Key, value: i32) -> Result<()> {
    match key {
        Key::Rate => {
            let code = RATES.iter().position(|&rate| rate == value).context(t!(
                "Недопустимая частота опроса Bytech",
                "Invalid Bytech polling rate"
            ))? as u8;
            let current = session.get([33, 2], 1)?[0];
            let offset = if session.link.receiver { 0 } else { 4 };
            let new = (current & !(7 << offset)) | (code << offset);
            session.set([34, 2], &[new])
        }
        Key::Sleep if SLEEP.contains(&value) => session.set([38, 3], &(value as u16).to_be_bytes()),
        Key::Debounce if (0..=65).contains(&value) => {
            session.set([36, 1], &((value * 1000) as u16).to_be_bytes())
        }
        Key::LongRange
            if supports_long_range(session.link.pid, session.link.receiver)
                && (0..=1).contains(&value) =>
        {
            session.set([38, 4], &[value as u8])
        }
        Key::Performance if (0..=1).contains(&value) => {
            let mode = if value == 1 {
                2
            } else {
                u8::from(high_sensor(session.link.pid))
            };
            session.set([34, 21], &[mode])
        }
        Key::Lod if high_sensor(session.link.pid) && matches!(value, 10 | 20) => {
            session.set([34, 4], &[(value / 10) as u8])
        }
        Key::MotionSync | Key::Ripple | Key::AngleSnap
            if high_sensor(session.link.pid) && (0..=1).contains(&value) =>
        {
            let sub = match key {
                Key::MotionSync => 12,
                Key::Ripple => 10,
                _ => 11,
            };
            session.set([34, sub], &[value as u8])
        }
        Key::Rotation if supports_rotation(session.link.pid) && (-30..=30).contains(&value) => {
            session.set([34, 24], &[value as i8 as u8])
        }
        SEPARATE_DPI if (0..=1).contains(&value) => session.set([34, 16], &[value as u8]),
        AUTO_DEBOUNCE if (0..=1).contains(&value) => session.set([36, 30], &[value as u8]),
        Key::Profile if (0..15).contains(&value) => {
            session.set([4, 3], &[(value + 1) as u8])?;
            std::thread::sleep(Duration::from_millis(50));
            Ok(())
        }
        Key::ActiveDpi if (0..DPI_ROWS as i32).contains(&value) => {
            session.set([34, 14], &[(value + 1) as u8])
        }
        Key::DpiCount if (1..=DPI_ROWS as i32).contains(&value) => {
            let current = session.get([33, 3], 1)?[0] >> 4;
            ensure!(
                current > 0 && usize::from(current) <= DPI_ROWS,
                t!(
                    "Неверная активная ступень DPI Bytech",
                    "Invalid active Bytech DPI level"
                )
            );
            let count = value as u8;
            session.set([34, 3], &[(current.min(count) << 4) | count])
        }
        Key::DpiX(stage) | Key::DpiY(stage) | Key::Color(stage) => {
            write_dpi(session, key, stage, value)
        }
        _ => bail!(
            "{}",
            tf!(
                "Настройка {} = {value} не поддерживается Bytech",
                "Bytech does not support the setting {} = {value}",
                key.label()
            )
        ),
    }
}

pub fn write(link: &Link, change: &Change) -> Result<()> {
    if matches!(change, Change::Pair) {
        bail!(t!(
            "Сопряжение Bytech через Hub не поддерживается",
            "Bytech does not support pairing through Hub"
        ));
    }
    let session = Session::open(link)?;
    match change {
        Change::Set(key, value) => write_setting(&session, *key, *value),
        Change::Bind(button, binding) => write_binding(&session, *button, binding),
        Change::Reset => {
            session.set([15, 6], &[])?;
            std::thread::sleep(Duration::from_millis(50));
            Ok(())
        }
        Change::Pair => unreachable!(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn long_range_requires_a_supported_model_on_its_receiver() {
        for (wired, receiver) in [(4158, 6711), (4185, 6730)] {
            assert!(!supports_long_range(wired, false));
            assert!(supports_long_range(receiver, true));
        }
        for receiver in [6702, 6724] {
            assert!(!supports_long_range(receiver, true));
        }
    }

    #[test]
    fn fragmented_command_encodes_high_total_and_index_nibbles() {
        let mut frame = [0; 16];
        long_frame(&mut frame, [66, 0], 0x357, 0x234, &[0x35, 0x55]);
        assert_eq!(
            &frame[..10],
            &[66, 0, 16, 0x57, 0x34, 0x32, 2, 0x35, 0x55, 0x5c]
        );
        match parse_reply(&frame).unwrap() {
            Reply::Long { total, index, data } => {
                assert_eq!((total, index, data), (0x357, 0x234, &[0x35, 0x55][..]))
            }
            _ => panic!("expected a long packet"),
        }
        assert!(parse_reply(&frame[..8]).is_err());
    }

    #[test]
    fn macro_table_keeps_names_and_mouse_event_delays() {
        let stored = [2, 0xab, 0xcd, 0, 0, 127, 4];
        let m = Macro {
            playback: Playback::Count,
            repeats: 8,
            events: vec![
                Stroke {
                    mouse: true,
                    code: 4,
                    down: true,
                    delay_ms: 0x1234,
                },
                Stroke {
                    mouse: true,
                    code: 4,
                    down: false,
                    delay_ms: 0xffff,
                },
            ],
        };
        let new_body = encode_macro_body(&m);
        assert_eq!(&new_body[1..], &[0x20, 0x12, 0x34, 8, 0xa0, 0xff, 0xff, 8]);
        let table = encode_macro_table(&[&stored, &new_body], 24).unwrap();
        assert_eq!(&table[..8], &[8, 0, 4, 0, 15, 0, 8, 0]);
        let decoded = parse_macro_table(&table).unwrap();
        assert_eq!(decoded[0], &stored);
        assert_eq!(
            decode_binding([MACRO_KEY, MACRO_REPEAT, m.repeats, 1], &decoded),
            Binding::Macro(m)
        );
    }
}
