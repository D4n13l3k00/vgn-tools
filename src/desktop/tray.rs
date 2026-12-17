use anyhow::Result;
use async_channel::Sender;
use tray_icon::{
    Icon, MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent,
    menu::{Menu, MenuEvent, MenuItem},
};

pub enum Event {
    Show,
    Refresh,
    Quit,
}

pub struct Tray {
    icon: TrayIcon,
    status: MenuItem,
}

impl Tray {
    pub fn update(
        &self,
        name: &str,
        level: Option<u8>,
        charging: bool,
        prefs: &super::battery::Preferences,
        accent: u32,
    ) -> Result<()> {
        let label = match level {
            Some(n) => format!(
                "{name} · {n}%{}",
                if charging {
                    t!(" · зарядка", " · charging")
                } else {
                    ""
                }
            ),
            None => name.to_owned(),
        };
        self.status.set_text(&label);
        self.icon.set_tooltip(Some(label))?;
        let image = match level.filter(|_| prefs.percentage) {
            Some(n) => Icon::from_rgba(digits(n, charging, prefs.low(n), accent), 32, 32)?,
            None => logo(accent)?,
        };
        self.icon.set_icon(Some(image))?;
        Ok(())
    }
}

// Draw a 3×5 font at integer scales so the shell can downsample to 16 px.
fn digits(level: u8, charging: bool, low: bool, accent: u32) -> Vec<u8> {
    const DIGITS: [[u8; 5]; 10] = [
        [7, 5, 5, 5, 7],
        [2, 6, 2, 2, 7],
        [7, 1, 7, 4, 7],
        [7, 1, 7, 1, 7],
        [5, 5, 7, 1, 1],
        [7, 4, 7, 1, 7],
        [7, 4, 7, 5, 7],
        [7, 1, 2, 2, 2],
        [7, 5, 7, 5, 7],
        [7, 5, 7, 1, 7],
    ];
    let text = level.to_string();
    let scale = if level == 100 { 2 } else { 4 };
    let left = (32 - (4 * text.len() - 1) * scale) / 2;
    let mut rgba = [20, 20, 20, 255].repeat(32 * 32);
    let [_, r, g, b] = accent.to_be_bytes();
    let color = [r, g, b, 255];
    let bar = if charging {
        [107, 234, 255, 255]
    } else if low {
        [255, 108, 75, 255]
    } else {
        color
    };
    for (i, digit) in text.bytes().enumerate() {
        for (row, bits) in DIGITS[(digit - b'0') as usize].iter().enumerate() {
            for col in 0..3 {
                if bits & (4 >> col) == 0 {
                    continue;
                }
                let x = left + (4 * i + col) * scale;
                let y = 4 + row * 4;
                for dy in 0..4 {
                    for dx in 0..scale {
                        let at = ((y + dy) * 32 + x + dx) * 4;
                        rgba[at..at + 4].copy_from_slice(&color);
                    }
                }
            }
        }
    }
    for y in 27..30 {
        for x in 2..2 + 28 * usize::from(level) / 100 {
            let at = (32 * y + x) * 4;
            rgba[at..at + 4].copy_from_slice(&bar);
        }
    }
    rgba
}

pub fn install(tx: Sender<Event>, accent: u32) -> Result<Tray> {
    let status = MenuItem::new("VGN Tools", false, None);
    let show = MenuItem::with_id(
        "show",
        t!("Открыть VGN Tools", "Open VGN Tools"),
        true,
        None,
    );
    let refresh = MenuItem::with_id(
        "refresh",
        t!("Обновить устройства", "Refresh devices"),
        true,
        None,
    );
    let quit = MenuItem::with_id("quit", t!("Выход", "Quit"), true, None);
    let menu = Menu::with_items(&[&status, &show, &refresh, &quit])?;
    let icon = TrayIconBuilder::new()
        .with_tooltip("VGN Tools")
        .with_menu(Box::new(menu))
        .with_menu_on_left_click(false)
        .with_icon(logo(accent)?)
        .build()?;
    let events = tx.clone();
    MenuEvent::set_event_handler(Some(std::sync::Arc::new(move |event: MenuEvent| {
        let _ = events.try_send(match event.id.as_ref() {
            "show" => Event::Show,
            "refresh" => Event::Refresh,
            "quit" => Event::Quit,
            _ => return,
        });
    })));
    TrayIconEvent::set_event_handler(Some(move |event: TrayIconEvent| {
        if matches!(
            event,
            TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            }
        ) {
            let _ = tx.try_send(Event::Show);
        }
    }));
    Ok(Tray { icon, status })
}

fn logo(accent: u32) -> Result<Icon> {
    let image = super::icon::logo(accent);
    let (width, height) = image.dimensions();
    Ok(Icon::from_rgba(image.into_raw(), width, height)?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn charge_icon_distinguishes_empty_low_and_full() {
        let bar = |pixels: &[u8]| {
            pixels[(27 * 32 + 2) * 4..(27 * 32 + 30) * 4]
                .chunks_exact(4)
                .filter(|p| p[0] != p[1])
                .count()
        };
        let accent = 0xff80bf;
        let empty = digits(0, false, true, accent);
        let low = digits(10, false, true, accent);
        let full = digits(100, true, false, accent);
        assert_eq!((bar(&empty), bar(&low), bar(&full)), (0, 2, 28));
        let lit = |pixels: &[u8], x: usize| pixels[(4 * 32 + x) * 4] > 20;
        assert!(lit(&empty, 10) && !lit(&empty, 2));
        assert!(lit(&full, 7) && lit(&full, 13) && lit(&full, 21));
        let normal = digits(10, false, false, accent);
        let charging = digits(10, true, true, accent);
        for pixels in [&low, &normal, &charging] {
            assert_eq!(&pixels[(4 * 32 + 6) * 4..][..4], &[255, 128, 191, 255]);
        }
        assert_ne!(low, charging);
        assert_ne!(low, normal);
    }
}
