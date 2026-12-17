use std::{thread::sleep, time::Duration};

use anyhow::{Context, Result, bail, ensure};

use crate::core::{device::Link, model::*};

const REPORT_SIZE: usize = 64;
const DONGLE_STATUS: u8 = 0xf7;
const DONGLE_DATA: u8 = 0xfc;
const RATES: [(u8, i32); 7] = [
    (8, 125),
    (4, 250),
    (2, 500),
    (1, 1000),
    (0x84, 2000),
    (0x82, 4000),
    (0x81, 8000),
];
const SLEEP_TIMES: &[i32] = &[10, 30, 60, 120, 300, 600];
const DEBOUNCE_TIMES: &[i32] = &[1, 2, 3, 4, 8, 15, 20];
const BUTTONS: [usize; 6] = [0, 1, 2, 4, 3, 5];
const MOUSE_CODES: [u8; 5] = [0xf0, 0xf1, 0xf2, 0xf3, 0xf4];
const MEDIA_CODES: &[u16] = &[
    111, 112, 181, 182, 183, 205, 226, 233, 234, 387, 394, 402, 404, 545, 547, 551,
];
const DPI_LIMIT: u8 = 6;
const DPI_CAPACITY: u8 = 8;
const MACRO_SLOTS: usize = 16;
const MACRO_CHUNK: usize = 56;

fn header(op: u8, arg: u8) -> [u8; 7] {
    [op, arg, 0, 0, 0, 0, 0]
}

fn packet(head: &[u8], body: &[u8]) -> [u8; REPORT_SIZE] {
    let mut data = [0; REPORT_SIZE];
    let end = head.len();
    data[..end].copy_from_slice(head);
    // The complement is over the header only, before any body bytes.
    data[end] = !head.iter().fold(0u8, |sum, &byte| sum.wrapping_add(byte));
    data[end + 1..end + 1 + body.len()].copy_from_slice(body);
    data
}

struct Ry<'a>(&'a Link);

