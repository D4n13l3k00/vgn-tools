use crate::core::{device::Link, model::*};
use anyhow::{Context, Result, bail, ensure};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

const REPORT: u8 = 8;
const IDENTIFY: u8 = 1;
const ONLINE: u8 = 3;
const BATTERY: u8 = 4;
const ENTER_PAIR: u8 = 5;
const PAIR_STATUS: u8 = 6;
const WRITE_FLASH: u8 = 7;
const READ_FLASH: u8 = 8;
const RESET: u8 = 9;
const STATUS_CHANGED: u8 = 10;
const GET_PROFILE: u8 = 14;
const SET_PROFILE: u8 = 15;
const VERSION: u8 = 18;
const SET_RANGE: u8 = 22;
const GET_RANGE: u8 = 23;
const SET_LED: u8 = 24;
const GET_LED: u8 = 25;
const RECEIVER_VERSION: u8 = 29;

const RATE: u16 = 0;
const DPI_COUNT: u16 = 2;
const ACTIVE_DPI: u16 = 4;
const LOD: u16 = 10;
const DPI: u16 = 12;
const DPI_COLOR: u16 = 44;
const BUTTONS: u16 = 96;
const SHORTCUT: u16 = 256;
const MACRO: u16 = 768;
const DPI_3955: u16 = 6912;
const BUTTON_COUNT: usize = 6;
const RATES: [(i32, u8); 7] = [
    (125, 8),
    (250, 4),
    (500, 2),
    (1000, 1),
    (2000, 16),
    (4000, 32),
    (8000, 64),
];
const SLEEP: &[i32] = &[10, 30, 60, 120, 300, 600, 900];
const DEBOUNCE: &[i32] = &[0, 1, 2, 4, 8, 10, 15, 20];
const DPI_BRIGHTNESS: [u8; 10] = [16, 30, 60, 90, 128, 150, 180, 210, 230, 255];
const ROTATION_ENABLE: Key = Key::Extra("Коррекция угла сенсора");
const LED_MODE: Key = Key::Extra("Режим подсветки приёмника");
const LED_COLOR: Key = Key::Extra("Цвет подсветки приёмника");
const LED_SPEED: Key = Key::Extra("Скорость подсветки приёмника");
const LED_BRIGHTNESS: Key = Key::Extra("Яркость подсветки приёмника");
const F2_TURBO_PLUS: &str = "Dragonfly F2 Turbo+";
const F2_TURBO: &str = "Dragonfly F2 Turbo";
const D3_GT: &str = "Dragonfly 3 MasterGT";
const F2_GT: &str = "Dragonfly F2 MasterGT";
const Y2_GT: &str = "Dragonfly Y2 V2 MasterGT";
const F1_SE_PLUS: &str = "Dragonfly F1 V2 SE+";
const D3_MINI_SE_PLUS: &str = "Dragonfly 3 MINI SE+";

fn checksum(data: &[u8]) -> u8 {
    0x55_u8.wrapping_sub(data.iter().copied().fold(0_u8, u8::wrapping_add))
}

fn seal(data: &mut [u8]) {
    let (last, contents) = data.split_last_mut().expect("nonempty JM record");
    *last = checksum(contents);
}

struct Wire<'a>(&'a Link);

impl Wire<'_> {
    fn request(&self, op: u8, address: u16, count: u8, data: &[u8]) -> Result<Option<Vec<u8>>> {
        let mut req = [0; 16];
        req[0] = op;
        req[2..4].copy_from_slice(&address.to_be_bytes());
        req[4] = count;
        req[5..5 + data.len()].copy_from_slice(data);
        req[15] = checksum(&req[..15]).wrapping_sub(REPORT);
        self.0.send(REPORT, &req).with_context(|| {
            tf!(
                "JM: отправка команды {op:#04x}",
                "JM: Sending command {op:#04x}"
            )
        })?;
        let deadline = Instant::now() + Duration::from_millis(if op == RESET { 1200 } else { 350 });
        loop {
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                return Err(std::io::Error::from(std::io::ErrorKind::TimedOut)).with_context(
                    || {
                        tf!(
                            "JM не ответил на команду {op:#04x} по адресу {address:#06x}",
                            "JM did not respond to command {op:#04x} at address {address:#06x}"
                        )
                    },
                );
            }
            let (id, reply) = self
                .0
                .recv((remaining.as_millis() as i32).max(1))
                .with_context(|| {
                    tf!(
                        "JM: чтение ответа на команду {op:#04x} по адресу {address:#06x}",
                        "JM: Reading the response to command {op:#04x} at address {address:#06x}"
                    )
                })?;
            if id != REPORT || reply.first() != Some(&op) {
                continue;
            }
            match reply.get(1) {
                Some(1) => return Ok(None),
                Some(0) => (),
                _ => bail!(
                    "{}",
                    tf!(
                        "JM: неверный статус команды {op:#04x}",
                        "JM: Invalid status for command {op:#04x}"
                    )
                ),
            }
            if op == READ_FLASH {
                ensure!(
                    reply.len() >= 5,
                    "{}",
                    tf!(
                        "JM: неполный ответ EEPROM по адресу {address:#06x}",
                        "JM: Incomplete EEPROM response at address {address:#06x}"
                    )
                );
                if reply[2..5] != req[2..5] {
                    continue;
                }
                ensure!(
                    reply.len() >= 5 + count as usize,
                    "{}",
                    tf!(
                        "JM: неполные данные EEPROM по адресу {address:#06x}",
                        "JM: Incomplete EEPROM data at address {address:#06x}"
                    )
                );
            } else if op == WRITE_FLASH {
                ensure!(
                    reply.len() >= 3,
                    t!(
                        "JM: неполный ответ на запись EEPROM",
                        "JM: Incomplete response to EEPROM write"
                    )
                );
                if reply[2] != req[2] {
                    continue;
                }
            }
            return Ok(Some(reply));
        }
    }

    fn command(&self, op: u8, data: &[u8]) -> Result<Option<Vec<u8>>> {
        self.request(op, 0, data.len() as u8, data)
    }

    fn query(&self, op: u8, min_len: usize) -> Result<Option<Vec<u8>>> {
        let reply = self.command(op, &[])?;
        ensure!(
            reply.as_ref().is_none_or(|r| r.len() >= min_len),
            "{}",
            tf!(
                "JM: неполный ответ на команду {op:#04x}",
                "JM: Incomplete response to command {op:#04x}"
            )
        );
        Ok(reply)
    }

    fn optional_query(&self, op: u8, min_len: usize) -> Result<Option<Vec<u8>>> {
        match self.query(op, min_len) {
            Err(error)
                if error
                    .downcast_ref::<std::io::Error>()
                    .is_some_and(|e| e.kind() == std::io::ErrorKind::TimedOut) =>
            {
                Ok(None)
            }
            result => result,
        }
    }

    fn send(&self, op: u8, data: &[u8]) -> Result<()> {
        ensure!(
            self.command(op, data)?.is_some(),
            "{}",
            tf!(
                "JM отклонил команду {op:#04x}",
                "JM rejected command {op:#04x}"
            )
        );
        Ok(())
    }

    fn online(&self) -> Result<bool> {
        Ok(self.query(ONLINE, 6)?.is_some_and(|reply| reply[5] == 1))
    }

    fn identity(&self) -> Result<Device> {
        // Hub fills the first four bytes of the eight-byte identification challenge with a nonce.
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .subsec_nanos();
        let mut challenge = [0; 8];
        challenge[..4].copy_from_slice(&nonce.to_le_bytes());
        let reply = self.command(IDENTIFY, &challenge)?.context(t!(
            "JM отклонил запрос модели",
            "JM rejected the model query"
        ))?;
        ensure!(
            reply.len() >= 12,
            t!("JM: неполные данные о модели", "JM: Incomplete model data")
        );
        Ok(Device::new(self.0, reply[9], reply[10], reply[11]))
    }

    fn read_into(&self, address: u16, bytes: &mut [u8]) -> Result<()> {
        for (index, chunk) in bytes.chunks_mut(10).enumerate() {
            let at = address + 10 * index as u16;
            let reply = self
                .request(READ_FLASH, at, chunk.len() as u8, &[])?
                .with_context(|| {
                    tf!(
                        "JM отклонил чтение EEPROM по адресу {at:#06x}",
                        "JM rejected the EEPROM read at address {at:#06x}"
                    )
                })?;
            chunk.copy_from_slice(&reply[5..5 + chunk.len()]);
        }
        Ok(())
    }

    fn record<const N: usize>(&self, address: u16) -> Result<[u8; N]> {
        let mut bytes = [0; N];
        self.read_into(address, &mut bytes)?;
        Ok(bytes)
    }

    fn write_record(&self, address: u16, bytes: &[u8]) -> Result<()> {
        for (index, chunk) in bytes.chunks(10).enumerate() {
            let at = address + 10 * index as u16;
            ensure!(
                self.request(WRITE_FLASH, at, chunk.len() as u8, chunk)?
                    .is_some(),
                "{}",
                tf!(
                    "JM отклонил запись EEPROM по адресу {at:#06x}",
                    "JM rejected the EEPROM write at address {at:#06x}"
                )
            );
        }
        let mut check = [0; 10];
        for (index, chunk) in bytes.chunks(10).enumerate() {
            let at = address + 10 * index as u16;
            self.read_into(at, &mut check[..chunk.len()])?;
            ensure!(
                check[..chunk.len()] == *chunk,
                "{}",
                tf!(
                    "JM: записанные данные EEPROM не совпали по адресу {at:#06x}",
                    "JM: EEPROM data did not match what was written at address {at:#06x}"
                )
            );
        }
        Ok(())
    }

    fn value(&self, address: u16, value: u8) -> Result<()> {
        self.write_record(address, &[value, checksum(&[value])])
    }

    fn pair(&self) -> Result<()> {
        ensure!(
            can_pair(self.0),
            t!(
                "Для сопряжения нужен совместимый приёмник JM",
                "Pairing requires a compatible JM receiver"
            )
        );
        // The CID at byte seven is outside the two bytes counted by this command.
        ensure!(
            self.request(ENTER_PAIR, 0, 2, &[0, 0, 118])?.is_some(),
            t!(
                "Приёмник JM отклонил сопряжение",
                "The JM receiver rejected pairing"
            )
        );
        for _ in 0..20 {
            std::thread::sleep(Duration::from_secs(1));
            let reply = self.query(PAIR_STATUS, 7)?.context(t!(
                "JM отклонил запрос состояния сопряжения",
                "JM rejected the pairing status query"
            ))?;
            match reply[5] {
                0 | 1 => (),
                2 => bail!(t!(
                    "Не удалось связать мышь с приёмником JM",
                    "Could not pair the mouse with the JM receiver"
                )),
                3 => return Ok(()),
                status => bail!(
                    "{}",
                    tf!(
                        "JM: неизвестный статус сопряжения {status}",
                        "JM: Unknown pairing status {status}"
                    )
                ),
            }
        }
        bail!(t!(
            "Время на сопряжение с JM истекло",
            "Pairing with JM timed out"
        ))
    }
}

