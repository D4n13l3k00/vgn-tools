use crate::ui::{
    Hub,
    settings::{self, Theme, mix},
};
use gpui::{Pixels, Window, WindowAppearance};
use std::cell::Cell;

pub(super) struct Palette {
    pub bg: u32,
    pub side: u32,
    pub panel: u32,
    pub button: u32,
    pub ink: u32,
    pub muted: u32,
    pub red: u32,
    pub header: u32,
    pub hover: u32,
    pub track: u32,
    pub border: u32,
    pub charging: u32,
}

static DARK: Palette = Palette {
    bg: 0x080808,
    side: 0x141414,
    panel: 0x1f1f1f,
    button: 0x363636,
    ink: 0xffffff,
    muted: 0xb2b2b2,
    red: 0xff826e,
    header: 0x101010,
    hover: 0x2a2a2a,
    track: 0x484848,
    border: 0x505050,
    charging: 0x6beaff,
};
static LIGHT: Palette = Palette {
    bg: 0xf1f3f5,
    side: 0xfafafa,
    panel: 0xffffff,
    button: 0xe7eaee,
    ink: 0x181b20,
    muted: 0x505965,
    red: 0xb32924,
    header: 0xffffff,
    hover: 0xdee3e9,
    track: 0xc3cbd3,
    border: 0xc7cdd4,
    charging: 0x006a83,
};

thread_local! {
    static PALETTE: Cell<&'static Palette> = const { Cell::new(&DARK) };
    static SCALE: Cell<f32> = const { Cell::new(1.) };
}

impl Hub {
    pub(in crate::ui) fn sync_theme(&self, cx: &gpui::App) {
        let light = match self.settings.theme {
            Theme::Light => true,
            Theme::Dark => false,
            Theme::System => matches!(
                cx.window_appearance(),
                WindowAppearance::Light | WindowAppearance::VibrantLight
            ),
        };
        PALETTE.set(if light { &LIGHT } else { &DARK });
    }
}

pub(super) fn theme() -> &'static Palette {
    PALETTE.get()
}

pub(super) fn light() -> bool {
    std::ptr::eq(theme(), &LIGHT)
}

// Keep the tray and brand mark bright; text on a light panel needs a darker shade.
pub(super) fn accent() -> u32 {
    let color = settings::accent();
    if !light() {
        return color;
    }
    let brightness = ((color >> 16) * 299 + (color >> 8 & 255) * 587 + (color & 255) * 114) / 1000;
    mix(0, color, 94 * 100 / brightness.max(94))
}

pub(super) fn px(value: f32) -> Pixels {
    gpui::px(value * SCALE.get())
}

pub(super) fn scale_window(window: &mut Window, percent: u8) {
    // Fixed pixel offsets (DPI rows, mouse diagram, slider thumbs) follow GPUI's rem units.
    let available = window.viewport_size().width.as_f32() / 910.;
    let factor = (f32::from(percent.clamp(85, 125)) / 100.).min(available.max(0.85));
    SCALE.set(factor);
    window.set_rem_size(px(16.));
}

pub(super) fn limited(percent: u8) -> bool {
    SCALE.get() * 100. + 0.5 < f32::from(percent)
}
