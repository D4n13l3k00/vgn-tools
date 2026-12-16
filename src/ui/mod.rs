mod art;
mod color;
mod dpi;
mod keys;
mod navigation;
mod power;
mod updates;
mod view;

use crate::{
    core::{
        device::{self, Device},
        drivers,
        model::*,
    },
    desktop::tray::Tray,
    storage::{self, Profile},
};
use anyhow::{Context as _, Result, ensure};
use gpui::{ClipboardItem, Context, FocusHandle, KeyDownEvent, Window, prelude::*};
use keys::Recorder;
use navigation::Page;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use updates::Updates;

#[derive(Clone)]
enum Action {
    Scan,
    ShowUpdates,
    CheckUpdates,
    InstallUpdate,
    SaveUpdate,
    ReleasePage,
    CloseUpdates,
    Finish(&'static str),
    Percentage,
    Alerts,
    Threshold(i8),
    AddThreshold,
    DropThreshold(u8),
    TestAlert,
    Select(usize),
    Page(Page),
    Quit,
    ConfirmQuit,
    CancelQuit,
    Hide,
    Cancel,
    Confirm,
    Edit(Key),
    Swatch(u32),
    Step(Key, i32),
    SplitAxes(u8, bool),
    LocalLevel(u8),
    Choose(Key, i32),
    Accept,
    Button(usize),
    Assign(Binding),
    Shortcut,
    Interval(i16),
    Playback(Playback),
    Record,
    Clear,
    Repeat(i8),
    Delay(usize, i32),
    Remove(usize),
    Mouse(u8),
    BindMacro,
    SaveMacro,
    LoadMacro(PathBuf),
    Save,
    Copy,
    Paste,
    Load(PathBuf),
    Reset,
    Pair,
    Hub,
}

struct Edit {
    key: Key,
    input: String,
    replace: bool,
    picker: Option<color::Picker>,
}

pub struct Hub {
    pub focus: FocusHandle,
    tray: Result<Tray>,
    power: power::Power,
    updates: Updates,
    update_open: bool,
    io: Arc<Mutex<()>>,
    devices: Vec<Device>,
    selected: usize,
    state: Option<State>,
    finish: Option<&'static str>,
    page: Page,
    hovered_page: Option<Page>,
    preview_hovered: bool,
    refresh_hovered: bool,
    // Only errors, active writes and feedback for explicit file operations.
    status: String,
    error: bool,
    busy: bool,
    exit: Exit,
    edit: Option<Edit>,
    split_axes: bool,
    local_level: u8,
    drag: Option<(Key, gpui::Bounds<gpui::Pixels>)>,
    pending: Vec<Change>,
    button: usize,
    shortcut: bool,
    interval: u8,
    recorder: Recorder,
    files: Vec<PathBuf>,
}

impl Hub {
    pub fn has_tray(&self) -> bool {
        self.tray.is_ok()
    }

