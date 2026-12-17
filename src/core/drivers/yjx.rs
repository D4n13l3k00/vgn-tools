use std::{
    thread,
    time::{Duration, Instant},
};

use anyhow::{Context, Result, bail, ensure};

use crate::core::{device::Link, model::*};

const REPORT_ID: u8 = 0;
const FRAME_SIZE: usize = 64;
const HEADER_SIZE: usize = 8;
const DEVICE_INFO: u8 = 3;
const GET_KEYS: u8 = 8;
const SET_KEYS: u8 = 9;
const GET_PERFORMANCE: u8 = 14;
const SET_PERFORMANCE: u8 = 15;
const GET_BATTERY: u8 = 48;
const MOUSE_ONLINE: u8 = 237;
const BUTTONS: usize = 6;
const STAGES: u8 = 6;
const RATES: &[i32] = &[125, 250, 500, 1000];
const SLEEP_SECONDS: &[i32] = &[60, 120, 180, 300, 600, 900, 1800];
const DISABLED_CODES: [u8; BUTTONS] = [0, 2, 4, 8, 16, 85];

struct Capabilities {
    name: &'static str,
    max_dpi: i32,
    sensor_switches: bool,
    performance_switch: bool,
    rates: &'static [i32],
}

fn capabilities(pid: u16) -> Capabilities {
    let (name, max_dpi, sensor_switches, performance_switch) = match pid {
        4097 | 6657 | 16780 | 16965 => ("VGN Dragonfly3 SE", 12000, false, false),
        16450 => ("VGN Dragonfly3 SE", 12000, true, true),
        4099 | 6659 => ("VGN Dragonfly3 Pro", 36000, true, false),
        4106 | 6665 => ("Dragonfly Y2 V2 Pro", 36000, true, false),
        4107 | 6666 => ("Dragonfly Y2 V2 Plus", 16000, false, false),
        4119 | 6676 => ("Dragonfly F1 V2 Pro", 36000, true, false),
        4120 | 6677 => ("Dragonfly F1 V2 Plus", 16000, false, false),
        4121 | 6678 => ("Dragonfly F1 V2 SE", 12000, false, false),
        _ => ("", 12000, false, false),
    };
    let rates = if matches!(pid, 16450 | 16780 | 4097 | 4099 | 4106 | 4107 | 4119..=4121) {
        &RATES[3..]
    } else {
        RATES
    };
    Capabilities {
        name,
        max_dpi,
        sensor_switches,
        performance_switch,
        rates,
    }
}

fn command(link: &Link, header: [u8; 7], data: &[u8]) -> Result<()> {
    let mut packet = [0; FRAME_SIZE];
    packet[0] = 0x55;
    packet[1..HEADER_SIZE].copy_from_slice(&header);
    packet[HEADER_SIZE..HEADER_SIZE + data.len()].copy_from_slice(data);
    link.send(REPORT_ID, &packet).with_context(|| {
        tf!(
            "Yongjiaxin: отправка команды {:#04x}",
            "Yongjiaxin: Sending command {:#04x}",
            header[0]
        )
    })
}

fn query(link: &Link, code: u8, min_payload: usize) -> Result<Vec<u8>> {
    command(link, [code, 0, 0, 0, 0, 0, 0], &[])?;
    let deadline = Instant::now() + Duration::from_secs(1);
    loop {
        let remaining = deadline.saturating_duration_since(Instant::now());
        ensure!(
            !remaining.is_zero(),
            "{}",
            tf!(
                "Yongjiaxin не ответил на команду {code:#04x}",
                "Yongjiaxin did not respond to command {code:#04x}"
            )
        );
        let (id, mut packet) = link
            .recv(remaining.as_millis().max(1) as i32)
            .with_context(|| {
                tf!(
                    "Yongjiaxin: чтение ответа на команду {code:#04x}",
                    "Yongjiaxin: Reading the response to command {code:#04x}"
                )
            })?;
        // Notifications, write echoes and command replies share the same report ID.
        if id != REPORT_ID || packet.get(1) != Some(&code) {
            continue;
        }
        ensure!(
            packet.len() >= HEADER_SIZE + min_payload,
            "{}",
            tf!(
                "Yongjiaxin: неполный ответ на {code:#04x}",
                "Yongjiaxin: Incomplete response to {code:#04x}"
            )
        );
        packet.truncate(FRAME_SIZE);
        return Ok(packet);
    }
}