impl Ry<'_> {
    fn send(&self, head: &[u8], body: &[u8]) -> Result<()> {
        self.0.feature(0, &packet(head, body)).with_context(|| {
            tf!(
                "RY: отправка команды {:#04x}",
                "RY: Sending command {:#04x}",
                head[0]
            )
        })
    }

    fn query(&self, head: &[u8]) -> Result<Vec<u8>> {
        self.send(head, &[])?;
        let data = self.0.get_feature(0, REPORT_SIZE).with_context(|| {
            tf!(
                "RY: чтение ответа на команду {:#04x}",
                "RY: Reading the response to command {:#04x}",
                head[0]
            )
        })?;
        ensure!(
            data.len() == REPORT_SIZE,
            "{}",
            tf!(
                "RY: неполный ответ на {:#04x}, байт: {}",
                "RY: Incomplete response to {:#04x}, bytes: {}",
                head[0],
                data.len()
            )
        );
        Ok(data)
    }

    fn status(&self) -> Result<Vec<u8>> {
        let data = self.query(&header(DONGLE_STATUS, 0))?;
        ensure!(
            data[4] != 1,
            t!(
                "Мышь RY спит или отключена. Проверьте подключение и пошевелите мышь",
                "The RY mouse is asleep or disconnected. Check the connection and move the mouse"
            )
        );
        Ok(data)
    }

    fn init(&self) -> Result<()> {
        if self.0.receiver {
            self.status()?;
            self.query(&header(0xf6, 5))?;
        }
        Ok(())
    }

    fn mouse_data(&self, head: &[u8]) -> Result<(Vec<u8>, Option<u8>)> {
        let direct = self.query(head)?;
        if !self.0.receiver {
            return Ok((direct, None));
        }
        // Wireless queries first hit the receiver. Fetch the mouse's cached reply
        // only after the receiver indicates data is available.
        for _ in 0..10 {
            sleep(Duration::from_millis(100));
            let status = self.status()?;
            if status[0] != 0 {
                return Ok((self.query(&header(DONGLE_DATA, 0))?, Some(status[2])));
            }
        }
        bail!(
            "{}",
            tf!(
                "Приёмник RY не вернул данные мыши по запросу {:#04x}",
                "The RY receiver did not return mouse data for request {:#04x}",
                head[0]
            )
        );
    }

    fn mouse_query(&self, head: &[u8]) -> Result<Vec<u8>> {
        Ok(self.mouse_data(head)?.0)
    }

    fn ready_to_write(&self) -> Result<()> {
        if self.0.receiver {
            for attempt in 0..20 {
                if attempt != 0 {
                    sleep(Duration::from_millis(50));
                }
                if self.status()?[5] != 0 {
                    return Ok(());
                }
            }
            bail!(t!(
                "Приёмник RY не готов к записи",
                "The RY receiver is not ready to write settings"
            ));
        }
        Ok(())
    }

    fn write_mouse(&self, head: &[u8], body: &[u8]) -> Result<()> {
        self.ready_to_write()?;
        self.send(head, body)
    }

    fn config(&self) -> Result<Vec<u8>> {
        self.mouse_query(&[0x9f, 0, 0, 0])
    }

    fn version(&self) -> Result<u16> {
        Ok(word(&self.mouse_query(&header(0x8f, 0))?, 5))
    }

    fn button_data(&self, profile: u8) -> Result<Vec<u8>> {
        self.mouse_query(&header(0x81, profile))
    }

    fn dpi_data(&self, profile: u8) -> Result<Vec<u8>> {
        let dpi = self.mouse_query(&header(0x90, profile))?;
        ensure!(
            (1..=DPI_CAPACITY).contains(&dpi[3]),
            "{}",
            tf!(
                "RY: неверное число уровней DPI: {}",
                "RY: Invalid number of DPI levels: {}",
                dpi[3]
            )
        );
        ensure!(
            dpi[2] < dpi[3],
            "{}",
            tf!(
                "RY: неверный активный уровень DPI: {}",
                "RY: Invalid active DPI level: {}",
                dpi[2]
            )
        );
        Ok(dpi)
    }

    fn free_macro_slot(&self) -> Result<u8> {
        let mut occupied = [false; MACRO_SLOTS];
        // A slot can be referenced by more than one key. Check every profile
        // rather than overwrite a slot based on the destination button number.
        for profile in 0..4 {
            for key in self.button_data(profile)?[..24].chunks_exact(4) {
                if key[0] == 9 {
                    let slot = occupied.get_mut(usize::from(key[2])).context(t!(
                        "RY: кнопка ссылается на неверную ячейку макроса",
                        "RY: A button refers to an invalid macro slot"
                    ))?;
                    *slot = true;
                }
            }
        }
        occupied
            .iter()
            .position(|&used| !used)
            .map(|slot| slot as u8)
            .context(t!(
                "RY: нет свободных ячеек для макроса",
                "RY: No free macro slots"
            ))
    }

    fn bind(&self, button: usize, binding: &Binding) -> Result<()> {
        let index = *BUTTONS
            .get(button)
            .context(t!("RY: неверный номер кнопки", "RY: Invalid button number"))?
            as u8;
        let bytes = if let Binding::Macro(mac) = binding {
            let mode = match mac.playback {
                Playback::Count => 0,
                Playback::SameKey => 1,
                Playback::Held => 2,
                Playback::AnyKey => bail!(t!(
                    "RY не позволяет остановить макрос любой кнопкой",
                    "RY does not let you stop a macro by pressing any button"
                )),
            };
            let (data, len) = macro_data(mac)?;
            let slot = self.free_macro_slot()?;
            let last = len / MACRO_CHUNK;
            for part in 0..=last {
                // A 256-byte macro encodes length as 0. An exact multiple of
                // 56 still has a separate (empty) terminal frame in Hub.
                let head = [3, slot, part as u8, len as u8, u8::from(part == last), 0, 0];
                let offset = part * MACRO_CHUNK;
                self.write_mouse(&head, &data[offset..(offset + MACRO_CHUNK).min(len)])?;
                sleep(Duration::from_millis(100));
            }
            [9, mode, slot, 0]
        } else {
            encode_binding(binding)?
        };
        self.write_mouse(&header(0, index), &bytes)
    }
}

