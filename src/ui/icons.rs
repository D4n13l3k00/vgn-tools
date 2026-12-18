use gpui::{AssetSource, SharedString};
use std::borrow::Cow;

pub struct Icons;

macro_rules! stroke {
    ($path:literal) => {
        concat!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24"><path fill="none" stroke="white" stroke-width="1.65" stroke-linecap="round" stroke-linejoin="round" d=""#,
            $path,
            r#""/></svg>"#
        )
    };
}

const ICONS: &[(&str, &str)] = &[
    (
        "wordmark",
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="130" height="40" viewBox="0 0 130 40"><path fill="white" d="M0 0h9l11 22L31 0h9L20 40zM80 0H64A24 24 0 0 0 40 24v16h40V16H64v8h8v8H48v-8A16 16 0 0 1 64 8h16zM90 0h10l22 28V0h8v40h-10L98 12v28h-8z"/></svg>"#,
    ),
    (
        "vgn-mark",
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="256" height="256" viewBox="0 0 256 256"><path d="M56 68h32l56 112-16 32zm112 0h32l-48 96-16-32z" fill="white"/></svg>"#,
    ),
    (
        "dpi",
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="20" height="20" viewBox="0 0 20 20" fill="white">
            <path fill="none" stroke="white" stroke-width="1.4" stroke-linecap="round" stroke-linejoin="round" d="M2 6V2h4m8 0h4v4M2 14v4h4m8 0h4v-4"/>
            <path fill-rule="evenodd" d="M4 7h2a3 3 0 0 1 0 6H4zm1.4 1.25v3.5H6a1.75 1.75 0 0 0 0-3.5zM10 7h2.3a2 2 0 0 1 0 4h-.9v2H10zm1.4 1.2v1.6h.85a.8.8 0 0 0 0-1.6zM15.2 7h1.4v6h-1.4z"/>
        </svg>"#,
    ),
    (
        "sensor",
        stroke!(
            "M5 3v6m0 4v8m7-18v11m0 4v3m7-18v3m0 4v11M3 11a2 2 0 1 0 4 0 2 2 0 1 0-4 0m7 5a2 2 0 1 0 4 0 2 2 0 1 0-4 0m7-8a2 2 0 1 0 4 0 2 2 0 1 0-4 0"
        ),
    ),
    (
        "buttons",
        stroke!("M5 9a7 7 0 1 1 14 0v6a7 7 0 1 1-14 0zM5 10h14m-7-8v8"),
    ),
    (
        "lighting",
        stroke!(
            "M9 17c0-3-3-3-3-8a6 6 0 0 1 12 0c0 5-3 5-3 8zM10 21h4M1 9h2m18 0h2M3 3l1 1m16 0 1-1M3 15l1-1m16 0 1 1"
        ),
    ),
    (
        "device",
        stroke!(
            "M4 3h16v18H4zM8 9h3m5 0h1m-4 0a1.5 1.5 0 1 0 3 0 1.5 1.5 0 1 0-3 0M7 15h1m5 0h4m-9 0a1.5 1.5 0 1 0 3 0 1.5 1.5 0 1 0-3 0"
        ),
    ),
    (
        "profiles",
        stroke!(
            "M3 5a2 2 0 0 1 2-2h11l5 5v11a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2zM7 3v6h9V3M7 21v-7h10v7"
        ),
    ),
    (
        "macros",
        stroke!("M21 11v9H3V4h10M6 15l4-5 4 4 3-4m0-5a2 2 0 1 0 4 0 2 2 0 1 0-4 0"),
    ),
    (
        "battery",
        stroke!(
            "M3 6h15a1 1 0 0 1 1 1v10a1 1 0 0 1-1 1H3a1 1 0 0 1-1-1V7a1 1 0 0 1 1-1M22 10v4M11 9l-2 3h3l-2 3"
        ),
    ),
    (
        "settings",
        stroke!(
            "M10 2h4l.6 2.5 2.1 1.2 2.5-.7 2 3.5-1.9 1.8v3.4l1.9 1.8-2 3.5-2.5-.7-2.1 1.2L14 22h-4l-.6-2.5-2.1-1.2-2.5.7-2-3.5 1.9-1.8v-3.4L2.8 8.5l2-3.5 2.5.7 2.1-1.2zM8.5 12a3.5 3.5 0 1 0 7 0 3.5 3.5 0 1 0-7 0"
        ),
    ),
    ("refresh", stroke!("M20 5v6h-6 M20 11a8 8 0 1 0-1.6 6")),
    (
        "grip",
        stroke!("M9 5v.5m6-.5v.5M9 12v.5m6-.5v.5M9 19v.5m6-.5v.5"),
    ),
    ("up", stroke!("M12 20V4m-6 6 6-6 6 6")),
    ("down", stroke!("M12 4v16m-6-6 6 6 6-6")),
    (
        "sort-up",
        stroke!("M3 6h6M3 12h8M3 18h10M18 20V4m-4 4 4-4 4 4"),
    ),
    (
        "sort-down",
        stroke!("M3 6h10M3 12h8M3 18h6M18 4v16m-4-4 4 4 4-4"),
    ),
];

impl AssetSource for Icons {
    fn load(&self, path: &str) -> gpui::Result<Option<Cow<'static, [u8]>>> {
        Ok(ICONS
            .iter()
            .find(|(name, _)| *name == path)
            .map(|(_, svg)| Cow::Borrowed(svg.as_bytes()))
            .or_else(|| super::art::load(path).map(Cow::Borrowed)))
    }

    fn list(&self, path: &str) -> gpui::Result<Vec<SharedString>> {
        Ok(ICONS
            .iter()
            .filter(|(name, _)| name.starts_with(path))
            .map(|(name, _)| (*name).into())
            .collect())
    }
}