fn stages(p: &[u8]) -> Result<u8> {
    ensure!(
        (1..=STAGES).contains(&p[3]) && (1..=p[3]).contains(&p[4]),
        "{}",
        tf!(
            "Yongjiaxin: неверный уровень DPI {}/{}",
            "Yongjiaxin: Invalid DPI level {}/{}",
            p[4],
            p[3]
        )
    );
    Ok(p[3])
}

fn performance_settings(caps: &Capabilities, p: &[u8]) -> Result<Vec<Setting>> {
    let count = stages(p)?;
    let rate = *RATES.get(usize::from(p[2].wrapping_sub(1))).context(t!(
        "Yongjiaxin: неверная частота опроса",
        "Yongjiaxin: Invalid polling rate"
    ))?;
    let mut settings = Vec::with_capacity(10 + 2 * usize::from(count));
    settings.extend([
        Setting::choice(Key::Rate, rate, caps.rates),
        Setting::range(Key::DpiCount, i32::from(count), 1, i32::from(STAGES), 1),
        Setting::range(
            Key::ActiveDpi,
            i32::from(p[4]) - 1,
            0,
            i32::from(count) - 1,
            1,
        ),
        Setting::toggle(Key::ScrollReverse, p[40] == 1),
        Setting::range(Key::Debounce, i32::from(p[43]), 0, 255, 1),
        Setting::choice(Key::Sleep, i32::from(p[44]) * 60, SLEEP_SECONDS),
    ]);
    if caps.sensor_switches {
        settings.extend([
            Setting::choice(Key::Lod, i32::from(p[41]) * 10, &[10, 20]),
            Setting::toggle(Key::AngleSnap, p[42] & 1 != 0),
            Setting::toggle(Key::Ripple, p[42] & 0x10 != 0),
            Setting::toggle(Key::MotionSync, p[42] & 0x20 != 0),
        ]);
    }
    if caps.performance_switch {
        settings.push(Setting::toggle(Key::Performance, p[45] == 1));
    }
    for i in 0..count {
        let offset = 5 + 2 * usize::from(i);
        let dpi = u16::from_le_bytes([p[offset], p[offset + 1]]);
        let color = 17 + 3 * usize::from(i);
        let rgb = i32::from_be_bytes([0, p[color], p[color + 1], p[color + 2]]);
        settings.extend([
            Setting::range(Key::DpiX(i), i32::from(dpi), 50, caps.max_dpi, 50),
            Setting::range(Key::Color(i), rgb, 0, 0xff_ffff, 1),
        ]);
    }
    Ok(settings)
}

fn set_performance(caps: &Capabilities, p: &mut [u8], key: Key, value: i32) -> Result<()> {
    let count = stages(p)?;
    match key {
        Key::Rate if caps.rates.contains(&value) => {
            p[2] = RATES.iter().position(|&rate| rate == value).unwrap() as u8 + 1;
        }
        Key::DpiCount if (1..=i32::from(STAGES)).contains(&value) => {
            p[3] = value as u8;
            p[4] = p[4].min(p[3]);
        }
        Key::ActiveDpi if (0..i32::from(count)).contains(&value) => p[4] = value as u8 + 1,
        Key::DpiX(i) if i < count && (50..=caps.max_dpi).contains(&value) && value % 50 == 0 => {
            let start = 5 + 2 * usize::from(i);
            p[start..start + 2].copy_from_slice(&(value as u16).to_le_bytes());
        }
        Key::Color(i) if i < count && (0..=0xff_ffff).contains(&value) => {
            let start = 17 + 3 * usize::from(i);
            p[start..start + 3].copy_from_slice(&value.to_be_bytes()[1..]);
        }
        Key::ScrollReverse if (0..=1).contains(&value) => p[40] = value as u8,
        Key::Debounce if (0..=255).contains(&value) => p[43] = value as u8,
        Key::Sleep if SLEEP_SECONDS.contains(&value) => p[44] = (value / 60) as u8,
        Key::Lod if caps.sensor_switches && matches!(value, 10 | 20) => p[41] = (value / 10) as u8,
        Key::AngleSnap | Key::Ripple | Key::MotionSync
            if caps.sensor_switches && (0..=1).contains(&value) =>
        {
            let bit = match key {
                Key::AngleSnap => 1,
                Key::Ripple => 0x10,
                _ => 0x20,
            };
            p[42] = if value == 0 {
                p[42] & !bit
            } else {
                p[42] | bit
            };
        }
        Key::Performance if caps.performance_switch && (0..=1).contains(&value) => {
            p[45] = value as u8
        }
        _ => bail!(
            "{}",
            tf!(
                "Yongjiaxin не поддерживает настройку {} = {value}",
                "Yongjiaxin does not support the setting {} = {value}",
                key.label()
            )
        ),
    }
    Ok(())
}