fn word(bytes: &[u8], offset: usize) -> u16 {
    u16::from_le_bytes([bytes[offset], bytes[offset + 1]])
}

fn model(pid: u16) -> &'static str {
    match pid {
        4100 | 6660 => "Dragonfly3 Pro Max",
        4104 | 6664 => "Dragonfly Y2 V2 Pro Max",
        4136 | 6693 => "Dragonfly 3 Ultra",
        4143 | 6699 => "Dragonfly F1 V5 Ultra",
        4117 | 6675 => "Dragonfly F1 V2 Pro Max",
        4168 | 6721 => "Dragonfly F2 V2 Ultra",
        _ => "",
    }
}

fn ultra(pid: u16) -> bool {
    matches!(pid, 4136 | 6693 | 4143 | 6699 | 4168 | 6721)
}

fn lods(pid: u16) -> &'static [i32] {
    if ultra(pid) { &[7, 10, 20] } else { &[10, 20] }
}

fn dpi_max(pid: u16) -> i32 {
    if ultra(pid) { 42_000 } else { 36_000 }
}

fn early_pro_max(pid: u16, version: u16) -> bool {
    matches!(pid, 4100 | 6660) && version < 0x0812
}

pub fn active_dpi(link: &Link) -> Result<u8> {
    let ry = Ry(link);
    ry.init()?;
    Ok(ry.dpi_data(ry.config()?[8])?[2])
}

pub fn power(link: &Link) -> Result<(Option<u8>, bool)> {
    let ry = Ry(link);
    ry.init()?;
    let (power, radio_battery) = ry.mouse_data(&header(0x8a, 0))?;
    let level = radio_battery.unwrap_or(power[1]);
    Ok(((level <= 100).then_some(level), false))
}

pub fn read(link: &Link) -> Result<State> {
    let ry = Ry(link);
    ry.init()?;
    let dongle = if link.receiver {
        Some(word(&ry.query(&header(0xf0, 0))?, 0))
    } else {
        None
    };
    let (power, radio_battery) = ry.mouse_data(&header(0x8a, 0))?;
    let level = radio_battery.unwrap_or(power[1]);
    let config = ry.config()?;
    let version = ry.version()?;
    let dpi = ry.dpi_data(config[8])?;
    let keys = ry.button_data(config[8])?;
    let performance = ry.mouse_query(&header(0x95, 0))?;
    let rate = RATES
        .iter()
        .find(|r| r.0 == config[15])
        .with_context(|| {
            tf!(
                "RY: неизвестный код частоты: {}",
                "RY: Unknown polling rate code: {}",
                config[15]
            )
        })?
        .1;
    let lods = lods(link.pid);
    let lod = *lods.get(usize::from(config[16])).with_context(|| {
        tf!(
            "RY: неизвестный код высоты отрыва: {}",
            "RY: Unknown lift-off distance code: {}",
            config[16]
        )
    })?;
    let mut settings = vec![
        Setting::choice(Key::Rate, rate, &RATES.map(|(_, hz)| hz)),
        Setting::choice(Key::Lod, lod, lods),
        Setting::choice(Key::Sleep, i32::from(word(&config, 11)), SLEEP_TIMES),
        Setting::choice(Key::Debounce, i32::from(config[9]), DEBOUNCE_TIMES),
        Setting::toggle(Key::AngleSnap, config[17] == 1),
        Setting::toggle(Key::Ripple, config[18] == 1),
        Setting::toggle(Key::MotionSync, config[19] == 1),
        Setting::toggle(Key::Performance, performance[1] != 0),
        Setting::range(
            Key::DpiCount,
            i32::from(dpi[3]),
            1,
            i32::from(DPI_LIMIT.max(dpi[3])),
            1,
        ),
        Setting::range(
            Key::ActiveDpi,
            i32::from(dpi[2]),
            0,
            i32::from(dpi[3] - 1),
            1,
        ),
    ];
    if !early_pro_max(link.pid, version) {
        let angle = ry.mouse_query(&header(0x98, 0))?[1] as i8;
        settings.extend([
            Setting::range(Key::Rotation, i32::from(angle), -90, 90, 1),
            Setting::range(Key::DelayMode, i32::from(config[40]), 0, 1, 1),
        ]);
    }
    let max = dpi_max(link.pid);
    for i in 0..dpi[3] {
        let index = usize::from(i);
        let color = 40 + index * 3;
        settings.extend([
            Setting::range(
                Key::DpiX(i),
                i32::from(word(&dpi, 8 + index * 2)),
                50,
                max,
                50,
            ),
            Setting::range(
                Key::DpiY(i),
                i32::from(word(&dpi, 24 + index * 2)),
                50,
                max,
                50,
            ),
            Setting::range(
                Key::Color(i),
                i32::from_be_bytes([0, dpi[color], dpi[color + 1], dpi[color + 2]]),
                0,
                0xff_ffff,
                1,
            ),
        ]);
    }
    let buttons = BUTTONS
        .into_iter()
        .map(|pos| {
            let offset = pos * 4;
            decode_binding([
                keys[offset],
                keys[offset + 1],
                keys[offset + 2],
                keys[offset + 3],
            ])
        })
        .collect();
    let firmware = match dongle {
        Some(dongle) => tf!(
            "{version:04x} (приёмник {dongle:04x})",
            "{version:04x} (receiver {dongle:04x})"
        ),
        None => format!("{version:04x}"),
    };
    Ok(State {
        battery: (level <= 100).then_some(level),
        firmware,
        model: model(link.pid).into(),
        settings,
        buttons,
        reset: true,
        macros: true,
        ..State::default()
    })
}

