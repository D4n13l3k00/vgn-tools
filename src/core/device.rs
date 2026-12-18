use super::{
    catalog::{Product, identify},
    drivers,
    model::*,
};
use anyhow::{Context, Result, bail, ensure};
use hidapi::{HidApi, HidDevice};
use std::ffi::CString;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Device {
    path: CString,
    history_id: u64,
    pub vid: u16,
    pub pid: u16,
    pub product: Product,
}

// open_path does not use hidapi's snapshot. Reuse an empty context, not a
// device handle: each request still gets its own fresh input queue.
#[cfg(windows)]
static OPEN_CONTEXT: std::sync::OnceLock<HidApi> = std::sync::OnceLock::new();

fn history_id(info: &hidapi::DeviceInfo) -> u64 {
    use sha2::{Digest, Sha256};
    let serial = info.serial_number().filter(|s| !s.is_empty());
    let identity = serial.map_or_else(|| info.path().to_bytes(), str::as_bytes);
    let hash = Sha256::digest(identity);
    u64::from_le_bytes(hash[..8].try_into().unwrap())
}

pub fn enumerate() -> Result<Vec<Device>> {
    let api = HidApi::new().with_context(|| {
        t!(
            "Не удалось инициализировать HID",
            "Could not initialize HID"
        )
    })?;
    let mut list = Vec::new();
    for info in api.device_list() {
        let (vid, pid) = (info.vendor_id(), info.product_id());
        if let Some(product) = identify(vid, pid, info.usage_page(), info.usage()) {
            list.push(Device {
                path: info.path().to_owned(),
                history_id: history_id(info),
                vid,
                pid,
                product,
            });
        }
    }
    #[cfg(windows)]
    OPEN_CONTEXT.get_or_init(|| {
        let mut api = api;
        api.reset_devices().expect("clearing the HID snapshot");
        api
    });
    list.sort_by(|a, b| a.path.cmp(&b.path));
    list.dedup_by(|a, b| a.path == b.path);
    Ok(list)
}

pub struct Link {
    device: HidDevice,
    pub vid: u16,
    pub pid: u16,
    pub family: &'static str,
    pub receiver: bool,
}

impl Device {
    pub(crate) fn history_key(&self) -> String {
        format!("{:04x}-{:04x}-{:016x}", self.vid, self.pid, self.history_id)
    }

    fn matches(&self, info: &hidapi::DeviceInfo) -> bool {
        info.path() == self.path.as_c_str()
            && info.vendor_id() == self.vid
            && info.product_id() == self.pid
            && identify(self.vid, self.pid, info.usage_page(), info.usage()) == Some(self.product)
            && history_id(info) == self.history_id
    }

    #[cfg(windows)]
    fn open_hid(&self) -> Result<HidDevice> {
        let api = OPEN_CONTEXT
            .get()
            .expect("devices are discovered before opening");
        let device = api.open_path(&self.path)?;
        ensure!(
            self.matches(&device.get_device_info()?),
            t!(
                "Устройство изменилось. Обновите список",
                "Device changed. Refresh the list"
            )
        );
        Ok(device)
    }

    // On Linux get_device_info returns only the first usage of a composite
    // device. Match the complete enumeration before opening its hidraw node.
    #[cfg(target_os = "linux")]
    fn open_hid(&self) -> Result<HidDevice> {
        let api = HidApi::new().with_context(|| {
            t!(
                "Не удалось инициализировать HID",
                "Could not initialize HID"
            )
        })?;
        let info = api.device_list().find(|d| self.matches(d)).context(t!(
            "Устройство отключено. Обновите список",
            "The device is disconnected. Refresh the list"
        ))?;
        Ok(info.open_device(&api)?)
    }

    pub fn open(&self) -> Result<Link> {
        let device = self.open_hid().context(t!(
            "Не удалось открыть HID. Проверьте права доступа и закройте VGN Hub",
            "Could not open the HID device. Check access permissions and close VGN Hub"
        ))?;
        Ok(Link {
            device,
            vid: self.vid,
            pid: self.pid,
            family: self.product.family,
            receiver: self.product.receiver,
        })
    }
}

macro_rules! dispatch {
    ($link:expr, $method:ident $(, $arg:expr)*) => {
        match $link.family {
            "vgn-f1-pm" | "vgn-y2" => drivers::jm::$method($link $(, $arg)*),
            "vgn-king" => drivers::king::$method($link $(, $arg)*),
            "yongjiaxin" => drivers::yjx::$method($link $(, $arg)*),
            "vgn-ry-mouse" => drivers::ry::$method($link $(, $arg)*),
            "vgn-ldMs" => drivers::ld::$method($link $(, $arg)*),
            "vgn-kc2" => drivers::kc::$method($link $(, $arg)*),
            "vgn-byMs" => drivers::bytech::$method($link $(, $arg)*),
            _ => bail!("{}", tf!("Нет драйвера для {}", "No driver for {}", $link.family)),
        }
    };
}

