use crate::core::model::{Binding, Macro, Playback, Stroke, unknown_binding_label};
use gpui::Modifiers;
use std::sync::LazyLock;
use std::time::Instant;

pub static ACTIONS: LazyLock<[(&str, Binding); 34]> = LazyLock::new(|| {
    [
        (t!("Левая", "Left"), Binding::Mouse(1)),
        (t!("Правая", "Right"), Binding::Mouse(2)),
        (t!("Средняя", "Middle"), Binding::Mouse(3)),
        (t!("Назад", "Back"), Binding::Mouse(4)),
        (t!("Вперёд", "Forward"), Binding::Mouse(5)),
        (t!("Прокрутка вверх", "Scroll up"), Binding::WheelUp),
        (t!("Прокрутка вниз", "Scroll down"), Binding::WheelDown),
        (t!("Прокрутка влево", "Scroll left"), Binding::WheelLeft),
        (t!("Прокрутка вправо", "Scroll right"), Binding::WheelRight),
        (t!("Смена DPI", "Cycle DPI"), Binding::DpiCycle),
        ("DPI +", Binding::DpiUp),
        ("DPI −", Binding::DpiDown),
        (t!("Смена профиля", "Cycle profiles"), Binding::ProfileCycle),
        (t!("Тише", "Volume down"), Binding::Media(0xea)),
        (t!("Громче", "Volume up"), Binding::Media(0xe9)),
        (t!("Без звука", "Mute"), Binding::Media(0xe2)),
        (t!("Пуск / пауза", "Play / pause"), Binding::Media(0xcd)),
        (t!("Стоп", "Stop"), Binding::Media(0xb7)),
        (t!("Следующий", "Next track"), Binding::Media(0xb5)),
        (t!("Предыдущий", "Previous track"), Binding::Media(0xb6)),
        (t!("Яркость +", "Brightness up"), Binding::Media(111)),
        (t!("Яркость −", "Brightness down"), Binding::Media(112)),
        (t!("Медиаплеер", "Media player"), Binding::Media(387)),
        (t!("Почта", "Mail"), Binding::Media(394)),
        (t!("Калькулятор", "Calculator"), Binding::Media(402)),
        (t!("Мой компьютер", "This PC"), Binding::Media(404)),
        (t!("Домашняя страница", "Browser home"), Binding::Media(547)),
        (t!("Поиск", "Search"), Binding::Media(545)),
        (t!("Обновить страницу", "Refresh page"), Binding::Media(551)),
        (t!("Избранное", "Bookmarks"), Binding::Media(554)),
        (
            t!("Остановить загрузку", "Stop loading"),
            Binding::Media(550),
        ),
        (t!("Назад в браузере", "Browser back"), Binding::Media(549)),
        (
            t!("Вперёд в браузере", "Browser forward"),
            Binding::Media(548),
        ),
        (t!("Отключить", "Disable"), Binding::Disabled),
    ]
});

const SPECIAL: &[(u8, &str)] = &[
    (40, "enter"),
    (41, "escape"),
    (42, "backspace"),
    (43, "tab"),
    (44, "space"),
    (45, "-"),
    (46, "="),
    (47, "["),
    (48, "]"),
    (49, "\\"),
    (51, ";"),
    (52, "'"),
    (53, "`"),
    (54, ","),
    (55, "."),
    (56, "/"),
    (57, "capslock"),
    (70, "printscreen"),
    (71, "scrolllock"),
    (72, "pause"),
    (73, "insert"),
    (74, "home"),
    (75, "pageup"),
    (76, "delete"),
    (77, "end"),
    (78, "pagedown"),
    (79, "right"),
    (80, "left"),
    (81, "down"),
    (82, "up"),
    (224, "Ctrl"),
    (225, "Shift"),
    (226, "Alt"),
    (227, "Super"),
    (228, "RCtrl"),
    (229, "RShift"),
    (230, "RAlt"),
    (231, "RSuper"),
];

pub fn hid(key: &str) -> Option<u8> {
    match key.as_bytes() {
        [b'a'..=b'z'] => Some(key.as_bytes()[0] - b'a' + 4),
        [b'1'..=b'9'] => Some(key.as_bytes()[0] - b'1' + 30),
        [b'0'] => Some(39),
        [b'f', ..] => key[1..]
            .parse::<u8>()
            .ok()
            .filter(|n| (1..=12).contains(n))
            .map(|n| 57 + n),
        _ => SPECIAL.iter().find(|(_, s)| *s == key).map(|p| p.0),
    }
}