fn decode_binding(bytes: [u8; 4]) -> Binding {
    match bytes {
        [0, 0, 0, 0] => Binding::Disabled,
        [0, keys @ ..] => {
            let mut modifiers = 0;
            let mut code = 0;
            for key in keys.into_iter().take_while(|&key| key != 0) {
                if code != 0 {
                    return Binding::Unknown(format!("RY shortcut {bytes:02x?}"));
                }
                if (224..=231).contains(&key) {
                    modifiers |= 1 << (key - 224);
                } else {
                    code = key;
                }
            }
            for pair in keys.windows(2) {
                if pair[0] == 0 && pair[1] != 0 {
                    return Binding::Unknown(format!("RY shortcut {bytes:02x?}"));
                }
            }
            Binding::Keyboard { modifiers, code }
        }
        [1, 0, code @ 0xf0..=0xf4, 0] => Binding::Mouse(code - 0xef),
        [1, 0, 0xf5, 1] => Binding::WheelUp,
        [1, 0, 0xf5, 0xff] => Binding::WheelDown,
        [20, 0, 0, 0] => Binding::DpiCycle,
        [20, 0, 1, 0] => Binding::DpiUp,
        [20, 0, 2, 0] => Binding::DpiDown,
        [3, 0, lo, hi] => Binding::Media(u16::from_le_bytes([lo, hi])),
        // Hub only identifies the slot; it doesn't decode the GetMacro reply.
        [9, mode, slot, 0] => Binding::Unknown(format!("Макрос RY, ячейка {slot}, режим {mode}")),
        _ => Binding::Unknown(format!("RY binding {bytes:02x?}")),
    }
}

fn mouse_code(button: u8) -> Result<u8> {
    button
        .checked_sub(1)
        .and_then(|i| MOUSE_CODES.get(usize::from(i)))
        .copied()
        .context(t!(
            "RY не поддерживает эту кнопку мыши",
            "RY does not support this mouse button"
        ))
}

