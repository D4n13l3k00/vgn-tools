use anyhow::Result;
use gpui::Window;
use image::{Rgba, RgbaImage};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};

fn tint(accent: u32) -> impl Fn(&Rgba<u8>) -> [u8; 4] {
    let [_, r, g, b] = accent.to_be_bytes();
    move |pixel| {
        // The green channel of the original lime disk is its coverage over the black V.
        let coverage = u16::from(pixel[1].min(223));
        let shade = |c: u8| ((u16::from(c) * coverage + 111) / 223) as u8;
        [shade(r), shade(g), shade(b), pixel[3]]
    }
}

pub fn logo(accent: u32) -> RgbaImage {
    let source = &*crate::ICON;
    let mut rgba = Vec::with_capacity(source.len());
    rgba.extend(source.pixels().flat_map(tint(accent)));
    RgbaImage::from_raw(source.width(), source.height(), rgba).unwrap()
}

#[cfg(any(windows, test))]
fn icon_resource(accent: u32) -> Vec<u32> {
    let image = &*crate::ICON;
    let (width, height) = image.dimensions();
    let mask_stride = (width as usize).div_ceil(32);
    let color_end = 10 + width as usize * height as usize;
    let size = color_end + mask_stride * height as usize;
    // RT_ICON: DWORD-aligned BITMAPINFOHEADER, bottom-up BGRA, then a 1-bit AND mask.
    let mut data = Vec::with_capacity(size);
    data.extend([40, width, height * 2, (32 << 16) | 1, 0, 0, 0, 0, 0, 0]);
    let tint = tint(accent);
    for row in image.rows().rev() {
        data.extend(row.map(|pixel| argb(tint(pixel))));
    }
    data.resize(size, 0);
    for (row, mask) in image
        .rows()
        .rev()
        .zip(data[color_end..].chunks_exact_mut(mask_stride))
    {
        for (x, pixel) in row.enumerate() {
            if pixel[3] == 0 {
                let bit = 7 - x % 8 + (x % 32 / 8) * 8;
                mask[x / 32] |= 1 << bit;
            }
        }
    }
    data
}

fn argb([r, g, b, a]: [u8; 4]) -> u32 {
    u32::from_be_bytes([a, r, g, b])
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
        let data = icon_resource(accent);
        // Both slots borrow the HICON. Release the old one only after replacing both.
        unsafe {
            // u32 storage guarantees the DWORD alignment required by the Win32 loader.
            let bytes = std::slice::from_raw_parts(
                data.as_ptr().cast::<u8>(),
                std::mem::size_of_val(data.as_slice()),
            );
            let icon = windows::core::Owned::new(CreateIconFromResourceEx(
                bytes,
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
        let image = &*crate::ICON;
        let mut data = Vec::with_capacity(image.len() / 4 + 2);
        data.extend([image.width(), image.height()]);
        data.extend(image.pixels().map(tint(accent)).map(argb));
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

    #[test]
    fn native_icon_keeps_orientation_tint_and_transparency() {
        let data = icon_resource(0x56b5fa);
        let width = data[1] as usize;
        let height = data[2] as usize / 2;
        let stride = width.div_ceil(32);
        let pixels = &data[10..10 + width * height];
        let mask = &data[10 + width * height..];
        let pixel = |x, y| pixels[(height - 1 - y) * width + x];
        assert_eq!(pixel(128, 40), 0xff56b5fa);
        assert_eq!(pixel(80, 80), 0xff000000);
        assert_eq!(pixel(0, 0) >> 24, 0);
        assert_ne!(mask[(height - 1) * stride] & 0x80, 0);
        assert_eq!(mask[(height - 1 - 40) * stride + 4] & 0x80, 0);
    }
}
