use gpui::{App, Bounds, DisplayId, Pixels, Point, Window, point, px, size};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};

pub struct Screen {
    pub key: String,
    pub id: DisplayId,
    pub bounds: Bounds<Pixels>,
    // Unlike logical Windows display bounds, these share a single desktop scale.
    pub map_bounds: Bounds<Pixels>,
    pub primary: bool,
    pub pointer: bool,
}

pub fn select(mut screens: Vec<Screen>, key: &str) -> Option<Screen> {
    let index = screens
        .iter()
        .position(|s| match key {
            "cursor" => s.pointer,
            "primary" => s.primary,
            _ => s.key == key,
        })
        .or_else(|| screens.iter().position(|s| s.primary))
        .unwrap_or(0);
    (!screens.is_empty()).then(|| screens.swap_remove(index))
}

#[cfg(windows)]
pub fn screens(cx: &App) -> Vec<Screen> {
    use windows_sys::Win32::{
        Foundation::POINT,
        Graphics::Gdi::{GetMonitorInfoW, MONITOR_DEFAULTTOPRIMARY, MONITORINFO, MonitorFromPoint},
        UI::WindowsAndMessaging::GetCursorPos,
    };
    let mut pt = POINT::default();
    let monitor = unsafe {
        GetCursorPos(&mut pt);
        MonitorFromPoint(pt, MONITOR_DEFAULTTOPRIMARY)
    };
    let primary = cx.primary_display().map(|d| d.id());
    cx.displays()
        .into_iter()
        .map(|d| {
            let id = d.id();
            let bounds = d.visible_bounds();
            let mut info = MONITORINFO {
                cbSize: size_of::<MONITORINFO>() as u32,
                ..Default::default()
            };
            let map_bounds = if unsafe { GetMonitorInfoW(u64::from(id) as _, &mut info) } != 0 {
                let area = info.rcWork;
                Bounds::new(
                    point(px(area.left as f32), px(area.top as f32)),
                    size(
                        px((area.right - area.left) as f32),
                        px((area.bottom - area.top) as f32),
                    ),
                )
            } else {
                bounds
            };
            Screen {
                key: d
                    .uuid()
                    .map(|id| id.to_string())
                    .unwrap_or_else(|_| u64::from(id).to_string()),
                id,
                bounds,
                map_bounds,
                primary: Some(id) == primary,
                pointer: u64::from(id) == monitor as u64,
            }
        })
        .collect()
}

#[cfg(windows)]
pub fn fullscreen(screen: &Screen) -> bool {
    use windows_sys::Win32::{Foundation::RECT, Graphics::Gdi::*, UI::WindowsAndMessaging::*};
    unsafe {
        let hwnd = GetForegroundWindow();
        if hwnd.is_null() || hwnd == GetDesktopWindow() || hwnd == GetShellWindow() {
            return false;
        }
        let monitor = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST);
        let mut info = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        let mut r = RECT::default();
        if monitor as u64 != u64::from(screen.id)
            || GetMonitorInfoW(monitor, &mut info) == 0
            || GetWindowRect(hwnd, &mut r) == 0
        {
            return false;
        }
        let b = info.rcMonitor;
        r.left <= b.left
            && r.right >= b.right
            && r.top <= b.top
            && r.bottom >= b.bottom
            && IsZoomed(hwnd) == 0
    }
}

#[cfg(windows)]
pub fn resize_panel(window: &mut Window, bounds: Bounds<Pixels>) -> anyhow::Result<()> {
    use windows_sys::Win32::{
        Foundation::{POINT, RECT},
        Graphics::Gdi::ClientToScreen,
        UI::WindowsAndMessaging::*,
    };
    if let RawWindowHandle::Win32(raw) = HasWindowHandle::window_handle(window)?.as_raw() {
        let hwnd = raw.hwnd.get() as _;
        let mut frame = RECT::default();
        let scale = window.scale_factor();
        unsafe {
            let mut client = POINT::default();
            if GetWindowRect(hwnd, &mut frame) == 0 || ClientToScreen(hwnd, &mut client) == 0 {
                return Err(std::io::Error::last_os_error().into());
            }
            // Let GPUI dispatch WM_SIZE after paint, when its resize callback can
            // borrow the window again. Only move the anchor synchronously.
            let left = (bounds.origin.x.as_f32() * scale).round() as i32 + frame.left - client.x;
            let top = (bounds.origin.y.as_f32() * scale).round() as i32 + frame.top - client.y;
            if SetWindowPos(
                hwnd,
                std::ptr::null_mut(),
                left,
                top,
                0,
                0,
                SWP_NOACTIVATE | SWP_NOZORDER | SWP_NOSIZE,
            ) == 0
            {
                return Err(std::io::Error::last_os_error().into());
            }
        }
        window.resize(bounds.size);
    }
    Ok(())
}

