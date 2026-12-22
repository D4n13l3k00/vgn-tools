mod art;
mod color;
mod dpi;
mod geometry;
mod history;
pub(crate) mod icons;
mod keys;
mod navigation;
mod osd;
mod power;
mod settings;
mod updates;
mod view;
pub(crate) use view::quick::{close_quick, quick_click};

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
use settings::{APP_ACCENT, Settings};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use updates::{UpdateDialog, Updates};

#[derive(Clone)]
enum Action {
    Scan,
    ShowUpdates,
    CheckUpdates,
    InstallUpdate,
    CancelUpdate,
    SaveUpdate,
    ReleasePage,
    CloseUpdates,
    Finish(&'static str),
    Startup,
    SettingsTab(navigation::SettingsTab),
    Theme(settings::Theme),
    Scale(u8),
    Animations,
    DpiAccent,
    DpiLimit,
    RememberWindow,
    Favorite(String),
    HistoryDays(u8),
    FullAlert,
    Language(crate::i18n::Language),
    CloseToTray(bool),
    QuickPanel(bool),
    Osd(osd::OptionChange),
    PreviewOsd,
    AutomaticUpdates,
    Accent(u32),
    Percentage,
    Recalculate,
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
    Cancel,
    Confirm,
    Edit(Key),
    Swatch(u32),
    OpenDpiLimit,
    SplitAxes(u8, bool),
    LocalLevel(u8),
    SortLevels(bool),
    MoveLevel(u8, u8),
    Gradient,
    GradientEnd(bool),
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
    quick_open: bool,
    window_icon: crate::desktop::icon::WindowIcon,
    screens: Vec<crate::desktop::overlay::Screen>,
    power: power::Power,
    settings: Settings,
    geometry: geometry::Tracker,
    updates: Updates,
    update_dialog: UpdateDialog,
    io: Arc<Mutex<()>>,
    devices: Vec<Device>,
    selected: usize,
    state: Option<State>,
    finish: Option<&'static str>,
    page: Page,
    settings_tab: navigation::SettingsTab,
    hovered_page: Option<Page>,
    preview_hovered: bool,
    refresh_click: u64,
    // Only errors, active writes and feedback for explicit file operations.
    status: String,
    error: bool,
    busy: bool,
    exit: Exit,
    edit: Option<Edit>,
    gradient: Option<color::Gradient>,
    parts: Option<view::Parts>,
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
    fn refresh_preferences(&mut self, cx: &Context<Self>) {
        match self.settings_tab {
            navigation::SettingsTab::Startup => self.settings.refresh_startup(),
            navigation::SettingsTab::Indicator => {
                self.screens = crate::desktop::overlay::screens(cx)
            }
            _ => {}
        }
    }

    pub fn has_tray(&self) -> bool {
        self.tray.is_ok()
    }

    pub fn new(
        tx: async_channel::Sender<crate::desktop::tray::Event>,
        cx: &mut Context<Self>,
    ) -> Self {
        let settings = Settings::load();
        cx.set_reduce_motion(!settings.animations);
        cx.on_app_quit(|hub, _| {
            hub.store_placement();
            if let Err(e) = hub.power.history.flush() {
                eprintln!("{e:#}");
            }
            std::future::ready(())
        })
        .detach();
        let mut hub = Self {
            settings,
            geometry: Default::default(),
            focus: cx.focus_handle(),
            tray: crate::desktop::tray::install(tx, settings::accent()),
            quick_open: false,
            window_icon: Default::default(),
            screens: Vec::new(),
            power: power::Power::load(),
            updates: Updates::Idle,
            update_dialog: UpdateDialog::Closed,
            io: Arc::new(Mutex::new(())),
            devices: vec![],
            selected: 0,
            state: None,
            finish: None,
            page: Page::Dpi,
            settings_tab: navigation::SettingsTab::Interface,
            hovered_page: None,
            preview_hovered: false,
            refresh_click: 0,
            status: String::new(),
            error: false,
            busy: false,
            exit: Exit::Running,
            edit: None,
            gradient: None,
            parts: None,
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
        if std::env::args_os().any(|a| a == "--rolled-back") {
            hub.update_dialog = UpdateDialog::Open;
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
        if self.exit == Exit::AfterIo
            && !self.busy
            && !matches!(self.updates, Updates::Installing(_))
        {
            cx.quit();
        }
    }
    pub fn window_closed(&mut self, cx: &mut Context<Self>) {
        self.store_placement();
        self.window_icon = Default::default();
        if matches!(self.update_dialog, UpdateDialog::Closing(_)) {
            self.update_dialog = UpdateDialog::Closed;
        }
        self.power.track_dpi(self.track_osd());
        self.screens.clear();
        self.stop_capture();
        self.hovered_page = None;
        self.preview_hovered = false;
        self.refresh_click = 0;
        self.parts = None;
        if !self.settings.close_to_tray {
            self.exit = Exit::AfterIo;
            self.cancel_update(cx);
            self.finish_quit(cx);
        } else if self.exit == Exit::Confirm {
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
        self.gradient = None;
        self.pending.clear();
    }
    fn fail(&mut self, e: anyhow::Error) {
        self.error = true;
        self.status = format!("{e:#}");
    }
    pub fn scan(&mut self, cx: &mut Context<Self>) {
        if !self.busy && self.update_dialog == UpdateDialog::Closed && self.pending.is_empty() {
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
        let switched = match changes.as_slice() {
            [Change::Set(key @ (Key::ActiveDpi | Key::Profile), value)] => Some((*key, *value)),
            _ => None,
        };
        self.cancel();
        self.power.stop();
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
                                if let Some((key, target)) = switched
                                    && hub.setting(key).is_ok_and(|s| s.value == target)
                                {
                                    hub.show_osd(key, false, cx);
                                }
                            }
                            Some(Err(e)) => hub.fail(e),
                            None => {}
                        }
                    }
                }
                hub.refresh_sample();
                hub.show_power(cx);
                hub.schedule_power(cx);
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

    fn control_setting(&self, key: Key) -> Result<std::borrow::Cow<'_, Setting>> {
        use std::borrow::Cow;
        match self.settings.local_setting(key) {
            Some(local) => Ok(Cow::Owned(local)),
            None => self.setting(key).map(Cow::Borrowed),
        }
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
    fn apply_accent(&mut self, color: u32, cx: &mut Context<Self>) -> Result<()> {
        self.settings.set_accent(color)?;
        self.show_power(cx);
        Ok(())
    }

    fn accept(&mut self, cx: &mut Context<Self>) -> Result<()> {
        if self.gradient.is_some() {
            return self.apply_gradient(cx);
        }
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
        if edit.key == APP_ACCENT {
            self.apply_accent(value as u32, cx)?;
            self.edit = None;
            return Ok(());
        }
        self.choose(edit.key, value, cx)
    }
    fn handle(&mut self, action: Action, cx: &mut Context<Self>) -> Result<()> {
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
                    self.cancel_update(cx);
                    self.finish_quit(cx);
                }
                _ => {}
            }
            return Ok(());
        }
        if matches!(self.update_dialog, UpdateDialog::Closing(_)) {
            return Ok(());
        }
        if self.update_dialog == UpdateDialog::Open {
            match action {
                CloseUpdates if !matches!(self.updates, Updates::Installing(_)) => {
                    self.update_dialog.close()
                }
                CheckUpdates => self.check_updates(cx),
                InstallUpdate if !self.busy => self.install_update(None, cx),
                CancelUpdate => self.cancel_update(cx),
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
        if self.busy {
            return Ok(());
        }
        self.error = false;
        self.status.clear();
        match action {
            Scan => {
                self.refresh_click += 1;
                self.scan(cx);
            }
            Startup => self.settings.toggle_startup()?,
            Theme(theme) => {
                self.settings.update(|s| s.theme = theme)?;
                self.sync_theme(cx);
            }
            Scale(scale) => self.settings.update(|s| s.scale = scale)?,
            Animations => {
                self.settings.update(|s| s.animations = !s.animations)?;
                cx.set_reduce_motion(!self.settings.animations);
            }
            DpiAccent => {
                self.settings.update(|s| s.dpi_accent = !s.dpi_accent)?;
                self.show_power(cx);
            }
            DpiLimit => {
                self.settings.update(|s| s.limit_dpi = !s.limit_dpi)?;
                self.edit = None;
            }
            RememberWindow => self.settings.update(|s| {
                s.remember_window = !s.remember_window;
                if !s.remember_window {
                    s.window = None;
                }
            })?,
            Favorite(key) => self.settings.update(|s| {
                if let Some(i) = s.quick_favorites.iter().position(|k| k == &key) {
                    s.quick_favorites.remove(i);
                } else {
                    s.quick_favorites.push(key);
                }
            })?,
            Language(language) => {
                self.settings.set_language(language)?;
                if let Ok(tray) = &self.tray {
                    tray.localize();
                }
                self.show_power(cx);
            }
            CloseToTray(enabled) => self.settings.set_close_to_tray(enabled)?,
            QuickPanel(enabled) => self.settings.set_quick_panel(enabled)?,
            Osd(change) => {
                self.edit = None;
                self.settings.change_osd(change)?;
            }
            PreviewOsd => self.show_osd(Key::ActiveDpi, true, cx),
            AutomaticUpdates => {
                self.settings.toggle_updates()?;
                if self.settings.auto_update {
                    self.check_updates(cx);
                }
            }
            Accent(rgb) => self.apply_accent(rgb, cx)?,
            ShowUpdates => {
                self.stop_capture();
                self.update_dialog = UpdateDialog::Open;
                if crate::desktop::update::REPO.is_some() {
                    self.check_updates(cx);
                }
            }
            CloseUpdates | CheckUpdates | InstallUpdate | CancelUpdate | SaveUpdate
            | ReleasePage => {
                unreachable!()
            }
            Finish(name) => self.finish = Some(name),
            Percentage | Recalculate | HistoryDays(_) | FullAlert | Alerts | AddThreshold
            | DropThreshold(_) => self.configure_power(action, cx)?,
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
            SettingsTab(tab) => {
                self.cancel();
                self.settings_tab = tab;
                self.refresh_preferences(cx);
            }
            Page(page) => {
                ensure!(
                    self.has_page(page),
                    t!("Раздел недоступен", "Section unavailable")
                );
                self.cancel();
                self.page = page;
                if page == navigation::Page::App {
                    self.refresh_preferences(cx);
                }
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
                let value = if key == APP_ACCENT {
                    self.settings.accent as i32
                } else {
                    self.control_setting(key)?.value
                };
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
            OpenDpiLimit => {
                self.settings_tab = navigation::SettingsTab::Interface;
                self.handle(Page(navigation::Page::App), cx)?;
            }
            SortLevels(descending) => self.sort_levels(descending, cx)?,
            MoveLevel(from, to) => self.move_level(from, to, cx)?,
            Gradient => self.begin_gradient()?,
            GradientEnd(last) => self.gradient_end(last)?,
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
            Quit | ConfirmQuit | CancelQuit => unreachable!(),
        }
        Ok(())
    }
    fn key_down(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if self.exit == Exit::Confirm || self.update_dialog != UpdateDialog::Closed {
            if event.keystroke.key == "escape" {
                if self.exit == Exit::Confirm {
                    self.exit = Exit::Running;
                } else if !matches!(self.updates, Updates::Installing(_)) {
                    self.update_dialog.close();
                }
                cx.notify();
            }
            return;
        }
        if self.busy
            || (event.is_held
                && (self.edit.is_none() || !matches!(event.keystroke.key.as_str(), "up" | "down")))
        {
            return;
        }
        let stroke = &event.keystroke;
        let key = stroke.key.as_str();
        if key == "tab" && self.page == Page::Dpi && self.edit.is_none() && self.pending.is_empty()
        {
            if stroke.modifiers.shift {
                window.focus_prev(cx);
            } else {
                window.focus_next(cx);
            }
            return;
        }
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
            self.status.clear();
            self.error = false;
            if key == "enter" {
                self.accept(cx)
            } else if edit.picker.is_none() && matches!(key, "up" | "down") {
                let field = edit.key;
                let input = edit.input.parse().ok();
                if let Ok(s) = self.control_setting(field)
                    && let Some(next) =
                        self.settings
                            .adjacent(&s, input.unwrap_or(s.value), key == "up")
                {
                    let edit = self.edit.as_mut().unwrap();
                    edit.input = next.to_string();
                    edit.replace = true;
                }
                Ok(())
            } else {
                let color = edit.picker.is_some();
                if !color && stroke.modifiers.control && key == "c" {
                    cx.write_to_clipboard(ClipboardItem::new_string(edit.input.clone()));
                } else if !color && stroke.modifiers.control && key == "v" {
                    if let Some(text) = cx.read_from_clipboard().and_then(|item| item.text())
                        && let Ok(value) = text.trim().parse::<i32>()
                    {
                        edit.input = value.to_string();
                        edit.replace = true;
                    }
                } else if color && stroke.modifiers.control && key == "v" {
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
    matches!(
        key,
        APP_ACCENT | Key::Color(_) | Key::Extra("Цвет подсветки приёмника")
    )
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Exit {
    Running,
    Confirm,
    AfterIo,
}