fn decode_binding(raw: &[u8]) -> Binding {
    use Binding::*;
    match raw {
        [0, _, _, _] => Disabled,
        [32, mouse @ (1 | 2 | 4 | 8 | 16), _, _] => Mouse(mouse.trailing_zeros() as u8 + 1),
        [33, 56, 1, _] => WheelUp,
        [33, 56, 255, _] => WheelDown,
        [33, 248, 255, _] => WheelLeft,
        [33, 248, 1, _] => WheelRight,
        [33, 85, _, _] => DpiCycle,
        [33, 170, _, _] | [240, 1, 1, _] => DpiUp,
        [240, 1, 2, _] => DpiDown,
        [16, 0, code @ 224..=231, _] => Keyboard {
            modifiers: 1 << (code - 224),
            code: 0,
        },
        [16, modifiers, code, _] => Keyboard {
            modifiers: *modifiers,
            code: *code,
        },
        [48, low, high, _] => Media(u16::from_le_bytes([*low, *high])),
        _ => Unknown(format!("Yongjiaxin {raw:02X?}")),
    }
}

fn encode_binding(button: usize, binding: &Binding) -> Result<[u8; 4]> {
    ensure!(
        button < BUTTONS,
        "{}",
        tf!(
            "Yongjiaxin: неверный номер кнопки {button}",
            "Yongjiaxin: Invalid button number {button}"
        )
    );
    use Binding::*;
    Ok(match *binding {
        Disabled if button != 0 => [0, DISABLED_CODES[button], 0, 0],
        Mouse(n @ 1..=5) => [32, 1 << (n - 1), 0, 0],
        WheelUp => [33, 56, 1, 0],
        WheelDown => [33, 56, 255, 0],
        WheelLeft => [33, 248, 255, 0],
        WheelRight => [33, 248, 1, 0],
        DpiCycle => [33, 85, 0, 0],
        DpiUp => [240, 1, 1, 0],
        DpiDown => [240, 1, 2, 0],
        Keyboard { modifiers, code: 0 } if modifiers.is_power_of_two() => {
            [16, 0, 224 + modifiers.trailing_zeros() as u8, 0]
        }
        Keyboard { modifiers, code } if modifiers & 0xf0 == 0 && code != 0 => {
            [16, modifiers, code, 0]
        }
        Media(usage) => {
            let [low, high] = usage.to_le_bytes();
            [48, low, high, 0]
        }
        Macro(_) => {
            bail!(t!(
                "Yongjiaxin: без чтения всей памяти макросов запись может стереть другие макросы",
                "Yongjiaxin: Writing without reading all macro memory may erase other macros"
            ))
        }
        _ => bail!(
            "{}",
            tf!(
                "Yongjiaxin не поддерживает назначение {binding:?}",
                "Yongjiaxin does not support the assignment {binding:?}"
            )
        ),
    })
}

pub(crate) fn supports_action(index: usize, binding: &Binding) -> bool {
    encode_binding(index, binding).is_ok()
}

fn send_performance(link: &Link, data: &[u8]) -> Result<()> {
    command(link, [SET_PERFORMANCE, 0, 0, 46, 1, 1, 0], data)
}

fn send_keys(link: &Link, data: &[u8]) -> Result<()> {
    command(link, [SET_KEYS, 0, 0, 32, 0, 0, 0], data)
}

fn reset(link: &Link, caps: &Capabilities) -> Result<()> {
    let keys = [
        32, 1, 0, 0, 32, 2, 0, 0, 32, 4, 0, 0, 32, 8, 0, 0, 32, 16, 0, 0, 33, 85, 0, 0, 33, 56, 1,
        0, 33, 56, 255, 0,
    ];
    let mut p = [0; FRAME_SIZE - HEADER_SIZE];
    p[..15].copy_from_slice(&[0, 1, 4, 6, 2, 144, 1, 32, 3, 64, 6, 128, 12, 0, 25]);
    p[15..17].copy_from_slice(&(caps.max_dpi as u16).to_le_bytes());
    p[17..19].copy_from_slice(&[144, 101]);
    p[41..45].copy_from_slice(&[1, 33, 8, 3]);
    send_keys(link, &keys)?;
    thread::sleep(Duration::from_millis(50));
    send_performance(link, &p)?;
    thread::sleep(Duration::from_millis(100));
    Ok(())
}

pub fn active_dpi(link: &Link) -> Result<u8> {
    let reply = query(link, GET_PERFORMANCE, 46)?;
    let p = &reply[HEADER_SIZE..];
    stages(p)?;
    Ok(p[4] - 1)
}