fn encode_binding(binding: &Binding) -> Result<[u8; 4]> {
    Ok(match *binding {
        Binding::Mouse(button) => [1, 0, mouse_code(button)?, 0],
        Binding::Disabled => [0; 4],
        Binding::WheelUp => [1, 0, 0xf5, 1],
        Binding::WheelDown => [1, 0, 0xf5, 0xff],
        Binding::DpiCycle => [20, 0, 0, 0],
        Binding::DpiUp => [20, 0, 1, 0],
        Binding::DpiDown => [20, 0, 2, 0],
        Binding::Media(usage) => {
            ensure!(
                MEDIA_CODES.contains(&usage),
                "{}",
                tf!(
                    "RY не поддерживает медиакоманду {usage:#06x}",
                    "RY does not support media command {usage:#06x}"
                )
            );
            let [lo, hi] = usage.to_le_bytes();
            [3, 0, lo, hi]
        }
        Binding::Keyboard { modifiers, code } => {
            if code == 0 {
                ensure!(
                    modifiers.count_ones() == 1 && modifiers != 0x80,
                    t!(
                        "RY позволяет назначить один модификатор, кроме правой клавиши Super",
                        "RY supports one modifier, except for the right Super key"
                    )
                );
                return Ok([0, 224 + modifiers.trailing_zeros() as u8, 0, 0]);
            }
            ensure!(
                (4..224).contains(&code),
                "{}",
                tf!(
                    "RY: неверный код клавиши {code:#04x}",
                    "RY: Invalid key code {code:#04x}"
                )
            );
            ensure!(
                modifiers <= 0x0f && modifiers.count_ones() <= 2,
                t!(
                    "RY: в сочетании допустимы только два левых модификатора или меньше",
                    "RY: Shortcuts support at most two left-side modifiers"
                )
            );
            let mut data = [0; 4];
            let mut i = 1;
            for bit in 0..4 {
                if modifiers & (1 << bit) != 0 {
                    data[i] = 224 + bit;
                    i += 1;
                }
            }
            data[i] = code;
            data
        }
        _ => bail!(t!(
            "RY не поддерживает это назначение",
            "RY does not support this assignment"
        )),
    })
}

pub(crate) fn supports_action(binding: &Binding) -> bool {
    encode_binding(binding).is_ok()
}

fn macro_data(mac: &Macro) -> Result<([u8; 256], usize)> {
    ensure!(
        (1..=63).contains(&mac.events.len()),
        t!(
            "Макрос RY должен содержать от 1 до 63 событий",
            "An RY macro must contain 1 to 63 events"
        )
    );
    ensure!(
        mac.repeats != 0,
        t!(
            "RY: задайте хотя бы один повтор",
            "RY: Set at least one repeat"
        )
    );
    let mut data = [0u8; 256];
    data[0] = mac.repeats;
    for (event, out) in mac.events.iter().zip(data[2..].chunks_exact_mut(4)) {
        let code = if event.mouse {
            mouse_code(event.code)?
        } else {
            ensure!(
                (4..=231).contains(&event.code),
                "{}",
                tf!(
                    "RY: неверный код клавиши в макросе: {:#04x}",
                    "RY: Invalid key code in macro: {:#04x}",
                    event.code
                )
            );
            event.code
        };
        ensure!(
            event.delay_ms != 256,
            t!(
                "Прошивка RY не поддерживает задержку 256 мс",
                "RY firmware does not support a 256 ms delay"
            )
        );
        let [lo, hi] = event.delay_ms.to_le_bytes();
        out.copy_from_slice(&[code, if event.down { 0x80 } else { 0 }, lo, hi]);
    }
    Ok((data, 4 + 4 * mac.events.len()))
}