fn can_pair(link: &Link) -> bool {
    link.receiver && matches!(link.vid, 13652 | 14621)
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Sensor {
    S3311,
    S3395(i32),
    S3950,
    S3955,
}

struct Device {
    cid: u8,
    mid: u8,
    wired: bool,
    max_rate: i32,
    sensor: Sensor,
}

impl Device {
    fn new(link: &Link, cid: u8, mid: u8, transport: u8) -> Self {
        let max_rate = match transport {
            1 => 4000,
            3 | 5 => 8000,
            4 => 2000,
            _ => 1000,
        };
        let (sensor, max_rate) = match link.pid {
            64337 | 64336 | 62737 | 4152 | 6706 | 4153 | 6707 => (Sensor::S3311, 1000),
            4125 | 6682 | 4148 | 6703 | 4146 | 4141 | 4150 | 6705 => (Sensor::S3955, 8000),
            _ if matches!(cid, 109 | 118) => (
                match mid {
                    1..=3 | 6..=8 | 21..=24 | 32..=35 | 38..=42 | 46 | 48 | 56 | 75 | 76 => {
                        Sensor::S3950
                    }
                    4 | 5 | 9..=12 | 17..=20 | 25..=31 | 36 | 37 | 43..=45 | 47 | 55 => {
                        Sensor::S3395(36_000)
                    }
                    _ => Sensor::S3395(26_000),
                },
                max_rate,
            ),
            _ => (Sensor::S3395(26_000), max_rate),
        };
        Self {
            cid,
            mid,
            wired: matches!(transport, 2 | 3),
            max_rate,
            sensor,
        }
    }

    fn rotation(&self) -> bool {
        self.mid > 16 && !matches!(self.mid, 25..=27 | 67..=70 | 77..=79)
    }

    fn fps20k(&self) -> bool {
        self.sensor == Sensor::S3955
            || (self.sensor != Sensor::S3311
                && self.cid == 118
                && self.mid > 16
                && !matches!(self.mid, 25..=27))
    }

    fn radio(&self, mode: u8) -> Option<Setting> {
        if self.wired || mode > 1 {
            return None;
        }
        Some(if self.sensor == Sensor::S3955 {
            Setting::choice(Key::LongRange, mode.into(), &[0, 1])
        } else {
            Setting::toggle(Key::LongRange, mode == 1)
        })
    }

    fn sensor_mode(&self, link: &Link) -> bool {
        matches!(
            model_name(link, self.cid, self.mid),
            D3_GT | F2_GT | Y2_GT | F2_TURBO | F2_TURBO_PLUS
        )
    }
}

fn model_name(link: &Link, cid: u8, mid: u8) -> &'static str {
    match (link.vid, link.pid) {
        (14621, 4125 | 6682) => return D3_GT,
        (14621, 4146 | 4141) => return F2_GT,
        (14621, 4148 | 6703) => return Y2_GT,
        (14621, 4149 | 6704) => return F2_TURBO,
        (14621, 4150 | 6705) => return F2_TURBO_PLUS,
        (14621, 4152 | 6706) => return F1_SE_PLUS,
        (14621, 4153 | 6707) => return D3_MINI_SE_PLUS,
        _ => (),
    }
    if cid == 2 {
        match mid {
            1 | 2 | 23 | 24 => return "VGN F1 Pro",
            3 | 4 | 25 | 26 | 48 | 52 => return "VGN F1 Pro Max",
            5 | 6 | 33 => return "VGN F1 Moba",
            19..=22 => return "VGN F1 S",
            _ => (),
        }
    }
    if matches!(cid, 109 | 118) {
        match mid {
            1 | 6..=8 => return "VGN F2 Ultra+",
            2 => return "VGN Y2 Ultra",
            3 => return "VGN Y2 Ultra+",
            4 => return "VGN Y2 Pro",
            5 => return "VGN Y2 Pro+",
            9..=12 => return "VGN F2 Pro Max",
            13..=16 => return "VGN F1 SE",
            17..=20 | 55 => return "VGN Y2 Master",
            21..=24 | 56 => return "VGN Y2 Master+",
            25..=27 => return "VGN Y2 Pro Max",
            28..=31 | 37 => return "VGN F2 Master",
            32..=36 | 38 | 39 | 46 => return "VGN F2 Master+",
            40..=42 | 48 => return "Dragonfly 3 Master+",
            43..=45 | 47 => return "Dragonfly 3 Master",
            57..=61 => return D3_GT,
            62 | 63 => return Y2_GT,
            64..=66 => return F2_GT,
            68..=70 => return D3_MINI_SE_PLUS,
            71..=74 => return F2_TURBO_PLUS,
            75 | 76 => return F2_TURBO,
            77..=79 => return F1_SE_PLUS,
            _ => (),
        }
    }
    match link.pid {
        62737 | 64336 | 64337 => "VGN F1 SE",
        62726 => "VGN F1 Moba",
        64317 | 64318 => "VGN Y2 Ultra",
        64338 | 64339 => "VGN Y2 Master",
        64340 | 64341 => "VGN Y2 Pro Max",
        64342 | 64343 => "VGN F2 Master",
        4101 | 64345 => "Dragonfly 3 Master",
        64330 => "UFO Pro",
        64331 => "UFO Ultra",
        _ if link.receiver => "VGN USB Receiver",
        _ => "VGN JM Mouse",
    }
}

