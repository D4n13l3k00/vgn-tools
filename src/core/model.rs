use serde::{Deserialize, Serialize};
use std::borrow::Cow;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize)]
pub enum Key {
    Profile,
    Rate,
    Lod,
    Sleep,
    Debounce,
    MotionSync,
    Ripple,
    AngleSnap,
    Rotation,
    Performance,
    SensorMode,
    LongRange,
    ScrollReverse,
    ReceiverLed,
    DelayMode,
    DpiCount,
    ActiveDpi,
    DpiX(u8),
    DpiY(u8),
    Color(u8),
    Extra(&'static str),
}

impl Key {
    pub(crate) fn label(self) -> Cow<'static, str> {
        use Key::*;
        let label = match self {
            Profile => t!("Профиль в памяти мыши", "Onboard profile"),
            Rate => t!("Частота опроса", "Polling rate"),
            Lod => t!("Высота отрыва", "Lift-off distance"),
            Sleep => t!("Переход в сон", "Sleep timeout"),
            Debounce => t!("Подавление дребезга", "Debounce"),
            MotionSync => "Motion Sync",
            Ripple => t!("Сглаживание движения", "Motion smoothing"),
            AngleSnap => t!("Выпрямление линий", "Angle snapping"),
            Rotation => t!("Поворот сенсора", "Sensor rotation"),
            Performance => t!("Высокая производительность", "High performance"),
            SensorMode => t!("Режим сенсора", "Sensor mode"),
            LongRange => t!("Увеличенная дальность", "Extended range"),
            ScrollReverse => t!("Обратная прокрутка", "Reverse scrolling"),
            ReceiverLed => t!("Индикатор приёмника", "Receiver indicator"),
            DelayMode => t!("Режим задержки", "Delay mode"),
            DpiCount => t!("Число уровней", "Number of levels"),
            ActiveDpi => t!("Активный уровень", "Active level"),
            DpiX(i) => return tf!("Уровень {} · X", "Level {} · X", i + 1).into(),
            DpiY(i) => return tf!("Уровень {} · Y", "Level {} · Y", i + 1).into(),
            Color(i) => return tf!("Цвет уровня {}", "Level {} color", i + 1).into(),
            Extra(s) => extra_key_label(s),
        };
        label.into()
    }
}

fn extra_key_label(name: &str) -> &str {
    macro_rules! labels {
        ($($ru:literal => $en:literal),+ $(,)?) => {
            match name {
                $($ru => t!($ru, $en),)+
                _ => name,
            }
        };
    }

    labels! {
        "Раздельные DPI по осям" => "Separate DPI per axis",
        "Автоматическое подавление дребезга" => "Automatic debounce",
        "Коррекция угла сенсора" => "Sensor angle correction",
        "Режим подсветки приёмника" => "Receiver lighting mode",
        "Цвет подсветки приёмника" => "Receiver lighting color",
        "Скорость подсветки приёмника" => "Receiver lighting speed",
        "Яркость подсветки приёмника" => "Receiver lighting brightness",
        "Частота сенсора 20 кГц" => "20 kHz sensor rate",
        "Фильтрация колеса, мс" => "Scroll wheel filtering, ms",
        "Подсветка DPI" => "DPI lighting",
        "Режим подсветки DPI" => "DPI lighting mode",
        "Скорость подсветки DPI" => "DPI lighting speed",
        "Яркость подсветки DPI" => "DPI lighting brightness",
        "Режим сенсора 20 000 кадров/с" => "20,000 FPS sensor mode",
        "Динамическая чувствительность DPI" => "Dynamic DPI sensitivity",
        "Точка срабатывания левой кнопки" => "Left button actuation point",
        "Точка срабатывания правой кнопки" => "Right button actuation point",
        "Быстрый триггер левой кнопки" => "Left button rapid trigger",
        "Быстрый триггер правой кнопки" => "Right button rapid trigger",
        "Тактильная отдача кнопок" => "Tactile button feedback",
        "Индикатор приёмника B" => "Receiver indicator B",
        "Индикатор приёмника C" => "Receiver indicator C",
        "Режим динамической чувствительности DPI" => "Dynamic DPI sensitivity mode",
        "Динамический DPI: скорость 1" => "Dynamic DPI: speed 1",
        "Динамический DPI: множитель 1 (×0,1)" => "Dynamic DPI: multiplier 1 (×0.1)",
        "Скорость точки 1 (отсчёты/мс)" => "Point 1 speed (counts/ms)",
        "Множитель точки 1 (×0,1)" => "Point 1 multiplier (×0.1)",
        "Динамический DPI: скорость 2" => "Dynamic DPI: speed 2",
        "Динамический DPI: множитель 2 (×0,1)" => "Dynamic DPI: multiplier 2 (×0.1)",
        "Скорость точки 2 (отсчёты/мс)" => "Point 2 speed (counts/ms)",
        "Множитель точки 2 (×0,1)" => "Point 2 multiplier (×0.1)",
        "Динамический DPI: скорость 3" => "Dynamic DPI: speed 3",
        "Динамический DPI: множитель 3 (×0,1)" => "Dynamic DPI: multiplier 3 (×0.1)",
        "Скорость точки 3 (отсчёты/мс)" => "Point 3 speed (counts/ms)",
        "Множитель точки 3 (×0,1)" => "Point 3 multiplier (×0.1)",
        "Динамический DPI: скорость 4" => "Dynamic DPI: speed 4",
        "Динамический DPI: множитель 4 (×0,1)" => "Dynamic DPI: multiplier 4 (×0.1)",
        "Скорость точки 4 (отсчёты/мс)" => "Point 4 speed (counts/ms)",
        "Множитель точки 4 (×0,1)" => "Point 4 multiplier (×0.1)",
        "Динамический DPI: скорость 5" => "Dynamic DPI: speed 5",
        "Динамический DPI: множитель 5 (×0,1)" => "Dynamic DPI: multiplier 5 (×0.1)",
        "Скорость точки 5 (отсчёты/мс)" => "Point 5 speed (counts/ms)",
        "Множитель точки 5 (×0,1)" => "Point 5 multiplier (×0.1)",
    }
}