#[cfg(windows)]
pub struct Popup {
    hwnd: windows_sys::Win32::Foundation::HWND,
    scale: f32,
    client_offset: (i32, i32),
    _cursor: GripCursor,
}

// GPUI's Windows backend maps both hand cursors to the arrow. Use a monochrome
// closed hand during mouse capture and restore the old cursor on release.
#[cfg(windows)]
struct GripCursor {
    hand: windows_sys::Win32::UI::WindowsAndMessaging::HCURSOR,
    previous: windows_sys::Win32::UI::WindowsAndMessaging::HCURSOR,
}

#[cfg(windows)]
impl GripCursor {
    fn capture() -> Self {
        use windows_sys::Win32::UI::WindowsAndMessaging::{CreateCursor, SetCursor};
        let mut and = [u32::MAX; 32];
        let mut xor = [0u32; 32];
        for (row, pixels) in [
            "     ## ##",
            "  ###  #  ###",
            " #  #  #  #  #",
            " #  #  #  #  #",
            " #  #  #  #  #",
            " #           #",
            "##           #",
            "#            #",
            "#            #",
            " #           #",
            "  #         #",
            "   #        #",
            "    #      #",
            "    #      #",
            "    ########",
        ]
        .iter()
        .enumerate()
        {
            let first = pixels.find('#').unwrap();
            let last = pixels.rfind('#').unwrap();
            for x in first..=last {
                let bit = (1u32 << (23 - x)).to_be();
                and[row + 8] &= !bit;
                if pixels.as_bytes()[x] == b' ' && row > 0 {
                    xor[row + 8] |= bit;
                }
            }
        }
        unsafe {
            let hand = CreateCursor(
                std::ptr::null_mut(),
                15,
                15,
                32,
                32,
                and.as_ptr().cast(),
                xor.as_ptr().cast(),
            );
            let previous = if hand.is_null() {
                std::ptr::null_mut()
            } else {
                SetCursor(hand)
            };
            Self { hand, previous }
        }
    }
}

#[cfg(windows)]
impl Drop for GripCursor {
    fn drop(&mut self) {
        use windows_sys::Win32::UI::WindowsAndMessaging::{DestroyCursor, GetCursor, SetCursor};
        if !self.hand.is_null() {
            unsafe {
                if GetCursor() == self.hand {
                    SetCursor(self.previous);
                }
                DestroyCursor(self.hand);
            }
        }
    }
}

#[cfg(windows)]
impl Popup {
    pub fn new(window: &Window) -> anyhow::Result<Self> {
        use windows_sys::Win32::{
            Foundation::{POINT, RECT},
            Graphics::Gdi::ClientToScreen,
            UI::WindowsAndMessaging::GetWindowRect,
        };
        let RawWindowHandle::Win32(raw) = HasWindowHandle::window_handle(window)?.as_raw() else {
            anyhow::bail!("Expected a Win32 preview window");
        };
        let hwnd = raw.hwnd.get() as _;
        let mut frame = RECT::default();
        let mut client = POINT::default();
        if unsafe { GetWindowRect(hwnd, &mut frame) == 0 || ClientToScreen(hwnd, &mut client) == 0 }
        {
            return Err(std::io::Error::last_os_error().into());
        }
        Ok(Self {
            hwnd,
            scale: window.scale_factor(),
            client_offset: (client.x - frame.left, client.y - frame.top),
            _cursor: GripCursor::capture(),
        })
    }

    pub fn pointer(&self) -> anyhow::Result<Point<Pixels>> {
        use windows_sys::Win32::{Foundation::POINT, UI::WindowsAndMessaging::GetCursorPos};
        let mut cursor = POINT::default();
        if unsafe { GetCursorPos(&mut cursor) } == 0 {
            return Err(std::io::Error::last_os_error().into());
        }
        Ok(point(
            px(cursor.x as f32 / self.scale),
            px(cursor.y as f32 / self.scale),
        ))
    }

    pub fn pointer_on(&self, screen: &Screen) -> anyhow::Result<Point<Pixels>> {
        let scale = screen.map_bounds.size.width / screen.bounds.size.width;
        Ok(self.pointer()? * (self.scale / scale))
    }