// PAW3311 uses a register lookup, not a linear integer DPI value. The final
// entries alias lower ones; the firmware/Hub decoder selects the first match.
const DPI_3311: &[u8] = &[
    1, 2, 3, 4, 5, 6, 8, 9, 10, 11, 12, 14, 15, 16, 17, 18, 19, 21, 22, 23, 24, 25, 27, 28, 29, 30,
    31, 32, 34, 35, 36, 37, 38, 39, 41, 42, 43, 44, 45, 47, 48, 49, 50, 51, 52, 54, 55, 56, 57, 58,
    59, 61, 62, 63, 64, 65, 67, 68, 69, 70, 71, 72, 74, 75, 76, 77, 78, 79, 81, 82, 83, 84, 85, 87,
    88, 89, 90, 91, 92, 94, 95, 96, 97, 98, 99, 101, 102, 103, 104, 105, 107, 108, 109, 110, 111,
    112, 114, 115, 116, 117, 118, 119, 121, 122, 123, 124, 125, 127, 128, 129, 130, 131, 132, 134,
    135, 136, 137, 138, 139, 141, 142, 143, 144, 145, 147, 148, 149, 150, 151, 152, 154, 155, 156,
    157, 158, 159, 161, 162, 163, 164, 165, 167, 168, 169, 170, 171, 172, 174, 175, 176, 177, 178,
    179, 181, 182, 183, 184, 185, 187, 188, 189, 190, 191, 192, 194, 195, 196, 197, 198, 199, 201,
    202, 203, 204, 205, 207, 208, 209, 210, 211, 212, 214, 215, 216, 217, 218, 219, 221, 222, 223,
    224, 225, 227, 228, 229, 230, 231, 232, 234, 235, 118, 119, 121, 122, 123, 124, 125, 127, 128,
    129, 130, 131, 132, 134, 135, 136, 137, 138, 139, 141,
];

impl Sensor {
    fn stages(self) -> u8 {
        if self == Self::S3955 { 6 } else { 8 }
    }

    fn address(self, stage: u8) -> u16 {
        if self == Self::S3955 {
            DPI_3955 + 6 * stage as u16
        } else {
            DPI + 4 * stage as u16
        }
    }

    fn limits(self) -> (i32, i32, i32) {
        match self {
            Self::S3311 => (50, 12_000, 50),
            Self::S3395(max) => (50, max, 50),
            Self::S3950 => (50, 42_000, 50),
            Self::S3955 => (1, 50_000, 1),
        }
    }

    fn decode(self, raw: u32, flags: u8) -> Option<i32> {
        let step = self.limits().2;
        let raw = if self == Self::S3311 {
            DPI_3311.iter().position(|&value| u32::from(value) == raw)? as i32
        } else {
            raw as i32
        };
        Some((raw + 1) * step * (1 << flags))
    }

    fn encode(self, value: i32) -> Result<(u32, u8)> {
        let (min, max, step) = self.limits();
        ensure!(
            (min..=max).contains(&value),
            "{}",
            tf!(
                "Введите DPI от {min} до {max}",
                "Enter a DPI value from {min} to {max}"
            )
        );
        let flags = match self {
            Self::S3311 if value > 10_000 => 2,
            Self::S3395(_) if value > 26_000 => 1,
            Self::S3955 if value > 42_000 => 1,
            _ => 0,
        };
        let scale = step * (1 << flags);
        ensure!(
            value % scale == 0,
            "{}",
            tf!(
                "Сенсор не поддерживает точное значение {value} DPI",
                "The sensor does not support exactly {value} DPI"
            )
        );
        let raw = (value / scale - 1) as u32;
        let raw = if self == Self::S3311 {
            DPI_3311[raw as usize] as u32
        } else {
            raw
        };
        ensure!(
            self.decode(raw, flags) == Some(value),
            "{}",
            tf!(
                "Значение {value} DPI совпадает в регистре с другим значением",
                "The register encodes {value} DPI the same way as another value"
            )
        );
        Ok((raw, flags))
    }

    fn unpack(self, bytes: &[u8]) -> [(u32, u8); 2] {
        let (x, y, packed, shift) = if self == Self::S3955 {
            (
                u16::from_le_bytes([bytes[0], bytes[1]]) as u32,
                u16::from_le_bytes([bytes[2], bytes[3]]) as u32,
                bytes[4],
                16,
            )
        } else {
            (u32::from(bytes[0]), u32::from(bytes[1]), bytes[2], 8)
        };
        [
            (x | (u32::from(packed >> 2 & 3) << shift), packed & 3),
            (y | (u32::from(packed >> 6) << shift), packed >> 4 & 3),
        ]
    }

    fn pack(self, bytes: &mut [u8], [(x, xf), (y, yf)]: [(u32, u8); 2]) {
        if self == Self::S3955 {
            bytes[..2].copy_from_slice(&(x as u16).to_le_bytes());
            bytes[2..4].copy_from_slice(&(y as u16).to_le_bytes());
            bytes[4] = ((x >> 16) as u8) << 2 | ((y >> 16) as u8) << 6 | xf | (yf << 4);
        } else {
            bytes[0] = x as u8;
            bytes[1] = y as u8;
            bytes[2] = ((x >> 8) as u8) << 2 | ((y >> 8) as u8) << 6 | xf | (yf << 4);
        }
        seal(bytes);
    }