pub fn power(link: &Link) -> Result<(Option<u8>, bool)> {
    let battery = if link.receiver {
        let online = query(link, MOUSE_ONLINE, 1)?;
        ensure!(
            online[HEADER_SIZE] > 1,
            t!(
                "Мышь Yongjiaxin не отвечает. Пошевелите её и попробуйте снова",
                "The Yongjiaxin mouse is not responding. Move it and try again"
            )
        );
        let reply = query(link, GET_BATTERY, 2)?;
        let value = reply[HEADER_SIZE];
        if reply[HEADER_SIZE + 1] == 1 {
            None
        } else {
            ensure!(
                value <= 100,
                "{}",
                tf!(
                    "Yongjiaxin: неверный заряд батареи: {value}",
                    "Yongjiaxin: Invalid battery level: {value}"
                )
            );
            Some(value)
        }
    } else {
        None
    };
    Ok((battery, false))
}

pub fn read(link: &Link) -> Result<State> {
    let caps = capabilities(link.pid);
    let (battery, _) = power(link)?;
    let info = query(link, DEVICE_INFO, 18)?;
    let version = &info[HEADER_SIZE + 15..HEADER_SIZE + 18];
    let version = std::str::from_utf8(version)
        .unwrap_or_default()
        .trim_matches('\0');
    let p = query(link, GET_PERFORMANCE, 46)?;
    let keys = query(link, GET_KEYS, 32)?;
    Ok(State {
        battery,
        firmware: version.to_owned(),
        model: caps.name.into(),
        settings: performance_settings(&caps, &p[HEADER_SIZE..])?,
        buttons: keys[HEADER_SIZE..HEADER_SIZE + BUTTONS * 4]
            .chunks_exact(4)
            .map(decode_binding)
            .collect(),
        reset: true,
        ..State::default()
    })
}

pub fn write(link: &Link, change: &Change) -> Result<()> {
    let caps = capabilities(link.pid);
    match *change {
        Change::Set(key, value) => {
            let mut p = query(link, GET_PERFORMANCE, 46)?;
            set_performance(&caps, &mut p[HEADER_SIZE..], key, value)?;
            send_performance(link, &p[HEADER_SIZE..])?;
        }
        Change::Bind(button, ref binding) => {
            let encoded = encode_binding(button, binding)?;
            let mut keys = query(link, GET_KEYS, 32)?;
            let start = HEADER_SIZE + 4 * button;
            keys[start..start + 4].copy_from_slice(&encoded);
            send_keys(link, &keys[HEADER_SIZE..])?;
        }
        Change::Reset => return reset(link, &caps),
        Change::Pair => bail!(t!(
            "Драйвер Yongjiaxin не поддерживает сопряжение",
            "The Yongjiaxin driver does not support pairing"
        )),
    }
    thread::sleep(Duration::from_millis(50));
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn updates_only_the_selected_sensor_bit() {
        let caps = capabilities(6659);
        let mut p = [0; 56];
        p[3..5].copy_from_slice(&[6, 3]);
        p[42] = 0xd1;
        set_performance(&caps, &mut p, Key::MotionSync, 1).unwrap();
        set_performance(&caps, &mut p, Key::Ripple, 0).unwrap();
        assert_eq!(p[42], 0xe1);
    }

    #[test]
    fn dpi_and_color_do_not_overlap_at_last_stage() {
        let caps = capabilities(6659);
        let mut p = [0; 56];
        p[3..5].copy_from_slice(&[6, 6]);
        set_performance(&caps, &mut p, Key::DpiX(5), 36000).unwrap();
        set_performance(&caps, &mut p, Key::Color(5), 0x2488fe).unwrap();
        assert_eq!(&p[15..19], &[0xa0, 0x8c, 0, 0]);
        assert_eq!(&p[31..36], &[0, 0x24, 0x88, 0xfe, 0]);
        set_performance(&caps, &mut p, Key::DpiCount, 3).unwrap();
        assert_eq!(&p[3..5], &[3, 3]);
    }

    #[test]
    fn supports_right_modifier_alone_but_not_in_a_combo() {
        let right_alt = Binding::Keyboard {
            modifiers: 64,
            code: 0,
        };
        assert_eq!(encode_binding(4, &right_alt).unwrap(), [16, 0, 230, 0]);
        assert_eq!(decode_binding(&[16, 0, 230, 0]), right_alt);
        assert!(
            encode_binding(
                4,
                &Binding::Keyboard {
                    modifiers: 64,
                    code: 4
                }
            )
            .is_err()
        );
    }
}