impl Link {
    pub(super) fn read_report(&self, buf: &mut [u8], timeout_ms: i32) -> Result<usize> {
        self.device.read_timeout(buf, timeout_ms).with_context(|| {
            t!(
                "Не удалось прочитать HID-отчёт",
                "Could not read the HID report"
            )
        })
    }

    pub(super) fn active_dpi(&self) -> Result<u8> {
        dispatch!(self, active_dpi)
    }

    pub fn power(&self) -> Result<(Option<u8>, bool)> {
        dispatch!(self, power)
    }

    pub fn send(&self, id: u8, data: &[u8]) -> Result<()> {
        let report = packet(id, data);
        let n = self.device.write(&report).with_context(|| {
            t!(
                "Не удалось отправить HID-отчёт",
                "Could not send the HID report"
            )
        })?;
        // Synchronous WriteFile completion returns zero in hidapi's Windows backend.
        ensure!(
            n >= report.len() || (cfg!(windows) && n == 0),
            "{}",
            tf!(
                "Неполный HID-отчёт: {n} байт",
                "Incomplete HID report: {n} bytes"
            )
        );
        Ok(())
    }
    pub fn recv(&self, timeout_ms: i32) -> Result<(u8, Vec<u8>)> {
        let mut buf = [0; 1024];
        let n = self.read_report(&mut buf, timeout_ms)?;
        if n == 0 {
            return Err(std::io::Error::new(
                std::io::ErrorKind::TimedOut,
                t!(
                    "Нет ответа от мыши. Разбудите её и повторите чтение",
                    "The mouse did not respond. Wake it and read the settings again"
                ),
            )
            .into());
        }
        let numbered = !matches!(self.family, "yongjiaxin" | "vgn-ry-mouse");
        Ok(if numbered {
            (buf[0], buf[1..n].to_vec())
        } else {
            (0, buf[..n].to_vec())
        })
    }
    pub fn feature(&self, id: u8, data: &[u8]) -> Result<()> {
        self.device
            .send_feature_report(&packet(id, data))
            .with_context(|| {
                t!(
                    "Не удалось отправить HID feature-отчёт",
                    "Could not send the HID feature report"
                )
            })?;
        Ok(())
    }
    pub fn get_feature(&self, id: u8, len: usize) -> Result<Vec<u8>> {
        let mut buf = vec![0; len + 1];
        buf[0] = id;
        let n = self.device.get_feature_report(&mut buf).with_context(|| {
            t!(
                "Не удалось прочитать HID feature-отчёт",
                "Could not read the HID feature report"
            )
        })?;
        ensure!(
            n > 1 && n <= buf.len() && buf[0] == id,
            "{}",
            tf!(
                "Неверный ответ HID feature {id:#x} ({n} байт)",
                "Invalid HID feature report response {id:#x} ({n} bytes)"
            )
        );
        buf.truncate(n);
        buf.remove(0);
        Ok(buf)
    }
    pub fn read(&self) -> Result<State> {
        dispatch!(self, read)
    }

    pub fn apply(&self, model: &str, profile: Option<i32>, changes: &[Change]) -> Result<State> {
        let mut state = self.read()?;
        ensure!(
            state.model == model && state.setting(Key::Profile).map(|s| s.value) == profile,
            t!(
                "Мышь или профиль изменились. Считайте настройки заново",
                "The mouse or profile has changed. Read the settings again"
            )
        );
        for (index, change) in changes.iter().enumerate() {
            state.validate(change)?;
            dispatch!(self, write, change).with_context(|| {
                tf!(
                    "Ошибка записи {}/{}",
                    "Write failed at change {}/{}",
                    index + 1,
                    changes.len()
                )
            })?;
            state = self.read().context(t!(
                "Команда отправлена, но повторное чтение не удалось",
                "The command was sent, but the device could not be read again"
            ))?;
            if let Change::Set(key, value) = change {
                ensure!(
                    state.setting(*key).is_some_and(|s| s.value == *value),
                    "{}",
                    tf!(
                        "Мышь не подтвердила значение {} = {value}",
                        "The mouse did not confirm the value {} = {value}",
                        key.label()
                    )
                );
            }
            if let Change::Bind(i, binding) = change
                && !matches!(binding, Binding::Macro(_))
            {
                ensure!(
                    state.buttons.get(*i) == Some(binding),
                    t!(
                        "Мышь не подтвердила назначение кнопки",
                        "The mouse did not confirm the button assignment"
                    )
                );
            }
        }
        Ok(state)
    }
}

fn packet(id: u8, data: &[u8]) -> Vec<u8> {
    let mut report = Vec::with_capacity(data.len() + 1);
    report.push(id);
    report.extend_from_slice(data);
    report
}