    fn setting(self, key: Key, value: i32) -> Setting {
        let (min, max, step) = self.limits();
        // 3955 needs an even DPI above 42000. State's single range cannot
        // describe that split without allocating a list of ~46,000 choices.
        let mut setting = Setting::range(key, value, min, max, step);
        match self {
            Self::S3395(36_000) => setting
                .choices
                .extend((50..=26_000).step_by(50).chain((26_100..=max).step_by(100))),
            Self::S3311 => setting.choices.extend(
                (50..=10_000)
                    .step_by(50)
                    .chain((10_100..=12_000).step_by(100)),
            ),
            _ => (),
        }
        setting
    }

    fn read_lod(self, value: u8) -> Option<i32> {
        match (self, value) {
            (Self::S3955, 1..=11) => Some(i32::from(value) + 6),
            (Self::S3950, 3) => Some(7),
            (Self::S3395(_) | Self::S3950, 1 | 2) => Some(i32::from(value) * 10),
            _ => None,
        }
    }

    fn write_lod(self, value: i32) -> Result<u8> {
        (1..=11)
            .find(|&raw| self.read_lod(raw) == Some(value))
            .context(t!(
                "JM не поддерживает эту высоту отрыва",
                "JM does not support this lift-off distance"
            ))
    }
}

struct Value {
    key: Key,
    address: u16,
    scale: Scale,
}

#[derive(Clone, Copy)]
enum Scale {
    Range(i32, i32),
    Choice(&'static [i32]),
    DpiBrightness,
    Signed,
}

impl Scale {
    fn setting(self, key: Key, raw: u8) -> Option<Setting> {
        Some(match self {
            Self::Range(0, 1) if raw > 1 => return None,
            Self::Range(min, max) => Setting::range(key, i32::from(raw), min, max, 1),
            Self::Choice(choices) => Setting::choice(key, i32::from(raw), choices),
            Self::DpiBrightness => {
                let level = match raw {
                    0 => 1,
                    120 => 5,
                    240 => 9,
                    _ => DPI_BRIGHTNESS.iter().position(|&b| b == raw)? as i32 + 1,
                };
                Setting::range(key, level, 1, 10, 1)
            }
            Self::Signed => Setting::range(key, i32::from(raw as i8), -30, 30, 1),
        })
    }