    pub fn move_to(&self, origin: Point<Pixels>) -> anyhow::Result<()> {
        use windows_sys::Win32::UI::WindowsAndMessaging::*;
        let x = (origin.x.as_f32() * self.scale).round() as i32 - self.client_offset.0;
        let y = (origin.y.as_f32() * self.scale).round() as i32 - self.client_offset.1;
        if unsafe {
            SetWindowPos(
                self.hwnd,
                std::ptr::null_mut(),
                x,
                y,
                0,
                0,
                SWP_NOACTIVATE | SWP_NOZORDER | SWP_NOSIZE,
            )
        } == 0
        {
            return Err(std::io::Error::last_os_error().into());
        }
        Ok(())
    }
}

#[cfg(windows)]
pub fn remove_frame(window: &Window) -> anyhow::Result<()> {
    use windows_sys::Win32::UI::WindowsAndMessaging::*;
    if let RawWindowHandle::Win32(raw) = HasWindowHandle::window_handle(window)?.as_raw() {
        let hwnd = raw.hwnd.get() as _;
        // GPUI creates overlapped popups. Windows adds a caption whose top
        // edge remains visible through the transparent corners of the OSD.
        unsafe {
            let mut client = windows_sys::Win32::Foundation::RECT::default();
            let mut origin = windows_sys::Win32::Foundation::POINT::default();
            if GetClientRect(hwnd, &mut client) == 0
                || windows_sys::Win32::Graphics::Gdi::ClientToScreen(hwnd, &mut origin) == 0
            {
                return Err(std::io::Error::last_os_error().into());
            }
            let style = GetWindowLongW(hwnd, GWL_STYLE) as u32;
            let popup = (style & !(WS_CAPTION | WS_THICKFRAME)) | WS_POPUP;
            if SetWindowLongW(hwnd, GWL_STYLE, popup as i32) == 0
                || SetWindowPos(
                    hwnd,
                    std::ptr::null_mut(),
                    origin.x,
                    origin.y,
                    client.right,
                    client.bottom,
                    SWP_FRAMECHANGED | SWP_NOACTIVATE | SWP_NOZORDER,
                ) == 0
            {
                return Err(std::io::Error::last_os_error().into());
            }
        }
    }
    Ok(())
}

#[cfg(windows)]
pub fn ignore_input(window: &Window) -> anyhow::Result<()> {
    use windows_sys::Win32::UI::WindowsAndMessaging::*;
    if let RawWindowHandle::Win32(raw) = HasWindowHandle::window_handle(window)?.as_raw() {
        let hwnd = raw.hwnd.get() as _;
        unsafe {
            let style = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
            SetWindowLongPtrW(
                hwnd,
                GWL_EXSTYLE,
                style | (WS_EX_NOACTIVATE | WS_EX_TRANSPARENT | WS_EX_LAYERED) as isize,
            );
            SetLayeredWindowAttributes(hwnd, 0, 255, LWA_ALPHA);
        }
    }
    Ok(())
}

#[cfg(target_os = "linux")]
pub use x11::*;

#[cfg(target_os = "linux")]
mod x11 {
    use super::*;
    use x11rb::{
        connection::Connection,
        protocol::{
            randr::ConnectionExt as _,
            shape::{ConnectionExt as _, SK, SO},
            xproto::{AtomEnum, ClipOrdering, ConnectionExt as _},
        },
    };

    pub fn screens(cx: &App) -> Vec<Screen> {
        if cx.compositor_name() != "X11" {
            return vec![];
        }
        let Some(d) = cx.primary_display() else {
            return vec![];
        };
        monitors(d.id(), d.bounds().size.width).unwrap_or_default()
    }

    fn monitors(id: DisplayId, width: Pixels) -> anyhow::Result<Vec<Screen>> {
        let (c, i) = x11rb::connect(None)?;
        let root = &c.setup().roots[i];
        let pos = c.query_pointer(root.root)?.reply()?;
        let scale = width / f32::from(root.width_in_pixels);
        let mut result = Vec::new();
        for m in c.randr_get_monitors(root.root, true)?.reply()?.monitors {
            let name = c.get_atom_name(m.name)?.reply()?.name;
            let bounds = Bounds::new(
                point(scale * f32::from(m.x), scale * f32::from(m.y)),
                size(scale * f32::from(m.width), scale * f32::from(m.height)),
            );
            let pointer = bounds.contains(&point(
                scale * f32::from(pos.root_x),
                scale * f32::from(pos.root_y),
            ));
            result.push(Screen {
                key: String::from_utf8_lossy(&name).into_owned(),
                id,
                bounds,
                map_bounds: bounds,
                primary: m.primary,
                pointer,
            });
        }
        if result.is_empty() {
            let bounds = Bounds::new(
                point(px(0.), px(0.)),
                size(width, scale * f32::from(root.height_in_pixels)),
            );
            result.push(Screen {
                key: "X11".into(),
                id,
                bounds,
                map_bounds: bounds,
                primary: true,
                pointer: true,
            });
        }
        Ok(result)
    }

