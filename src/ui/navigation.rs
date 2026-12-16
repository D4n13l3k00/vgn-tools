use super::*;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Page {
    Dpi,
    Sensor,
    Lighting,
    Buttons,
    Macros,
    Profiles,
    Device,
    Battery,
}

impl Page {
    pub(super) const ALL: [Self; 8] = [
        Self::Dpi,
        Self::Sensor,
        Self::Lighting,
        Self::Buttons,
        Self::Macros,
        Self::Profiles,
        Self::Device,
        Self::Battery,
    ];

    pub(super) fn for_key(key: Key) -> Self {
        match key {
            Key::DpiX(_) | Key::DpiY(_) | Key::Color(_) | Key::DpiCount | Key::ActiveDpi => {
                Self::Dpi
            }
            Key::Profile => Self::Profiles,
            Key::ReceiverLed => Self::Lighting,
            Key::Extra(name)
                if name.contains("подсветк")
                    || name.starts_with("Подсветк")
                    || name.starts_with("Индикатор") =>
            {
                Self::Lighting
            }
            _ => Self::Sensor,
        }
    }

    fn available(self, state: &State) -> bool {
        match self {
            Self::Device => true,
            Self::Battery => state.battery.is_some(),
            Self::Buttons => !state.buttons.is_empty(),
            Self::Macros => state.macros && !state.buttons.is_empty(),
            Self::Profiles => !state.settings.is_empty() || !state.buttons.is_empty(),
            _ => state.settings.iter().any(|s| Self::for_key(s.key) == self),
        }
    }
}
impl Hub {
    pub(super) fn ensure_page(&mut self) {
        let Some(state) = self.state.as_ref() else {
            self.page = Page::Dpi;
            return;
        };
        if !self.page.available(state) {
            self.page = Page::ALL
                .into_iter()
                .find(|p| p.available(state))
                .unwrap_or(Page::Device);
            self.files.clear();
            if self.page == Page::Profiles
                && let Err(err) = self.refresh_files()
            {
                self.fail(err);
            }
        }
    }

    pub(super) fn has_page(&self, page: Page) -> bool {
        self.state.as_ref().is_some_and(|s| page.available(s))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_show_pages_with_working_controls() {
        let mut state = State {
            pair: true,
            ..State::default()
        };
        let visible = |s: &State| {
            Page::ALL
                .into_iter()
                .filter(|p| p.available(s))
                .collect::<Vec<_>>()
        };
        assert_eq!(visible(&state), [Page::Device]);
        state
            .settings
            .push(Setting::range(Key::Color(0), 0xabcdef, 0, 0xffffff, 1));
        state.buttons.push(Binding::Mouse(1));
        assert_eq!(
            visible(&state),
            [Page::Dpi, Page::Buttons, Page::Profiles, Page::Device]
        );
        state.macros = true;
        state.battery = Some(0);
        state.settings.extend([
            Setting::toggle(Key::ReceiverLed, false),
            Setting::toggle(Key::MotionSync, true),
        ]);
        assert_eq!(visible(&state), Page::ALL);
        state.buttons.clear();
        state.battery = None;
        assert!(!Page::Macros.available(&state));
        assert!(!Page::Battery.available(&state));
    }
}