// Model names are also used as profile identifiers. Only translate generic display names.
pub(crate) fn model_label(name: &str) -> &str {
    match name {
        "USB Receiver" => t!("USB-приёмник", "USB Receiver"),
        "VGN USB Receiver" => t!("USB-приёмник VGN", "VGN USB Receiver"),
        "VGN JM Mouse" => t!("Мышь VGN JM", "VGN JM Mouse"),
        "2.4G Wireless Mouse" => t!("Беспроводная мышь 2,4 ГГц", "2.4G Wireless Mouse"),
        _ => name,
    }
}

#[derive(Clone, Debug)]
pub struct Setting {
    pub key: Key,
    pub value: i32,
    pub min: i32,
    pub max: i32,
    pub step: i32,
    pub choices: Vec<i32>,
}

impl Setting {
    pub fn range(key: Key, value: i32, min: i32, max: i32, step: i32) -> Self {
        Self {
            key,
            value,
            min,
            max,
            step,
            choices: vec![],
        }
    }
    pub fn choice(key: Key, value: i32, choices: &[i32]) -> Self {
        Self {
            key,
            value,
            min: 0,
            max: 0,
            step: 0,
            choices: choices.to_vec(),
        }
    }
    pub fn toggle(key: Key, on: bool) -> Self {
        Self::range(key, on as i32, 0, 1, 1)
    }
    pub fn accepts(&self, value: i32) -> bool {
        if self.choices.is_empty() {
            self.step > 0
                && (self.min..=self.max).contains(&value)
                && (value - self.min) % self.step == 0
        } else {
            self.choices.contains(&value)
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Binding {
    Mouse(u8),
    WheelUp,
    WheelDown,
    WheelLeft,
    WheelRight,
    Burst { interval_ms: u8, count: u8 },
    DpiCycle,
    DpiUp,
    DpiDown,
    ProfileCycle,
    Keyboard { modifiers: u8, code: u8 },
    Media(u16),
    Disabled,
    Macro(Macro),
    Unknown(String),
}

// Unknown bindings keep their original diagnostics in serialized profiles.
pub(crate) fn unknown_binding_label(s: &str) -> String {
    match s {
        "Макрос: мышь возвращает только тип назначения" => {
            return t!(
                "Макрос: мышь возвращает только тип назначения",
                "Macro: the mouse reports only the assignment type"
            )
            .into();
        }
        "King: данные кнопки отсутствуют" => {
            return t!(
                "King: данные кнопки отсутствуют",
                "King: button data is missing"
            )
            .into();
        }
        _ => {}
    }
    if let Some(code) = s
        .strip_prefix("Макрос ")
        .and_then(|code| code.strip_suffix(" (режим повтора неизвестен)"))
    {
        return tf!(
            "Макрос {code} (режим повтора неизвестен)",
            "Macro {code} (repeat mode unknown)"
        );
    }
    if let Some(details) = s.strip_prefix("Действие King ") {
        return tf!("Действие King {details}", "King action {details}");
    }
    if let Some(details) = s.strip_prefix("Код кнопки King ") {
        return tf!("Код кнопки King {details}", "King button code {details}");
    }
    if let Some((slot, repeats)) = s
        .strip_prefix("Макрос LD: ячейка ")
        .and_then(|details| details.split_once(", повторов "))
    {
        return tf!(
            "Макрос LD: ячейка {slot}, повторов {repeats}",
            "LD macro: slot {slot}, repeats {repeats}"
        );
    }
    if let Some(details) = s.strip_prefix("Макрос LD ") {
        return tf!("Макрос LD {details}", "LD macro {details}");
    }
    if let Some((slot, mode)) = s
        .strip_prefix("Макрос RY, ячейка ")
        .and_then(|details| details.split_once(", режим "))
    {
        return tf!(
            "Макрос RY, ячейка {slot}, режим {mode}",
            "RY macro, slot {slot}, mode {mode}"
        );
    }
    if let Some(details) = s.strip_prefix("RY shortcut ") {
        return tf!("Сочетание RY {details}", "RY shortcut {details}");
    }
    if let Some(details) = s.strip_prefix("RY binding ") {
        return tf!("Назначение RY {details}", "RY binding {details}");
    }
    s.to_owned()
}

#[derive(Clone, Copy, Default, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub enum Playback {
    #[default]
    Count,
    Held,
    SameKey,
    AnyKey,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Macro {
    #[serde(default)]
    pub playback: Playback,
    pub repeats: u8,
    pub events: Vec<Stroke>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Stroke {
    pub mouse: bool,
    pub code: u8,
    pub down: bool,
    pub delay_ms: u16,
}

#[derive(Default, Debug)]
pub struct State {
    pub battery: Option<u8>,
    pub millivolts: Option<u16>,
    pub charging: bool,
    pub firmware: String,
    pub model: String,
    pub variant: Option<(u8, u8)>,
    pub settings: Vec<Setting>,
    pub buttons: Vec<Binding>,
    pub reset: bool,
    pub pair: bool,
    pub macros: bool,
    pub profile_cycle: bool,
}

#[derive(Clone, Debug)]
pub enum Change {
    Set(Key, i32),
    Bind(usize, Binding),
    Reset,
    Pair,
}

impl State {
    pub fn setting(&self, key: Key) -> Option<&Setting> {
        self.settings.iter().find(|s| s.key == key)
    }

    pub fn validate(&self, change: &Change) -> anyhow::Result<()> {
        use anyhow::{bail, ensure};
        match change {
            Change::Set(key, value) => ensure!(
                self.setting(*key).is_some_and(|s| s.accepts(*value)),
                "{}",
                tf!(
                    "Недопустимое значение {}: {value}",
                    "Invalid value for {}: {value}",
                    key.label()
                )
            ),
            Change::Bind(index, binding) => {
                ensure!(
                    *index < self.buttons.len(),
                    t!("Кнопка не найдена", "Button not found")
                );
                ensure!(
                    !matches!(binding, Binding::Unknown(_)),
                    t!("Неизвестное действие", "Unknown action")
                );
                if self.buttons[*index] == Binding::Mouse(1) && *binding != Binding::Mouse(1) {
                    ensure!(
                        self.buttons
                            .iter()
                            .filter(|b| **b == Binding::Mouse(1))
                            .count()
                            > 1,
                        t!(
                            "Сначала назначьте левый клик на другую кнопку",
                            "Assign left-click to another button first"
                        )
                    );
                }
                if let Binding::Burst { interval_ms, count } = binding {
                    ensure!(
                        *interval_ms >= 3 && *count <= 3,
                        t!(
                            "Интервал: 3–255 мс. Число кликов: 0–3.",
                            "Interval: 3–255 ms. Click count: 0–3."
                        )
                    );
                }
                if let Binding::Macro(m) = binding {
                    ensure!(
                        self.macros,
                        t!(
                            "Запись макросов не поддерживается",
                            "Writing macros is not supported"
                        )
                    );
                    m.validate()?;
                }
            }
            Change::Reset if !self.reset => bail!(t!("Сброс недоступен", "Reset is unavailable")),
            Change::Pair if !self.pair => {
                bail!(t!("Сопряжение недоступно", "Pairing is unavailable"))
            }
            _ => {}
        }
        Ok(())
    }
}

impl Macro {
    pub fn validate(&self) -> anyhow::Result<()> {
        use anyhow::ensure;
        ensure!(
            self.repeats > 0 && !self.events.is_empty(),
            t!("Пустой макрос", "Empty macro")
        );
        let mut held = std::collections::HashSet::new();
        for event in &self.events {
            let key = (event.mouse, event.code);
            ensure!(
                if event.mouse {
                    (1..=5).contains(&event.code)
                } else {
                    matches!(event.code, 4..=0xa4 | 0xe0..=0xe7)
                },
                t!("Неверный код кнопки", "Invalid button code")
            );
            ensure!(
                if event.down {
                    held.insert(key)
                } else {
                    held.remove(&key)
                },
                t!("Нарушен порядок нажатий", "Invalid press and release order")
            );
        }
        ensure!(
            held.is_empty(),
            t!(
                "Не все кнопки отпущены",
                "Some keys or buttons are still held down"
            )
        );
        Ok(())
    }
}