    pub fn fullscreen(_: &Screen) -> bool {
        active_fullscreen().unwrap_or(false)
    }
    fn active_fullscreen() -> anyhow::Result<bool> {
        let (c, i) = x11rb::connect(None)?;
        let atom =
            |name: &[u8]| -> anyhow::Result<u32> { Ok(c.intern_atom(true, name)?.reply()?.atom) };
        let active = c
            .get_property(
                false,
                c.setup().roots[i].root,
                atom(b"_NET_ACTIVE_WINDOW")?,
                AtomEnum::WINDOW,
                0,
                1,
            )?
            .reply()?;
        let Some(id) = active.value32().and_then(|mut it| it.next()) else {
            return Ok(false);
        };
        let full = atom(b"_NET_WM_STATE_FULLSCREEN")?;
        let state = c
            .get_property(false, id, atom(b"_NET_WM_STATE")?, AtomEnum::ATOM, 0, 128)?
            .reply()?;
        Ok(state.value32().is_some_and(|mut it| it.any(|a| a == full)))
    }

    pub fn resize_panel(window: &Window, bounds: Bounds<Pixels>) -> anyhow::Result<()> {
        if let RawWindowHandle::Xcb(raw) = HasWindowHandle::window_handle(window)?.as_raw() {
            let (c, _) = x11rb::connect(None)?;
            let scale = window.scale_factor();
            let config = x11rb::protocol::xproto::ConfigureWindowAux::new()
                .x((bounds.origin.x.as_f32() * scale).round() as i32)
                .width((bounds.size.width.as_f32() * scale).round() as u32)
                .y((bounds.origin.y.as_f32() * scale).round() as i32)
                .height((bounds.size.height.as_f32() * scale).round() as u32);
            c.configure_window(raw.window.get(), &config)?.check()?;
        }
        Ok(())
    }

    pub struct Popup {
        connection: x11rb::rust_connection::RustConnection,
        window: u32,
        scale: f32,
    }

    impl Popup {
        pub fn new(window: &Window) -> anyhow::Result<Self> {
            let RawWindowHandle::Xcb(raw) = HasWindowHandle::window_handle(window)?.as_raw() else {
                anyhow::bail!("Expected an X11 preview window");
            };
            let (connection, _) = x11rb::connect(None)?;
            Ok(Self {
                connection,
                window: raw.window.get(),
                scale: window.scale_factor(),
            })
        }

        pub fn pointer(&self) -> anyhow::Result<Point<Pixels>> {
            let pointer = self.connection.query_pointer(self.window)?.reply()?;
            Ok(point(
                px(f32::from(pointer.root_x) / self.scale),
                px(f32::from(pointer.root_y) / self.scale),
            ))
        }

        pub fn pointer_on(&self, _: &Screen) -> anyhow::Result<Point<Pixels>> {
            self.pointer()
        }

        pub fn move_to(&self, origin: Point<Pixels>) -> anyhow::Result<()> {
            let config = x11rb::protocol::xproto::ConfigureWindowAux::new()
                .x((origin.x.as_f32() * self.scale).round() as i32)
                .y((origin.y.as_f32() * self.scale).round() as i32);
            self.connection
                .configure_window(self.window, &config)?
                .check()?;
            Ok(())
        }
    }

    pub fn ignore_input(window: &Window) -> anyhow::Result<()> {
        if let RawWindowHandle::Xcb(raw) = HasWindowHandle::window_handle(window)?.as_raw() {
            let (c, _) = x11rb::connect(None)?;
            c.shape_rectangles(
                SO::SET,
                SK::INPUT,
                ClipOrdering::UNSORTED,
                raw.window.get(),
                0,
                0,
                &[],
            )?
            .check()?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn choose_monitor_and_fall_back_after_unplug() {
        let screens = || {
            vec![
                Screen {
                    key: "external".into(),
                    id: DisplayId::new(1),
                    bounds: Bounds::default(),
                    map_bounds: Bounds::default(),
                    primary: false,
                    pointer: true,
                },
                Screen {
                    key: "laptop".into(),
                    id: DisplayId::new(2),
                    bounds: Bounds::default(),
                    map_bounds: Bounds::default(),
                    primary: true,
                    pointer: false,
                },
            ]
        };
        for (key, expected) in [
            ("cursor", "external"),
            ("primary", "laptop"),
            ("external", "external"),
            ("laptop", "laptop"),
            ("missing", "laptop"),
        ] {
            assert_eq!(select(screens(), key).unwrap().key, expected);
        }
        assert!(select(vec![], "cursor").is_none());
    }
}