fn patch_dpi(dpi: &mut [u8], key: Key, value: i32, max: i32) -> Result<()> {
    match key {
        Key::DpiCount => {
            let old = dpi[3];
            ensure!(
                (1..=i32::from(DPI_LIMIT.max(old))).contains(&value),
                t!(
                    "RY: неверное число уровней DPI",
                    "RY: Invalid number of DPI levels"
                )
            );
            let count = value as u8;
            for index in usize::from(old)..usize::from(count) {
                // New stages use Hub's add-stage preset, not stale inactive bytes.
                let bytes = (max as u16).to_le_bytes();
                dpi[8 + 2 * index..10 + 2 * index].copy_from_slice(&bytes);
                dpi[24 + 2 * index..26 + 2 * index].copy_from_slice(&bytes);
                dpi[40 + 3 * index..43 + 3 * index].copy_from_slice(&[0xb5, 0, 0xec]);
            }
            dpi[2] = dpi[2].min(count - 1);
            dpi[3] = count;
        }
        Key::ActiveDpi => {
            ensure!(
                (0..i32::from(dpi[3])).contains(&value),
                t!(
                    "RY: неверный активный уровень DPI",
                    "RY: Invalid active DPI level"
                )
            );
            dpi[2] = value as u8;
        }
        Key::DpiX(i) | Key::DpiY(i) => {
            ensure!(
                i < dpi[3] && (50..=max).contains(&value) && value % 50 == 0,
                t!(
                    "RY: неверный уровень или значение DPI",
                    "RY: Invalid DPI level or value"
                )
            );
            let base = if matches!(key, Key::DpiX(_)) { 8 } else { 24 };
            let offset = base + 2 * usize::from(i);
            dpi[offset..offset + 2].copy_from_slice(&(value as u16).to_le_bytes());
        }
        Key::Color(i) => {
            ensure!(
                i < dpi[3] && (0..=0xff_ffff).contains(&value),
                t!(
                    "RY: неверный уровень DPI или цвет",
                    "RY: Invalid DPI level or color"
                )
            );
            let offset = 40 + 3 * usize::from(i);
            dpi[offset..offset + 3].copy_from_slice(&value.to_be_bytes()[1..]);
        }
        _ => bail!(t!(
            "Эта настройка RY не относится к DPI",
            "This RY setting is not a DPI setting"
        )),
    }
    dpi[0] = 0x10;
    Ok(())
}

fn set(ry: &Ry<'_>, key: Key, value: i32) -> Result<()> {
    let pid = ry.0.pid;
    let (op, byte) = match key {
        Key::Rate => (
            8,
            RATES
                .iter()
                .find(|r| r.1 == value)
                .context(t!(
                    "RY не поддерживает эту частоту опроса",
                    "RY does not support this polling rate"
                ))?
                .0,
        ),
        Key::Lod => (
            17,
            lods(pid).iter().position(|&lod| lod == value).context(t!(
                "RY не поддерживает эту высоту отрыва",
                "RY does not support this lift-off distance"
            ))? as u8,
        ),
        Key::Debounce => {
            ensure!(
                DEBOUNCE_TIMES.contains(&value),
                t!(
                    "RY не поддерживает эту задержку кнопки",
                    "RY does not support this button delay"
                )
            );
            (4, value as u8)
        }
        Key::MotionSync | Key::Ripple | Key::AngleSnap | Key::Performance | Key::DelayMode => {
            ensure!(
                (0..=1).contains(&value),
                t!("RY: допустимы только 0 и 1", "RY: Only 0 and 1 are valid")
            );
            let op = match key {
                Key::MotionSync => 20,
                Key::Ripple => 19,
                Key::AngleSnap => 18,
                Key::Performance => 21,
                _ => {
                    if matches!(pid, 4100 | 6660) {
                        ensure!(
                            !early_pro_max(pid, ry.version()?),
                            t!(
                                "Прошивка RY не поддерживает режим задержки",
                                "RY firmware does not support delay mode"
                            )
                        );
                    }
                    12
                }
            };
            (op, value as u8)
        }
        Key::Rotation => {
            ensure!(
                (-90..=90).contains(&value),
                t!(
                    "RY: неверный угол поворота сенсора",
                    "RY: Invalid sensor rotation angle"
                )
            );
            if matches!(pid, 4100 | 6660) {
                ensure!(
                    !early_pro_max(pid, ry.version()?),
                    t!(
                        "Прошивка RY не поддерживает поворот сенсора",
                        "RY firmware does not support sensor rotation"
                    )
                );
            }
            (24, value as i8 as u8)
        }
        Key::Sleep => {
            ensure!(
                SLEEP_TIMES.contains(&value),
                t!(
                    "RY не поддерживает это время до сна",
                    "RY does not support this sleep timeout"
                )
            );
            let [lo, hi] = (value as u16).to_le_bytes();
            ry.write_mouse(&[6, lo, hi, 0, 0, 0, 0], &[])?;
            sleep(Duration::from_millis(50));
            return ry.send(&[7, lo, hi, 0, 0, 0, 0], &[]);
        }
        Key::DpiCount | Key::ActiveDpi | Key::DpiX(_) | Key::DpiY(_) | Key::Color(_) => {
            let mut dpi = ry.dpi_data(ry.config()?[8])?;
            patch_dpi(&mut dpi, key, value, dpi_max(pid))?;
            return ry.write_mouse(&dpi[..7], &dpi[8..]);
        }
        _ => bail!(
            "{}",
            tf!(
                "RY не поддерживает настройку {}",
                "RY does not support the setting {}",
                key.label()
            )
        ),
    };
    ry.write_mouse(&header(op, byte), &[])
}

