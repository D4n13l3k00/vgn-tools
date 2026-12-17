use anyhow::Result;
use gpui::Window;
use image::RgbaImage;
use raw_window_handle::{HasWindowHandle, RawWindowHandle};

pub fn logo(accent: u32) -> RgbaImage {
    let [_, r, g, b] = accent.to_be_bytes();
    let mut image = crate::ICON.clone();
    // The green channel of the original lime disk is its coverage over the black V.
    for pixel in image.pixels_mut() {
        let coverage = u16::from(pixel[1].min(223));
        let tint = |c: u8| ((u16::from(c) * coverage + 111) / 223) as u8;
        pixel.0 = [tint(r), tint(g), tint(b), pixel[3]];
    }
    image
}

#[derive(Default)]
pub struct WindowIcon {
    accent: Option<u32>,
    #[cfg(windows)]
    handle: Option<windows::core::Owned<windows::Win32::UI::WindowsAndMessaging::HICON>>,
}

impl WindowIcon {
    pub fn sync(&mut self, window: &Window, accent: u32) {
        if self.accent != Some(accent) {
            self.accent = Some(accent);
            if let Err(err) = self.set(window, accent) {
                eprintln!("VGN Tools: window icon: {err:#}");
            }
        }
    }

    #[cfg(windows)]
    fn set(&mut self, window: &Window, accent: u32) -> Result<()> {
        use image::{ImageEncoder, codecs::png::PngEncoder};
        use windows::Win32::{
            Foundation::{HWND, LPARAM, WPARAM},
            UI::WindowsAndMessaging::{
                CreateIconFromResourceEx, ICON_BIG, ICON_SMALL, LR_DEFAULTCOLOR, SendMessageW,
                WM_SETICON,
            },
        };
        let RawWindowHandle::Win32(raw) = HasWindowHandle::window_handle(window)?.as_raw() else {
            return Ok(());
        };
        let image = logo(accent);
        let mut png = Vec::new();
        PngEncoder::new(&mut png).write_image(
            &image,
            image.width(),
            image.height(),
            image::ExtendedColorType::Rgba8,
        )?;
        // Both slots borrow the HICON. Release the old one only after replacing both.
        unsafe {
            let icon = windows::core::Owned::new(CreateIconFromResourceEx(
                &png,
                true,
                0x30000,
                0,
                0,
                LR_DEFAULTCOLOR,
            )?);
            for slot in [ICON_SMALL, ICON_BIG] {
                SendMessageW(
                    HWND(raw.hwnd.get() as _),
                    WM_SETICON,
                    Some(WPARAM(slot as usize)),
                    Some(LPARAM(icon.0 as isize)),
                );
            }
            self.handle = Some(icon);
        }
        Ok(())
    }

    #[cfg(target_os = "linux")]
    fn set(&mut self, window: &Window, accent: u32) -> Result<()> {
        use x11rb::{
            protocol::xproto::{AtomEnum, ConnectionExt, PropMode},
            wrapper::ConnectionExt as _,
        };
        let RawWindowHandle::Xcb(raw) = HasWindowHandle::window_handle(window)?.as_raw() else {
            // Wayland resolves the desktop icon from the application ID.
            return Ok(());
        };
        let (conn, _) = x11rb::connect(None)?;
        let atom = conn.intern_atom(false, b"_NET_WM_ICON")?.reply()?.atom;
        let image = logo(accent);
        let mut data = Vec::with_capacity(image.len() / 4 + 2);
        data.extend([image.width(), image.height()]);
        data.extend(
            image
                .pixels()
                .map(|p| u32::from_be_bytes([p[3], p[0], p[1], p[2]])),
        );
        conn.change_property32(
            PropMode::REPLACE,
            raw.window.get(),
            atom,
            AtomEnum::CARDINAL,
            &data,
        )?
        .check()?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accent_recolors_the_disk_but_not_the_letter_or_transparency() {
        let image = logo(0x56b5fa);
        assert_eq!(image[(128, 40)].0, [86, 181, 250, 255]);
        assert_eq!(image[(0, 0)][3], 0);
        assert_eq!(image[(80, 80)].0, [0, 0, 0, 255]);
    }
}