    pub fn new(tray: Result<Tray>, cx: &mut Context<Self>) -> Self {
        let mut hub = Self {
            focus: cx.focus_handle(),
            tray,
            power: power::Power::load(),
            updates: Updates::Idle,
            update_open: false,
            io: Arc::new(Mutex::new(())),
            devices: vec![],
            selected: 0,
            state: None,
            finish: None,
            page: Page::Dpi,
            hovered_page: None,
            preview_hovered: false,
            refresh_hovered: false,
            status: String::new(),
            error: false,
            busy: false,
            exit: Exit::Running,
            edit: None,
            split_axes: false,
            local_level: 0,
            drag: None,
            pending: vec![],
            button: 0,
            shortcut: false,
            interval: 50,
            recorder: Recorder::default(),
            files: vec![],
        };
        hub.scan(cx);
        Self::schedule_power(cx);
        if std::env::args_os().any(|a| a == "--rolled-back") {
            hub.update_open = true;
            hub.updates = Updates::Failed(
                t!(
                    "Новая версия не запустилась. Восстановили предыдущую.",
                    "The new version could not start. The previous version was restored."
                )
                .into(),
            );
        } else {
            hub.schedule_updates(cx);
        }
        hub
    }
    pub fn request_quit(&mut self, cx: &mut Context<Self>) {
        if self.exit == Exit::Running {
            self.stop_capture();
            self.exit = Exit::Confirm;
            cx.notify();
        }
    }
    fn finish_quit(&self, cx: &mut Context<Self>) {
        if self.exit == Exit::AfterIo && !self.busy && !matches!(self.updates, Updates::Installing)
        {
            cx.quit();
        }
    }
    pub fn window_closed(&mut self) {
        self.stop_capture();
        self.hovered_page = None;
        self.preview_hovered = false;
        self.refresh_hovered = false;
        if self.exit == Exit::Confirm {
            self.exit = Exit::Running;
        }
    }
    fn stop_capture(&mut self) {
        if self.drag.take().is_some() {
            self.edit = None;
        }
        if let Some(p) = self.edit.as_mut().and_then(|e| e.picker.as_mut()) {
            p.drag = None;
        }
        self.recorder.active = false;
        self.recorder.last = None;
        self.shortcut = false;
    }
    fn cancel(&mut self) {
        self.stop_capture();
        self.edit = None;
        self.pending.clear();
    }
    fn fail(&mut self, e: anyhow::Error) {
        self.error = true;
        self.status = format!("{e:#}");
    }
    pub fn scan(&mut self, cx: &mut Context<Self>) {
        if !self.busy && !self.update_open && self.pending.is_empty() {
            self.request(true, Vec::new(), cx);
        }
    }
    fn request(&mut self, scan: bool, changes: Vec<Change>, cx: &mut Context<Self>) {
        let target = self.devices.get(self.selected).cloned();
        let model = self
            .state
            .as_ref()
            .map(|s| s.model.clone())
            .unwrap_or_default();
        let slot = self
            .state
            .as_ref()
            .and_then(|s| s.setting(Key::Profile))
            .map(|s| s.value);
        let writing = !changes.is_empty();
        self.cancel();
        self.busy = true;
        self.error = false;
        self.status.clear();
        if writing {
            self.status.push_str(t!(
                "Не отключайте мышь до конца записи.",
                "Keep the mouse connected until the write finishes."
            ));
        }
        let io = self.io.clone();
        let task = cx.background_executor().spawn(async move {
            let _guard = io.lock().unwrap();
            let devices = if scan {
                Some(device::enumerate()?)
            } else {
                None
            };
            let selected = devices
                .as_ref()
                .and_then(|ds| ds.iter().position(|d| Some(d) == target.as_ref()))
                .unwrap_or(0);
            let current = match &devices {
                Some(ds) => ds.get(selected),
                None => target.as_ref(),
            };
            let result = current.map(|device| {
                let link = device.open()?;
                if writing {
                    link.apply(&model, slot, &changes)
                } else {
                    link.read()
                }
            });
            Ok::<_, anyhow::Error>((devices, selected, result))
        });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |hub, cx| {
                hub.busy = false;
                let waiting = hub.waiting_for_mouse();
                hub.state = None;
                hub.status.clear();
                match result {
                    Err(e) => hub.fail(e),
                    Ok((list, index, result)) => {
                        if let Some(list) = list {
                            hub.devices = list;
                            hub.selected = index;
                        }
                        match result {
                            Some(Ok(state)) => {
                                hub.button = hub.button.min(state.buttons.len().saturating_sub(1));
                                if !drivers::supports_playback(
                                    hub.devices[hub.selected].product.family,
                                    &state.firmware,
                                    hub.recorder.data.playback,
                                ) {
                                    hub.recorder.data.playback = Playback::Count;
                                }
                                if waiting
                                    && hub.page == Page::Device
                                    && state.setting(Key::DpiX(0)).is_some()
                                {
                                    hub.page = Page::Dpi;
                                }
                                hub.state = Some(state);
                            }
                            Some(Err(e)) => hub.fail(e),
                            None => {}
                        }
                    }
                }
                hub.show_power(cx);
                hub.finish_quit(cx);
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }
    fn state(&self) -> Result<&State> {
        self.state.as_ref().context(t!(
            "Сначала прочитайте настройки мыши",
            "Read the mouse settings first"
        ))
    }
    fn setting(&self, key: Key) -> Result<&Setting> {
        self.state()?
            .setting(key)
            .context(t!("Настройка недоступна", "Setting unavailable"))
    }
    fn stage(&mut self, changes: Vec<Change>) -> Result<()> {
        for change in &changes {
            self.state()?.validate(change)?;
        }
        self.cancel();
        self.pending = changes;
        self.status = if self.pending.is_empty() {
            t!("Настройки совпадают", "Settings already match")
        } else {
            ""
        }
        .into();
        Ok(())
    }
    fn load(&mut self, profile: Profile) -> Result<()> {
        self.stage(profile.changes(&self.devices[self.selected], self.state()?)?)
    }
    fn refresh_files(&mut self) -> Result<()> {
        self.files = match self.page {
            Page::Macros => storage::files("macros")?,
            Page::Profiles => storage::files("profiles")?,
            _ => vec![],
        };
        Ok(())
    }
    fn accept(&mut self, cx: &mut Context<Self>) -> Result<()> {
        let edit = self
            .edit
            .as_ref()
            .context(t!("Выберите настройку", "Select a setting"))?;
        let value = if edit.picker.is_some() {
            edit.hex().context(t!(
                "Введите шесть цифр цвета в формате RRGGBB",
                "Enter a six-digit color in RRGGBB format"
            ))? as i32
        } else {
            edit.input
                .parse()
                .context(t!("Введите целое число", "Enter a whole number"))?
        };
        self.choose(edit.key, value, cx)
    }
    fn handle(
        &mut self,
        action: Action,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<()> {
        use Action::*;
        if matches!(action, Quit) {
            self.request_quit(cx);
            return Ok(());
        }
        if self.exit == Exit::Confirm {
            match action {
                CancelQuit => self.exit = Exit::Running,
                ConfirmQuit => {
                    self.exit = Exit::AfterIo;
                    self.finish_quit(cx);
                }
                _ => {}
            }
            return Ok(());
        }
        if self.update_open {
            match action {
                CloseUpdates if !matches!(self.updates, Updates::Installing) => {
                    self.update_open = false
                }
                CheckUpdates => self.check_updates(cx),
                InstallUpdate if !self.busy => self.install_update(None, cx),
                SaveUpdate => self.save_update(cx),
                ReleasePage => {
                    if let Some(repo) = crate::desktop::update::REPO {
                        cx.open_url(&format!("https://github.com/{repo}/releases/latest"));
                    }
                }
                _ => {}
            }
            return Ok(());
        }
        if matches!(action, Hide) {
            window.remove_window();
            return Ok(());
        }
        if self.busy {
            return Ok(());
        }
        self.error = false;
        self.status.clear();
        match action {
            Scan => self.scan(cx),
            ShowUpdates => {
                self.stop_capture();
                self.update_open = true;
            }
            CloseUpdates | CheckUpdates | InstallUpdate | SaveUpdate | ReleasePage => {
                unreachable!()
            }
            Finish(name) => self.finish = Some(name),
            Percentage | Alerts | AddThreshold | DropThreshold(_) => {
                self.configure_power(action, cx)?
            }
            Threshold(delta) => {
                self.power.input = self.power.input.saturating_add_signed(delta).clamp(1, 99)
            }
            TestAlert => Self::send_alert(None, cx),
            Select(index) => {
                self.selected = index;
                self.finish = None;
                self.split_axes = false;
                self.local_level = 0;
                self.button = 0;
                self.state = None;
                self.cancel();
                self.request(false, Vec::new(), cx);
            }
            Page(page) => {
                ensure!(
                    self.has_page(page),
                    t!("Раздел недоступен", "Section unavailable")
                );
                self.cancel();
                self.page = page;
                self.preview_hovered = false;
                self.refresh_files()?;
            }
            Cancel => {
                self.cancel();
            }
            Confirm => {
                ensure!(!self.pending.is_empty(), t!("Нет изменений", "No changes"));
                let changes = std::mem::take(&mut self.pending);
                self.request(false, changes, cx);
            }
            Edit(key) => {
                let value = self.setting(key)?.value;
                self.edit = Some(self::Edit {
                    key,
                    input: if is_color(key) {
                        format!("{value:06X}")
                    } else {
                        value.to_string()
                    },
                    replace: true,
                    picker: is_color(key).then(|| color::Picker::new(value as u32)),
                });
            }
            Swatch(rgb) => {
                if let Some(edit) = self.edit.as_mut() {
                    edit.set_color(rgb);
                }
            }
            Step(key, delta) => {
                let s = self.setting(key)?;
                let value = self
                    .edit
                    .as_ref()
                    .filter(|e| e.key == key)
                    .and_then(|e| e.input.parse().ok())
                    .unwrap_or(s.value);
                let next = value.saturating_add(delta).clamp(s.min, s.max);
                self.choose(key, next, cx)?;
            }
            LocalLevel(i) => {
                self.local_level = i;
                self.split_axes = false;
                self.edit = None;
            }
            SplitAxes(i, separate) => {
                self.split_axes = separate;
                self.edit = None;
                if !separate {
                    let value = self.setting(Key::DpiX(i))?.value;
                    self.choose(Key::DpiY(i), value, cx)?;
                }
            }
            Choose(Key::DpiCount, n) if n < self.setting(Key::DpiCount)?.value => {
                self.stage(vec![Change::Set(Key::DpiCount, n)])?;
            }
            Choose(key, value) => self.choose(key, value, cx)?,
            Accept => self.accept(cx)?,
            Button(i) => {
                self.shortcut = false;
                self.button = i;
            }
            Assign(binding) => self.stage(vec![Change::Bind(self.button, binding)])?,
            Shortcut => self.shortcut = !self.shortcut,
            Interval(n) => self.interval = (i16::from(self.interval) + n).clamp(3, 255) as u8,
            Playback(mode) => self.recorder.data.playback = mode,
            Record => {
                self.recorder.active = !self.recorder.active;
                self.recorder.last = None;
                self.recorder.modifiers = 0;
            }
            Clear => self.recorder = Recorder::default(),
            Repeat(n) => {
                self.recorder.data.repeats = self
                    .recorder
                    .data
                    .repeats
                    .saturating_add_signed(n)
                    .clamp(1, 250)
            }
            Delay(i, n) => {
                let event = &mut self.recorder.data.events[i];
                event.delay_ms = (i32::from(event.delay_ms) + n).clamp(0, 65535) as u16;
            }
            Remove(i) => {
                self.recorder.data.events.remove(i);
            }
            Mouse(code) => {
                for down in [true, false] {
                    self.recorder.data.events.push(Stroke {
                        mouse: true,
                        code,
                        down,
                        delay_ms: 30,
                    });
                }
            }
            BindMacro => self.stage(vec![Change::Bind(
                self.button,
                Binding::Macro(self.recorder.data.clone()),
            )])?,
            SaveMacro => {
                self.recorder.data.validate()?;
                self.status = storage::save("macros", &self.recorder.data)?;
                self.refresh_files()?;
            }
            LoadMacro(path) => {
                let bytes = std::fs::read(path).context(t!(
                    "Не удалось открыть файл макроса",
                    "Could not open the macro file"
                ))?;
                let data: Macro = serde_json::from_slice(&bytes).context(t!(
                    "Не удалось прочитать макрос",
                    "Could not read the macro"
                ))?;
                data.validate()?;
                ensure!(
                    drivers::supports_playback(
                        self.devices[self.selected].product.family,
                        &self.state()?.firmware,
                        data.playback
                    ),
                    t!(
                        "Мышь не поддерживает этот режим повтора",
                        "The mouse does not support this playback mode"
                    )
                );
                self.recorder = Recorder {
                    data,
                    ..Default::default()
                };
            }
            Save | Copy => {
                let profile = Profile::capture(&self.devices[self.selected], self.state()?);
                if matches!(action, Copy) {
                    cx.write_to_clipboard(ClipboardItem::new_string(serde_json::to_string_pretty(
                        &profile,
                    )?));
                    self.status = t!(
                        "Профиль скопирован в буфер обмена",
                        "Profile copied to the clipboard"
                    )
                    .into();
                } else {
                    self.status = storage::save("profiles", &profile)?;
                    self.refresh_files()?;
                }
            }
            Paste => {
                let text = cx
                    .read_from_clipboard()
                    .and_then(|item| item.text())
                    .context(t!(
                        "Скопируйте JSON профиля в буфер обмена",
                        "Copy a JSON profile to the clipboard"
                    ))?;
                self.load(serde_json::from_str(&text).context(t!(
                    "Не удалось прочитать профиль",
                    "Could not read the profile"
                ))?)?;
            }
            Load(path) => {
                let bytes = std::fs::read(path).context(t!(
                    "Не удалось открыть файл профиля",
                    "Could not open the profile file"
                ))?;
                self.load(serde_json::from_slice(&bytes).context(t!(
                    "Не удалось прочитать профиль",
                    "Could not read the profile"
                ))?)?;
            }
            Reset => self.stage(vec![Change::Reset])?,
            Pair => self.stage(vec![Change::Pair])?,
            Hub => cx.open_url("https://hub.vgnlab.com/#/"),
            Quit | ConfirmQuit | CancelQuit | Hide => unreachable!(),
        }
        Ok(())
    }
    fn key_down(&mut self, event: &KeyDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        if self.exit == Exit::Confirm || self.update_open {
            if event.keystroke.key == "escape" {
                if self.exit == Exit::Confirm {
                    self.exit = Exit::Running;
                } else if !matches!(self.updates, Updates::Installing) {
                    self.update_open = false;
                }
                cx.notify();
            }
            return;
        }
        if event.is_held || self.busy {
            return;
        }
        let stroke = &event.keystroke;
        let key = stroke.key.as_str();
        let result = if key == "escape" {
            self.cancel();
            self.status.clear();
            Ok(())
        } else if self.recorder.active {
            if let Some(code) = keys::hid(key) {
                self.recorder.push(code, true);
            }
            Ok(())
        } else if self.shortcut {
            if let Some(code) = keys::hid(key) {
                let binding = Binding::Keyboard {
                    code,
                    modifiers: keys::modifiers(stroke.modifiers),
                };
                self.stage(vec![Change::Bind(self.button, binding)])
            } else {
                Err(anyhow::anyhow!(t!(
                    "Клавиша не распознана",
                    "Key not recognized"
                )))
            }
        } else if let Some(edit) = self.edit.as_mut() {
            if key == "enter" {
                self.accept(cx)
            } else {
                let color = edit.picker.is_some();
                if color && stroke.modifiers.control && key == "v" {
                    if let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) {
                        let text = text.trim().trim_start_matches('#');
                        if text.len() == 6 && text.bytes().all(|b| b.is_ascii_hexdigit()) {
                            edit.set_color(u32::from_str_radix(text, 16).unwrap());
                        }
                    }
                } else if color && stroke.modifiers.control && key == "c" {
                    cx.write_to_clipboard(ClipboardItem::new_string(format!("#{}", edit.input)));
                } else if key == "backspace" {
                    edit.input.pop();
                    edit.replace = false;
                } else if key.len() == 1
                    && (key.as_bytes()[0].is_ascii_digit()
                        || (color && key.as_bytes()[0].is_ascii_hexdigit())
                        || (!color && key == "-"))
                {
                    if edit.replace {
                        edit.input.clear();
                        edit.replace = false;
                    }
                    if edit.input.len() < if color { 6 } else { 9 } {
                        edit.input.push_str(&key.to_ascii_uppercase());
                        if color && let Some(rgb) = edit.hex() {
                            edit.set_color(rgb);
                        }
                    }
                }
                Ok(())
            }
        } else {
            return;
        };
        if let Err(e) = result {
            self.fail(e);
        }
        cx.notify();
    }
}

fn is_color(key: Key) -> bool {
    matches!(key, Key::Color(_) | Key::Extra("Цвет подсветки приёмника"))
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Exit {
    Running,
    Confirm,
    AfterIo,
}