pub fn write(link: &Link, change: &Change) -> Result<()> {
    let ry = Ry(link);
    match change {
        Change::Set(key, value) => set(&ry, *key, *value),
        Change::Bind(button, binding) => ry.bind(*button, binding),
        Change::Reset => {
            ry.write_mouse(&header(0x0e, 0), &[])?;
            sleep(Duration::from_secs(2));
            Ok(())
        }
        Change::Pair => bail!(t!(
            "Протокол RY не поддерживает сопряжение с приёмником",
            "The RY protocol does not support receiver pairing"
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn checksum_uses_header_only_and_follows_its_actual_length() {
        assert_eq!(&packet(&[0x9f, 0, 0, 0], &[])[..5], &[0x9f, 0, 0, 0, 0x60]);
        let head = [0x10, 3, 0, 1, 0, 0xff, 0];
        assert_eq!(
            &packet(&head, &[0x55, 0xaa])[..10],
            &[0x10, 3, 0, 1, 0, 0xff, 0, 0xec, 0x55, 0xaa]
        );
    }

    #[test]
    fn dpi_count_shrink_preserves_stages_and_keeps_active_index_in_bounds() {
        let mut dpi = [0xa5; REPORT_SIZE];
        dpi[2] = 4;
        dpi[3] = 5;
        patch_dpi(&mut dpi, Key::DpiCount, 2, 42_000).unwrap();
        assert_eq!(&dpi[..4], &[0x10, 0xa5, 1, 2]);
        assert_eq!(dpi[4..], [0xa5; REPORT_SIZE - 4]);
        patch_dpi(&mut dpi, Key::DpiCount, 3, 42_000).unwrap();
        assert_eq!(&dpi[12..14], &42_000u16.to_le_bytes());
        assert_eq!(&dpi[28..30], &42_000u16.to_le_bytes());
        assert_eq!(&dpi[46..49], &[0xb5, 0, 0xec]);
    }

    #[test]
    fn shortcuts_preserve_consumer_bytes_and_limit_modifier_combinations() {
        let binding = Binding::Keyboard {
            modifiers: 5,
            code: 4,
        };
        assert_eq!(encode_binding(&binding).unwrap(), [0, 224, 226, 4]);
        assert_eq!(decode_binding([0, 224, 226, 4]), binding);
        assert!(
            encode_binding(&Binding::Keyboard {
                modifiers: 7,
                code: 4
            })
            .is_err()
        );
        assert_eq!(
            encode_binding(&Binding::Media(547)).unwrap(),
            [3, 0, 0x23, 2]
        );
        assert_eq!(decode_binding([1, 0, 0xf3, 0]), Binding::Mouse(4));
    }

    #[test]
    fn macro_encodes_directions_mouse_order_and_little_endian_delay() {
        let mac = Macro {
            playback: Playback::Count,
            repeats: 9,
            events: vec![
                Stroke {
                    mouse: true,
                    code: 4,
                    down: true,
                    delay_ms: 0x012c,
                },
                Stroke {
                    mouse: true,
                    code: 5,
                    down: false,
                    delay_ms: 0x1234,
                },
            ],
        };
        let (bytes, len) = macro_data(&mac).unwrap();
        assert_eq!(
            &bytes[..len],
            &[9, 0, 0xf3, 0x80, 0x2c, 1, 0xf4, 0, 0x34, 0x12, 0, 0]
        );
    }
}