    fn encode(self, value: i32) -> Result<u8> {
        let allowed = match self {
            Self::Range(min, max) => (min..=max).contains(&value),
            Self::Choice(values) => values.contains(&value),
            Self::DpiBrightness => (1..=10).contains(&value),
            Self::Signed => (-30..=30).contains(&value),
        };
        ensure!(
            allowed,
            "{}",
            tf!(
                "JM не поддерживает значение {value}",
                "JM does not support the value {value}"
            )
        );
        Ok(if matches!(self, Self::DpiBrightness) {
            DPI_BRIGHTNESS[value as usize - 1]
        } else {
            value as u8
        })
    }
}

fn values(device: &Device, link: &Link) -> impl Iterator<Item = Value> {
    use Scale::{Choice, DpiBrightness, Range, Signed};
    const BOOL: Scale = Range(0, 1);
    [
        (true, Key::Debounce, 169, Choice(DEBOUNCE)),
        (true, Key::MotionSync, 171, BOOL),
        (true, Key::AngleSnap, 175, BOOL),
        (true, Key::Ripple, 177, BOOL),
        (!device.sensor_mode(link), Key::Performance, 181, BOOL),
        (
            device.sensor_mode(link),
            Key::SensorMode,
            185,
            Choice(&[0, 2]),
        ),
        (device.rotation(), Key::Rotation, 189, Signed),
        (device.rotation(), ROTATION_ENABLE, 191, BOOL),
        (
            device.fps20k(),
            Key::Extra("Частота сенсора 20 кГц"),
            225,
            BOOL,
        ),
        (
            true,
            Key::Extra("Фильтрация колеса, мс"),
            227,
            Range(10, 100),
        ),
        (device.cid == 2, Key::Extra("Подсветка DPI"), 82, BOOL),
        (
            device.cid == 2,
            Key::Extra("Режим подсветки DPI"),
            76,
            Choice(&[1, 2]),
        ),
        (
            device.cid == 2,
            Key::Extra("Скорость подсветки DPI"),
            80,
            Choice(&[1, 3, 5]),
        ),
        (
            device.cid == 2,
            Key::Extra("Яркость подсветки DPI"),
            78,
            DpiBrightness,
        ),
    ]
    .into_iter()
    .filter_map(|(supported, key, address, scale)| {
        supported.then_some(Value {
            key,
            address,
            scale,
        })
    })
}

fn byte(flash: &[u8], address: u16) -> Option<u8> {
    let at = address as usize;
    (checksum(&flash[at..at + 2]) == 0).then_some(flash[at])
}

fn color(rgb: &[u8]) -> i32 {
    i32::from_be_bytes([0, rgb[0], rgb[1], rgb[2]])
}

fn color_bytes(value: i32) -> Result<[u8; 3]> {
    ensure!(
        (0..=0xff_ffff).contains(&value),
        t!("RGB: укажите 24-битный цвет", "RGB: Enter a 24-bit color")
    );
    let [_, r, g, b] = value.to_be_bytes();
    Ok([r, g, b])
}

fn report_version(wire: &Wire<'_>, op: u8) -> Result<Option<String>> {
    Ok(wire
        .optional_query(op, 7)?
        .map(|reply| format!("{}{:02x}", reply[5], reply[6])))
}

pub(in crate::core) fn event(report: &[u8]) -> Option<crate::core::watch::Event> {
    use crate::core::watch::Event;
    match *report {
        [REPORT, STATUS_CHANGED, 0, _, _, _, flags, ..] => Some(Event::Changed {
            dpi: flags & 1 != 0,
            battery: flags & 64 != 0,
        }),
        [REPORT, ONLINE, 0, _, _, _, 0, ..] => Some(Event::Sample(None, false)),
        [REPORT, ONLINE, 0, _, _, _, 1, ..] => Some(Event::Online),
        [
            REPORT,
            BATTERY,
            0,
            _,
            _,
            _,
            level @ 0..=100,
            charging @ 0..=1,
            ..,
        ] => Some(Event::Sample(Some(level), charging == 1)),
        _ => None,
    }
}

pub fn active_dpi(link: &Link) -> Result<u8> {
    let bytes = Wire(link).record::<2>(ACTIVE_DPI)?;
    byte(&bytes, 0).context(t!("Неверная контрольная сумма DPI", "Invalid DPI checksum"))
}

pub fn power(link: &Link) -> Result<(Option<u8>, bool)> {
    Ok(read_power(link)?.0)
}

pub(in crate::core) fn read_power(
    link: &Link,
) -> Result<(crate::core::watch::Sample, Option<u16>)> {
    let wire = Wire(link);
    if link.receiver && !wire.online()? {
        return Ok(((None, false), None));
    }
    battery(&wire)
}

pub(in crate::core) fn voltage(reply: &[u8]) -> Option<u16> {
    let mv = u16::from_be_bytes(reply.get(7..9)?.try_into().ok()?);
    // F2 Ultra+ reports a two-byte payload but still appends the cell voltage.
    (2500..=4500).contains(&mv).then_some(mv)
}

fn battery(wire: &Wire<'_>) -> Result<(crate::core::watch::Sample, Option<u16>)> {
    let reply = wire.optional_query(BATTERY, 7)?;
    Ok((
        (
            reply.as_ref().map(|r| r[5]).filter(|&level| level <= 100),
            reply.as_ref().is_some_and(|r| r[6] == 1),
        ),
        reply.as_deref().and_then(voltage),
    ))
}

pub fn read(link: &Link) -> Result<State> {
    let wire = Wire(link);
    let receiver = can_pair(link);
    if !wire.online()? {
        ensure!(
            receiver,
            t!("Мышь JM не подключена", "The JM mouse is not connected")
        );
        return Ok(State {
            model: model_name(link, 0, 0).into(),
            firmware: report_version(&wire, RECEIVER_VERSION)?.unwrap_or_default(),
            pair: true,
            ..State::default()
        });
    }

    let device = wire.identity()?;
    let mut firmware = report_version(&wire, VERSION)?.unwrap_or_default();
    if !device.wired
        && let Some(version) = report_version(&wire, RECEIVER_VERSION)?
    {
        if !firmware.is_empty() {
            firmware.push_str(" / ");
        }
        firmware.push_str("RX ");
        firmware.push_str(&version);
    }
    let ((battery, charging), millivolts) = battery(&wire)?;
    let mut state = State {
        model: model_name(link, device.cid, device.mid).into(),
        variant: Some((device.cid, device.mid)),
        firmware,
        battery,
        millivolts,
        charging,
        pair: receiver && !device.wired,
        reset: true,
        macros: true,
        ..State::default()
    };
    let flash = wire.record::<230>(0)?;
    read_settings(&wire, &device, &flash, &mut state.settings)?;
    let at = BUTTONS as usize;
    for (index, key) in flash[at..at + 4 * BUTTON_COUNT].chunks_exact(4).enumerate() {
        state.buttons.push(read_binding(&wire, index, key)?);
    }
    Ok(state)
}

fn read_settings(
    wire: &Wire<'_>,
    device: &Device,
    flash: &[u8],
    out: &mut Vec<Setting>,
) -> Result<()> {
    let field = |address| byte(flash, address);
    let sensor = device.sensor;
    let count = field(DPI_COUNT).filter(|v| (1..=sensor.stages()).contains(v));
    if let Some(raw) = field(RATE)
        && let Some(&(hz, _)) = RATES.iter().find(|&(_, r)| *r == raw)
    {
        let choices: Vec<_> = RATES
            .iter()
            .map(|&(h, _)| h)
            .filter(|&h| h <= device.max_rate)
            .collect();
        out.push(Setting::choice(Key::Rate, hz, &choices));
    }
    if let Some(count) = count {
        out.push(Setting::range(
            Key::DpiCount,
            i32::from(count),
            1,
            i32::from(sensor.stages()),
            1,
        ));
        if let Some(active) = field(ACTIVE_DPI).filter(|&active| active < count) {
            out.push(Setting::range(
                Key::ActiveDpi,
                i32::from(active),
                0,
                i32::from(count) - 1,
                1,
            ));
        }
    }
    if let Some(value) = field(LOD).and_then(|v| sensor.read_lod(v)) {
        out.push(match sensor {
            Sensor::S3955 => Setting::range(Key::Lod, value, 7, 17, 1),
            Sensor::S3950 => Setting::choice(Key::Lod, value, &[7, 10, 20]),
            _ => Setting::choice(Key::Lod, value, &[10, 20]),
        });
    }
    if let Some(value) = field(173) {
        out.push(Setting::choice(Key::Sleep, i32::from(value) * 10, SLEEP));
    }
    let rotation_valid = field(189).is_some() && field(191).is_some();
    for spec in values(device, wire.0) {
        if matches!(spec.key, Key::Rotation | ROTATION_ENABLE) && !rotation_valid {
            continue;
        }
        if let Some(setting) = field(spec.address).and_then(|raw| spec.scale.setting(spec.key, raw))
        {
            out.push(setting);
        }
    }
    if let Some(reply) = wire.optional_query(GET_PROFILE, 6)?.filter(|r| r[5] <= 3) {
        out.push(Setting::range(Key::Profile, i32::from(reply[5]), 0, 3, 1));
    }
    if !device.wired {
        if let Some(reply) = wire.optional_query(GET_RANGE, 6)?
            && let Some(radio) = device.radio(reply[5])
        {
            out.push(radio);
        }
        if has_rgb_bar(wire.0.pid)
            && let Some(reply) = wire.optional_query(GET_LED, 12)?
        {
            let rgb = &reply[5..12];
            out.push(Setting::toggle(Key::ReceiverLed, rgb[0] != 0));
            out.push(Setting::choice(LED_MODE, rgb[0].into(), &[2, 3, 4, 5, 6]));
            out.push(Setting::range(
                LED_COLOR,
                color(&rgb[1..4]),
                0,
                0xff_ffff,
                1,
            ));
            out.push(Setting::choice(LED_SPEED, rgb[4].into(), &[1, 5, 9]));
            out.push(Setting::choice(LED_BRIGHTNESS, rgb[5].into(), &[1, 5, 9]));
        }
    }
    let wide = if sensor == Sensor::S3955 {
        Some(wire.record::<36>(DPI_3955)?)
    } else {
        None
    };
    for stage in 0..sensor.stages() {
        let at = sensor.address(stage) as usize;
        let bytes = if let Some(wide) = &wide {
            &wide[at - DPI_3955 as usize..at - DPI_3955 as usize + 6]
        } else {
            &flash[at..at + 4]
        };
        if checksum(bytes) == 0 {
            let [(x, xf), (y, yf)] = sensor.unpack(bytes);
            if let Some(x) = sensor.decode(x, xf) {
                out.push(sensor.setting(Key::DpiX(stage), x));
            }
            if sensor != Sensor::S3311
                && let Some(y) = sensor.decode(y, yf)
            {
                out.push(sensor.setting(Key::DpiY(stage), y));
            }
        }
        if sensor != Sensor::S3955 {
            let at = DPI_COLOR as usize + 4 * stage as usize;
            let rgb = &flash[at..at + 4];
            if checksum(rgb) == 0 {
                out.push(Setting::range(
                    Key::Color(stage),
                    color(rgb),
                    0,
                    0xff_ffff,
                    1,
                ));
            }
        }
    }
    Ok(())
}

fn has_rgb_bar(pid: u16) -> bool {
    matches!(pid, 0xfb4a | 0xfb4b)
}

fn is_receiver_key(key: Key) -> bool {
    matches!(
        key,
        Key::ReceiverLed | LED_MODE | LED_COLOR | LED_SPEED | LED_BRIGHTNESS
    )
}

fn change_rgb(rgb: &mut [u8], key: Key, value: i32) -> Result<()> {
    match key {
        Key::ReceiverLed => {
            ensure!(
                (0..=1).contains(&value),
                t!(
                    "Индикатор приёмника: укажите 0 или 1",
                    "Receiver indicator: Enter 0 or 1"
                )
            );
            if value == 0 {
                rgb[0] = 0;
            } else if rgb[0] == 0 {
                rgb[0] = 4;
            }
        }
        LED_MODE => {
            ensure!(
                (2..=6).contains(&value),
                t!(
                    "JM не поддерживает этот режим RGB",
                    "JM does not support this RGB mode"
                )
            );
            rgb[0] = value as u8;
        }
        LED_COLOR => rgb[1..4].copy_from_slice(&color_bytes(value)?),
        LED_SPEED | LED_BRIGHTNESS => {
            ensure!(
                matches!(value, 1 | 5 | 9),
                t!(
                    "JM: недопустимый уровень подсветки",
                    "JM: Invalid lighting level"
                )
            );
            rgb[if key == LED_SPEED { 4 } else { 5 }] = value as u8;
        }
        _ => unreachable!(),
    }
    Ok(())
}

fn read_binding(wire: &Wire<'_>, index: usize, key: &[u8]) -> Result<Binding> {
    let kind = key[0];
    let param = u16::from_be_bytes([key[1], key[2]]);
    let unknown = || Binding::Unknown(format!("JM {kind:02x}:{param:04x}"));
    if checksum(key) != 0 {
        return Ok(unknown());
    }
    Ok(match (kind, param) {
        (0, 0) => Binding::Disabled,
        (1, 0x0100 | 0x0200 | 0x0400 | 0x0800 | 0x1000) => {
            Binding::Mouse(key[1].trailing_zeros() as u8 + 1)
        }
        (2, 0x0100) => Binding::DpiCycle,
        (2, 0x0200) => Binding::DpiUp,
        (2, 0x0300) => Binding::DpiDown,
        (3, 0x0100) => Binding::WheelLeft,
        (3, 0x0200) => Binding::WheelRight,
        (4, _) if key[1] >= 3 && key[2] <= 3 => Binding::Burst {
            interval_ms: key[1],
            count: key[2],
        },
        (9, 0) => Binding::ProfileCycle,
        (11, 0x0100) => Binding::WheelUp,
        (11, 0x0200) => Binding::WheelDown,
        (5, _) => read_shortcut(wire, index)?.unwrap_or_else(unknown),
        (6, _) => read_macro(wire, index, key[2])?
            .map(Binding::Macro)
            .unwrap_or_else(unknown),
        _ => unknown(),
    })
}

fn read_shortcut(wire: &Wire<'_>, index: usize) -> Result<Option<Binding>> {
    let address = SHORTCUT + 32 * index as u16;
    let mut data = [0; 32];
    wire.read_into(address, &mut data[..8])?;
    let count = data[0] as usize;
    if !(2..=10).contains(&count) || count % 2 != 0 {
        return Ok(None);
    }
    let len = 2 + 3 * count;
    wire.read_into(address + 8, &mut data[8..len])?;
    if checksum(&data[..len]) != 0 {
        return Ok(None);
    }
    Ok(decode_shortcut(&data[..len]))
}

fn decode_shortcut(data: &[u8]) -> Option<Binding> {
    let presses = data[0] as usize / 2;
    let (downs, ups) = data[1..data.len() - 1].split_at(3 * presses);
    let (mut modifiers, mut code) = (0_u8, 0_u8);
    for (down, up) in downs.chunks_exact(3).zip(ups.chunks_exact(3).rev()) {
        if down[0] != (up[0] ^ 0xc0) || down[1..] != up[1..] || down[0] >> 6 != 2 {
            return None;
        }
        let value = u16::from_le_bytes([down[1], down[2]]);
        match (down[0] & 0x3f, value) {
            (2, value) if presses == 1 => return Some(Binding::Media(value)),
            (0, 1..=255) => modifiers |= value as u8,
            (1, 1..=255) if code == 0 => code = value as u8,
            _ => return None,
        }
    }
    if code == 0 && modifiers.is_power_of_two() {
        code = 0xe0 + modifiers.trailing_zeros() as u8;
        modifiers = 0;
    }
    Some(Binding::Keyboard { modifiers, code })
}

fn shortcut_bytes(binding: &Binding, data: &mut [u8; 32]) -> Result<usize> {
    let mut presses = [(0_u8, 0_u16); 5];
    let count = match *binding {
        Binding::Media(value) => {
            presses[0] = (2, value);
            1
        }
        Binding::Keyboard { modifiers, code } => {
            let mut count = 0;
            ensure!(
                modifiers.count_ones() + u32::from(code != 0) <= 5,
                t!(
                    "JM: в сочетании может быть до пяти клавиш",
                    "JM: A shortcut can contain up to five keys"
                )
            );
            for i in 0..8 {
                let mask = 1 << i;
                if modifiers & mask != 0 {
                    presses[count] = (0, u16::from(mask));
                    count += 1;
                }
            }
            if code != 0 {
                presses[count] = if (0xe0..=0xe7).contains(&code) {
                    (0, 1 << (code - 0xe0))
                } else {
                    (1, u16::from(code))
                };
                count += 1;
            }
            ensure!(
                count > 0,
                t!(
                    "JM: выберите клавиши для сочетания",
                    "JM: Select keys for the shortcut"
                )
            );
            count
        }
        _ => bail!(t!(
            "JM: это не сочетание клавиш",
            "JM: This is not a keyboard shortcut"
        )),
    };
    data[0] = 2 * count as u8;
    for (i, &(kind, value)) in presses[..count].iter().enumerate() {
        let [lo, hi] = value.to_le_bytes();
        let at = 1 + 3 * i;
        let release = 1 + 3 * (2 * count - 1 - i);
        data[at..at + 3].copy_from_slice(&[0x80 | kind, lo, hi]);
        data[release..release + 3].copy_from_slice(&[0x40 | kind, lo, hi]);
    }
    let len = 2 + 6 * count;
    seal(&mut data[..len]);
    Ok(len)
}

fn macro_address(index: usize) -> u16 {
    MACRO + 384 * index as u16
}

fn read_macro(wire: &Wire<'_>, index: usize, repeats: u8) -> Result<Option<Macro>> {
    let (playback, repeats) = match repeats {
        1..=250 => (Playback::Count, repeats),
        253 => (Playback::SameKey, 1),
        254 => (Playback::Held, 1),
        255 => (Playback::AnyKey, 1),
        _ => return Ok(None),
    };
    let address = macro_address(index) + 31;
    let mut data = [0; 352];
    wire.read_into(address, &mut data[..7])?;
    let count = data[0] as usize;
    if !(1..=70).contains(&count) {
        return Ok(None);
    }
    let len = 2 + 5 * count;
    wire.read_into(address + 7, &mut data[7..len])?;
    if checksum(&data[..len]) != 0 {
        return Ok(None);
    }
    let events = data[1..len - 1]
        .chunks_exact(5)
        .map(decode_stroke)
        .collect::<Option<Vec<_>>>();
    Ok(events.map(|events| Macro {
        playback,
        repeats,
        events,
    }))
}

fn decode_stroke(event: &[u8]) -> Option<Stroke> {
    let value = u16::from_le_bytes([event[1], event[2]]);
    let down = match event[0] >> 6 {
        2 => true,
        1 => false,
        _ => return None,
    };
    let (mouse, code) = match (event[0] & 0x3f, value) {
        (0, 1..=128) if value.is_power_of_two() => (false, 0xe0 + value.trailing_zeros() as u8),
        (1, 1..=255) => (false, value as u8),
        (4, 1 | 2 | 4 | 8 | 16) => (true, value.trailing_zeros() as u8 + 1),
        _ => return None,
    };
    Some(Stroke {
        mouse,
        code,
        down,
        delay_ms: u16::from_be_bytes([event[3], event[4]]),
    })
}

fn macro_bytes(index: usize, mac: &Macro, data: &mut [u8; 384]) -> Result<usize> {
    ensure!(
        (1..=250).contains(&mac.repeats),
        t!(
            "JM: задайте от 1 до 250 повторов",
            "JM: Set 1 to 250 repeats"
        )
    );
    ensure!(
        (1..=70).contains(&mac.events.len()),
        t!(
            "JM: в макросе должно быть от 1 до 70 событий",
            "JM: A macro must contain 1 to 70 events"
        )
    );
    let name = [b'M', b'a', b'c', b'r', b'o', b'1' + index as u8];
    data[0] = name.len() as u8;
    data[1..1 + name.len()].copy_from_slice(&name);
    data[31] = mac.events.len() as u8;
    for (i, event) in mac.events.iter().enumerate() {
        let (kind, value) = if event.mouse {
            ensure!(
                (1..=5).contains(&event.code),
                "{}",
                tf!(
                    "JM: неверная кнопка мыши в макросе: {}",
                    "JM: Invalid mouse button in macro: {}",
                    event.code
                )
            );
            (4, 1 << (event.code - 1))
        } else if (0xe0..=0xe7).contains(&event.code) {
            (0, 1 << (event.code - 0xe0))
        } else {
            ensure!(
                event.code != 0,
                t!(
                    "JM: у клавиши в макросе неверный код 0",
                    "JM: A key in the macro has the invalid code 0"
                )
            );
            (1, event.code)
        };
        let status = if event.down { 0x80 } else { 0x40 };
        let [hi, lo] = event.delay_ms.to_be_bytes();
        let at = 32 + 5 * i;
        data[at..at + 5].copy_from_slice(&[status | kind, value, 0, hi, lo]);
    }
    let len = 33 + 5 * mac.events.len();
    seal(&mut data[31..len]);
    Ok(len)
}

fn bind(wire: &Wire<'_>, index: usize, binding: &Binding) -> Result<()> {
    ensure!(
        index < BUTTON_COUNT,
        "{}",
        tf!(
            "У мыши JM нет кнопки {index}",
            "JM mouse has no button {index}"
        )
    );
    let (kind, param) = match binding {
        Binding::Disabled => (0, 0),
        Binding::Mouse(code @ 1..=5) => (1, 1_u16 << (*code + 7)),
        Binding::DpiCycle => (2, 0x0100),
        Binding::DpiUp => (2, 0x0200),
        Binding::DpiDown => (2, 0x0300),
        Binding::WheelLeft => (3, 0x0100),
        Binding::WheelRight => (3, 0x0200),
        Binding::Burst { interval_ms, count } => (4, u16::from_be_bytes([*interval_ms, *count])),
        Binding::ProfileCycle => (9, 0),
        Binding::WheelUp => (11, 0x0100),
        Binding::WheelDown => (11, 0x0200),
        Binding::Media(_) | Binding::Keyboard { .. } => {
            let mut data = [0; 32];
            let len = shortcut_bytes(binding, &mut data)?;
            wire.write_record(SHORTCUT + 32 * index as u16, &data[..len])?;
            (5, 0)
        }
        Binding::Macro(mac) => {
            let mut data = [0xff; 384];
            let len = macro_bytes(index, mac, &mut data)?;
            let address = macro_address(index);
            let [old_name_len] = wire.record::<1>(address)?;
            if (1..=30).contains(&old_name_len) {
                wire.write_record(address + 31, &data[31..len])?;
            } else {
                wire.write_record(address, &data[..len])?;
            }
            let mode = match mac.playback {
                Playback::Count => mac.repeats,
                Playback::SameKey => 253,
                Playback::Held => 254,
                Playback::AnyKey => 255,
            };
            (6, u16::from_be_bytes([index as u8, mode]))
        }
        _ => bail!(t!(
            "JM не поддерживает это назначение",
            "JM does not support this assignment"
        )),
    };
    let [hi, lo] = param.to_be_bytes();
    let mut data = [kind, hi, lo, 0];
    seal(&mut data);
    wire.write_record(BUTTONS + 4 * index as u16, &data)
}

fn set_dpi(wire: &Wire<'_>, sensor: Sensor, stage: u8, key: Key, value: i32) -> Result<()> {
    ensure!(
        stage < sensor.stages(),
        "{}",
        tf!(
            "JM: неверный уровень DPI {stage}",
            "JM: Invalid DPI level {stage}"
        )
    );
    let address = sensor.address(stage);
    let mut data = [0; 6];
    let bytes = &mut data[..if sensor == Sensor::S3955 { 6 } else { 4 }];
    let encoded = sensor.encode(value)?;
    let axes = if sensor == Sensor::S3311 {
        ensure!(
            matches!(key, Key::DpiX(_)),
            t!(
                "Сенсор JM не позволяет менять DPI по оси Y отдельно",
                "The JM sensor does not support changing Y-axis DPI independently"
            )
        );
        [encoded; 2]
    } else {
        wire.read_into(address, bytes)?;
        ensure!(
            checksum(bytes) == 0,
            "{}",
            tf!(
                "JM: неверные данные DPI для уровня {stage}",
                "JM: Invalid DPI data for level {stage}"
            )
        );
        let mut axes = sensor.unpack(bytes);
        axes[usize::from(matches!(key, Key::DpiY(_)))] = encoded;
        axes
    };
    sensor.pack(bytes, axes);
    wire.write_record(address, bytes)
}

fn set(wire: &Wire<'_>, device: &Device, key: Key, value: i32) -> Result<()> {
    let sensor = device.sensor;
    match key {
        Key::Rate => {
            let &(_, raw) = RATES
                .iter()
                .find(|&&(h, _)| h == value && h <= device.max_rate)
                .context(t!(
                    "JM не поддерживает эту частоту опроса",
                    "JM does not support this polling rate"
                ))?;
            wire.value(RATE, raw)
        }
        Key::Profile => {
            ensure!(
                (0..=3).contains(&value) && wire.query(GET_PROFILE, 6)?.is_some(),
                t!(
                    "JM не поддерживает этот профиль",
                    "JM does not support this profile"
                )
            );
            wire.send(SET_PROFILE, &[value as u8])
        }
        Key::DpiCount | Key::ActiveDpi => {
            let current = wire.record::<4>(DPI_COUNT)?;
            let count = byte(&current, 0).context(t!(
                "JM: неверная запись числа уровней DPI",
                "JM: Invalid record for the number of DPI levels"
            ))?;
            let active = byte(&current, 2).context(t!(
                "JM: неверная запись активного уровня DPI",
                "JM: Invalid record for the active DPI level"
            ))?;
            if key == Key::DpiCount {
                ensure!(
                    (1..=i32::from(sensor.stages())).contains(&value),
                    t!(
                        "JM: неверное число уровней DPI",
                        "JM: Invalid number of DPI levels"
                    )
                );
                ensure!(
                    i32::from(active) < value,
                    t!(
                        "Сначала выберите уровень DPI, который останется после уменьшения их числа",
                        "Select a DPI level that will still be available after reducing the number of levels"
                    )
                );
                for stage in count..value as u8 {
                    let mut data = [0; 6];
                    let bytes = &mut data[..if sensor == Sensor::S3955 { 6 } else { 4 }];
                    wire.read_into(sensor.address(stage), bytes)?;
                    ensure!(
                        checksum(bytes) == 0
                            && sensor
                                .unpack(bytes)
                                .into_iter()
                                .all(|(raw, flags)| sensor.decode(raw, flags).is_some()),
                        "{}",
                        tf!(
                            "JM: уровень DPI {stage} не настроен",
                            "JM: DPI level {stage} is not configured"
                        )
                    );
                }
                wire.value(DPI_COUNT, value as u8)
            } else {
                ensure!(
                    (0..i32::from(count)).contains(&value),
                    t!("JM: уровень DPI выключен", "JM: The DPI level is disabled")
                );
                wire.value(ACTIVE_DPI, value as u8)
            }
        }
        Key::DpiX(stage) | Key::DpiY(stage) => set_dpi(wire, sensor, stage, key, value),
        Key::Color(stage) => {
            ensure!(
                sensor != Sensor::S3955 && stage < sensor.stages(),
                t!(
                    "JM не позволяет менять цвет этого уровня DPI",
                    "JM does not support changing the color of this DPI level"
                )
            );
            let [r, g, b] = color_bytes(value)?;
            let mut bytes = [r, g, b, 0];
            seal(&mut bytes);
            wire.write_record(DPI_COLOR + 4 * stage as u16, &bytes)
        }
        Key::Lod => wire.value(LOD, sensor.write_lod(value)?),
        Key::Sleep => {
            ensure!(
                SLEEP.contains(&value),
                t!(
                    "JM не поддерживает это время до сна",
                    "JM does not support this sleep timeout"
                )
            );
            wire.value(173, (value / 10) as u8)
        }
        Key::LongRange => {
            ensure!(
                !device.wired && (0..=1).contains(&value) && wire.query(GET_RANGE, 6)?.is_some(),
                t!(
                    "JM не поддерживает этот режим дальности",
                    "JM does not support this range mode"
                )
            );
            let mut bytes = [0; 10];
            bytes[0] = value as u8;
            wire.send(SET_RANGE, &bytes)
        }
        _ if is_receiver_key(key) => {
            ensure!(
                !device.wired && has_rgb_bar(wire.0.pid),
                t!(
                    "Индикатор доступен только на беспроводном приёмнике JM",
                    "The indicator is available only on a wireless JM receiver"
                )
            );
            let reply = wire.query(GET_LED, 12)?.context(t!(
                "У приёмника JM нет управления подсветкой",
                "The JM receiver has no lighting controls"
            ))?;
            let mut data = [0; 10];
            data[..7].copy_from_slice(&reply[5..12]);
            change_rgb(&mut data, key, value)?;
            wire.send(SET_LED, &data)
        }
        _ => {
            let field = values(device, wire.0).find(|f| f.key == key).context(t!(
                "JM не поддерживает эту настройку",
                "JM does not support this setting"
            ))?;
            let bytes = wire.record::<2>(field.address)?;
            ensure!(
                checksum(&bytes) == 0,
                "{}",
                tf!(
                    "JM: неверная запись настройки {}",
                    "JM: Invalid record for the setting {}",
                    key.label()
                )
            );
            wire.value(field.address, field.scale.encode(value)?)
        }
    }
}

pub fn write(link: &Link, change: &Change) -> Result<()> {
    let wire = Wire(link);
    if matches!(change, Change::Pair) {
        return wire.pair();
    }
    ensure!(
        wire.online()?,
        t!(
            "Мышь JM не отвечает. Перед записью пошевелите мышь",
            "The JM mouse is not responding. Move it before writing settings"
        )
    );
    match change {
        Change::Set(key, value) => set(&wire, &wire.identity()?, *key, *value),
        Change::Bind(index, binding) => bind(&wire, *index, binding),
        Change::Reset => wire.send(RESET, &[]),
        Change::Pair => unreachable!(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wireless_modes_depend_on_sensor_and_receiver() {
        let mut device = Device {
            cid: 118,
            mid: 1,
            wired: false,
            max_rate: 8000,
            sensor: Sensor::S3950,
        };
        assert!(device.radio(0).unwrap().choices.is_empty());
        assert!(!has_rgb_bar(0xfb49));
        assert!(has_rgb_bar(0xfb4a) && has_rgb_bar(0xfb4b));
        device.sensor = Sensor::S3955;
        assert_eq!(device.radio(1).unwrap().choices, [0, 1]);
        assert!(device.radio(255).is_none());
        device.wired = true;
        assert!(device.radio(1).is_none());
    }

    #[test]
    fn dpi_encoding_handles_mixed_axis_sizes_and_rejects_unrepresentable_values() {
        for (sensor, x, y, size) in [
            (Sensor::S3955, 49_998, 42_000, 6),
            (Sensor::S3395(36_000), 36_000, 25_850, 4),
            (Sensor::S3311, 12_000, 10_000, 4),
        ] {
            let mut data = [0; 6];
            let data = &mut data[..size];
            sensor.pack(data, [sensor.encode(x).unwrap(), sensor.encode(y).unwrap()]);
            assert_eq!(checksum(data), 0);
            let [(rx, xf), (ry, yf)] = sensor.unpack(data);
            assert_eq!(
                (sensor.decode(rx, xf), sensor.decode(ry, yf)),
                (Some(x), Some(y))
            );
        }
        assert!(Sensor::S3955.encode(42_001).is_err());
        assert!(Sensor::S3395(36_000).encode(26_050).is_err());
    }

    #[test]
    fn shortcut_encodes_right_modifier_and_releases_keys_in_reverse_order() {
        let binding = Binding::Keyboard {
            modifiers: 0x41,
            code: 4,
        };
        let mut data = [0; 32];
        let len = shortcut_bytes(&binding, &mut data).unwrap();
        assert_eq!(
            &data[..len - 1],
            &[
                6, 0x80, 1, 0, 0x80, 64, 0, 0x81, 4, 0, 0x41, 4, 0, 0x40, 64, 0, 0x40, 1, 0
            ]
        );
        assert_eq!(decode_shortcut(&data[..len]), Some(binding));
    }

    #[test]
    fn macro_preserves_after_event_delays_and_mouse_numbering() {
        let events = vec![
            Stroke {
                mouse: true,
                code: 4,
                down: true,
                delay_ms: 0x1234,
            },
            Stroke {
                mouse: false,
                code: 0xe6,
                down: false,
                delay_ms: 0xabcd,
            },
        ];
        let mut data = [0xff; 384];
        let len = macro_bytes(
            4,
            &Macro {
                playback: Playback::Count,
                repeats: 250,
                events: events.clone(),
            },
            &mut data,
        )
        .unwrap();
        assert_eq!(
            &data[31..len - 1],
            &[2, 0x84, 8, 0, 0x12, 0x34, 0x40, 64, 0, 0xab, 0xcd]
        );
        assert_eq!(checksum(&data[31..len]), 0);
        assert_eq!(decode_stroke(&data[32..37]), Some(events[0].clone()));
        assert_eq!(decode_stroke(&data[37..42]), Some(events[1].clone()));
    }
}