pub fn label(code: u8) -> String {
    match code {
        4..=29 => ((b'A' + code - 4) as char).to_string(),
        30..=39 => ((code - 29) % 10).to_string(),
        58..=69 => format!("F{}", code - 57),
        _ => SPECIAL
            .iter()
            .find(|p| p.0 == code)
            .map(|&(_, name)| {
                match name {
                    "enter" => "Enter",
                    "escape" => "Esc",
                    "backspace" => "Backspace",
                    "tab" => "Tab",
                    "space" => t!("Пробел", "Space"),
                    "capslock" => "Caps Lock",
                    "printscreen" => "Print Screen",
                    "scrolllock" => "Scroll Lock",
                    "pause" => "Pause",
                    "insert" => "Insert",
                    "home" => "Home",
                    "pageup" => "Page Up",
                    "delete" => "Delete",
                    "end" => "End",
                    "pagedown" => "Page Down",
                    "right" => t!("Стрелка вправо", "Right arrow"),
                    "left" => t!("Стрелка влево", "Left arrow"),
                    "down" => t!("Стрелка вниз", "Down arrow"),
                    "up" => t!("Стрелка вверх", "Up arrow"),
                    "RCtrl" => t!("Правый Ctrl", "Right Ctrl"),
                    "RShift" => t!("Правый Shift", "Right Shift"),
                    "RAlt" => t!("Правый Alt", "Right Alt"),
                    "RSuper" => t!("Правый Super", "Right Super"),
                    _ => name,
                }
                .to_owned()
            })
            .unwrap_or_else(|| format!("HID {code:#04x}")),
    }
}

pub fn modifiers(m: Modifiers) -> u8 {
    m.control as u8 | (m.shift as u8) << 1 | (m.alt as u8) << 2 | (m.platform as u8) << 3
}

pub fn describe(binding: &Binding) -> String {
    match binding {
        Binding::Keyboard { modifiers, code } => (0..8)
            .filter(|i| modifiers & (1 << i) != 0)
            .map(|i| label(224 + i))
            .chain(std::iter::once(label(*code)))
            .collect::<Vec<_>>()
            .join(" + "),
        Binding::Unknown(s) => unknown_binding_label(s),
        Binding::Burst { interval_ms, count } => {
            let count: String = if *count == 0 {
                t!("непрерывно", "continuous").into()
            } else {
                count.to_string()
            };
            tf!(
                "Серия кликов: {count}, интервал {interval_ms} мс",
                "Click burst: {count}, interval {interval_ms} ms"
            )
        }
        Binding::Macro(m) => tf!("Макрос · {} событий", "Macro · Events: {}", m.events.len()),
        _ => ACTIONS
            .iter()
            .find(|p| &p.1 == binding)
            .map(|p| p.0.to_owned())
            .unwrap_or_else(|| match binding {
                Binding::Mouse(code) => tf!("Кнопка мыши {code}", "Mouse button {code}"),
                Binding::Media(code) => tf!("Медиаклавиша {code}", "Media key {code}"),
                _ => unreachable!(),
            }),
    }
}

pub struct Recorder {
    pub data: Macro,
    pub active: bool,
    pub last: Option<Instant>,
    pub modifiers: u8,
}

impl Default for Recorder {
    fn default() -> Self {
        Self {
            data: Macro {
                playback: Playback::Count,
                events: vec![],
                repeats: 1,
            },
            active: false,
            last: None,
            modifiers: 0,
        }
    }
}
impl Recorder {
    pub fn push(&mut self, code: u8, down: bool) {
        if !self.active {
            return;
        }
        let held = self
            .data
            .events
            .iter()
            .rev()
            .find(|s| !s.mouse && s.code == code)
            .is_some_and(|s| s.down);
        if held == down {
            return;
        }
        let now = Instant::now();
        if let (Some(last), Some(prev)) = (self.last, self.data.events.last_mut()) {
            prev.delay_ms = now.duration_since(last).as_millis().clamp(1, 65535) as u16;
        }
        self.last = Some(now);
        self.data.events.push(Stroke {
            mouse: false,
            code,
            down,
            delay_ms: 20,
        });
    }
    pub fn update_modifiers(&mut self, mask: u8) {
        for i in 0..4 {
            if (self.modifiers ^ mask) & (1 << i) != 0 {
                self.push(224 + i, mask & (1 << i) != 0);
            }
        }
        self.modifiers = mask;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn shortcut_recording_ignores_repeats_and_rejects_stuck_keys() {
        let mut r = Recorder {
            active: true,
            ..Default::default()
        };
        r.update_modifiers(1);
        r.push(hid("c").unwrap(), true);
        r.push(6, true);
        r.push(6, false);
        assert!(r.data.validate().is_err());
        r.update_modifiers(0);
        r.data.validate().unwrap();
        assert_eq!(
            r.data.events.iter().map(|s| s.code).collect::<Vec<_>>(),
            [224, 6, 6, 224]
        );
    }
}
