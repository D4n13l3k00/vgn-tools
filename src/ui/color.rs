use super::*;
use gpui::{Bounds, Pixels, Point};
use std::fmt::Write as _;

#[derive(Clone, Copy)]
pub(super) enum Track {
    Hue,
    Field,
}

pub(super) struct Picker {
    pub hue: f32,
    pub saturation: f32,
    pub brightness: f32,
    pub drag: Option<(Track, Bounds<Pixels>)>,
}

impl Picker {
    pub fn new(color: u32) -> Self {
        let [_, r, g, b] = color.to_be_bytes().map(f32::from);
        let max = r.max(g).max(b);
        let span = max - r.min(g).min(b);
        let sector = if span == 0. {
            0.
        } else if max == r {
            ((g - b) / span).rem_euclid(6.)
        } else if max == g {
            2. + (b - r) / span
        } else {
            4. + (r - g) / span
        };
        Self {
            hue: sector / 6.,
            saturation: if max == 0. { 0. } else { span / max },
            brightness: max / 255.,
            drag: None,
        }
    }

    pub fn rgb(hue: f32, saturation: f32, brightness: f32) -> u32 {
        let channel = |n: f32| {
            let k = (n + hue * 6.) % 6.;
            let factor = k.min(4. - k).clamp(0., 1.);
            (255. * brightness * (1. - saturation * factor)).round() as u8
        };
        u32::from_be_bytes([0, channel(5.), channel(3.), channel(1.)])
    }

    pub fn current(&self) -> u32 {
        Self::rgb(self.hue, self.saturation, self.brightness)
    }
}

pub(super) struct Gradient {
    levels: Vec<Key>,
    last: bool,
    inactive: Edit,
}

fn visible_colors(state: &State) -> impl Iterator<Item = Option<&Setting>> {
    dpi::visible_levels(state).map(|level| {
        state
            .setting(Key::Color(level))
            .filter(|s| s.choices.is_empty() && s.min == 0 && s.max == 0xff_ffff && s.step == 1)
    })
}

pub(super) fn can_gradient(state: &State) -> bool {
    let mut colors = visible_colors(state);
    matches!(
        (colors.next(), colors.next()),
        (Some(Some(_)), Some(Some(_)))
    ) && colors.all(|color| color.is_some())
}

pub(super) fn interpolate(first: u32, last: u32, index: u32, steps: u32) -> u32 {
    let [_, r1, g1, b1] = first.to_be_bytes();
    let [_, r2, g2, b2] = last.to_be_bytes();
    let channel = |a: u8, b: u8| {
        ((u32::from(a) * (steps - index) + u32::from(b) * index + steps / 2) / steps) as u8
    };
    u32::from_be_bytes([0, channel(r1, r2), channel(g1, g2), channel(b1, b2)])
}

impl Gradient {
    fn new(state: &State) -> Option<(Self, Edit)> {
        let levels: Vec<_> = visible_colors(state)
            .map(|s| s.map(|s| s.key))
            .collect::<Option<_>>()?;
        if levels.len() < 2 {
            return None;
        }
        let edit = |key| {
            let rgb = state.setting(key).unwrap().value as u32;
            Edit {
                key,
                input: format!("{rgb:06X}"),
                replace: true,
                picker: Some(Picker::new(rgb)),
            }
        };
        let active = edit(levels[0]);
        let inactive = edit(*levels.last().unwrap());
        Some((
            Self {
                levels,
                last: false,
                inactive,
            },
            active,
        ))
    }

    pub(super) fn ends<'a>(&'a self, active: &'a Edit) -> [&'a Edit; 2] {
        if self.last {
            [&self.inactive, active]
        } else {
            [active, &self.inactive]
        }
    }

    pub(super) fn colors(&self, first: u32, last: u32) -> impl Iterator<Item = (Key, u32)> + '_ {
        let steps = (self.levels.len() - 1) as u32;
        self.levels
            .iter()
            .copied()
            .enumerate()
            .map(move |(i, key)| (key, interpolate(first, last, i as u32, steps)))
    }

    fn changes(&self, state: &State, active: &Edit) -> Result<Vec<Change>> {
        let [first, last] = self.ends(active);
        let hex = |edit: &Edit| {
            edit.hex().context(t!(
                "Введите оба цвета в формате RRGGBB",
                "Enter both colors in RRGGBB format"
            ))
        };
        let mut changes = Vec::new();
        for (key, value) in self.colors(hex(first)?, hex(last)?) {
            let value = value as i32;
            if state.setting(key).is_some_and(|s| s.value == value) {
                continue;
            }
            let change = Change::Set(key, value);
            state.validate(&change)?;
            changes.push(change);
        }
        Ok(changes)
    }
}

impl Edit {
    pub(super) fn hex(&self) -> Option<u32> {
        if self.input.len() != 6 {
            return None;
        }
        u32::from_str_radix(&self.input, 16).ok()
    }

    pub(super) fn set_color(&mut self, rgb: u32) {
        self.input = format!("{rgb:06X}");
        self.replace = true;
        self.picker = Some(Picker::new(rgb));
    }
}

impl Hub {
    pub(super) fn begin_gradient(&mut self) -> Result<()> {
        let (gradient, edit) = Gradient::new(self.state()?).context(t!(
            "Градиент цветов DPI недоступен",
            "DPI color gradient unavailable"
        ))?;
        self.cancel();
        self.gradient = Some(gradient);
        self.edit = Some(edit);
        Ok(())
    }

    pub(super) fn gradient_end(&mut self, last: bool) -> Result<()> {
        let (Some(gradient), Some(edit)) = (&mut self.gradient, &mut self.edit) else {
            anyhow::bail!(t!("Откройте градиент DPI", "Open the DPI gradient"));
        };
        if gradient.last != last {
            edit.picker.as_mut().unwrap().drag = None;
            std::mem::swap(edit, &mut gradient.inactive);
            gradient.last = last;
        }
        Ok(())
    }

    pub(super) fn apply_gradient(&mut self, cx: &mut Context<Self>) -> Result<()> {
        let (Some(gradient), Some(edit)) = (&self.gradient, &self.edit) else {
            anyhow::bail!(t!("Откройте градиент DPI", "Open the DPI gradient"));
        };
        let changes = gradient.changes(self.state()?, edit)?;
        if changes.is_empty() {
            self.cancel();
        } else {
            self.request(false, changes, cx);
        }
        Ok(())
    }

    pub(super) fn pick_color(
        &mut self,
        pos: Point<Pixels>,
        finish: bool,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(edit) = self.edit.as_mut() else {
            return false;
        };
        let Some(picker) = edit.picker.as_mut() else {
            return false;
        };
        let Some((track, bounds)) = picker.drag else {
            return false;
        };
        if finish {
            picker.drag = None;
        }
        let x = ((pos.x - bounds.origin.x) / bounds.size.width).clamp(0., 1.);
        let (hue, saturation, brightness) = match track {
            Track::Hue => (x, picker.saturation, picker.brightness),
            Track::Field => (
                picker.hue,
                x,
                1. - ((pos.y - bounds.origin.y) / bounds.size.height).clamp(0., 1.),
            ),
        };
        if (hue, saturation, brightness) == (picker.hue, picker.saturation, picker.brightness)
            && edit.replace
        {
            return true;
        }
        (picker.hue, picker.saturation, picker.brightness) = (hue, saturation, brightness);
        // Hue must survive a drag through white or black; never round-trip through HEX here.
        edit.input.clear();
        write!(&mut edit.input, "{:06X}", picker.current()).unwrap();
        edit.replace = true;
        if let Some(parts) = &self.parts {
            parts.refresh_palette(cx);
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colors_round_trip_through_picker_including_gray_and_hue_wrap() {
        for rgb in [
            0, 0xffffff, 0x7f7f7f, 0xff0000, 0x00ff00, 0x0000ff, 0xc0df16, 0x038fa7, 0xfa0123,
            0xab07fc,
        ] {
            assert_eq!(Picker::new(rgb).current(), rgb);
        }
        assert_eq!(Picker::rgb(1., 1., 1.), 0xff0000);
        assert_eq!(Picker::rgb(0.5, 1., 1.), 0x00ffff);
        assert_eq!(Picker::rgb(0.5, 0., 0.5), 0x808080);
    }

    fn levels(count: i32, colors: [i32; 4]) -> State {
        let mut settings = vec![Setting::range(Key::DpiCount, count, 1, 4, 1)];
        for (i, color) in colors.into_iter().enumerate() {
            settings.extend([
                Setting::range(Key::DpiX(i as u8), 800, 100, 1600, 100),
                Setting::range(Key::Color(i as u8), color, 0, 0xff_ffff, 1),
            ]);
        }
        State {
            settings,
            ..State::default()
        }
    }

    #[test]
    fn interpolation_preserves_endpoints_and_rounds_each_channel() {
        let state = levels(4, [0x00ff03, 0, 0, 0xff0100]);
        let (gradient, active) = Gradient::new(&state).unwrap();
        let [first, last] = gradient.ends(&active).map(|edit| edit.hex().unwrap());
        assert_eq!(
            gradient.colors(first, last).collect::<Vec<_>>(),
            [
                (Key::Color(0), 0x00ff03),
                (Key::Color(1), 0x55aa02),
                (Key::Color(2), 0xaa5601),
                (Key::Color(3), 0xff0100),
            ]
        );
    }

    #[test]
    fn only_changed_visible_colors_are_written() {
        let state = levels(3, [0xff0000, 0x800080, 0x00ff00, 0xabcdef]);
        let (mut gradient, mut active) = Gradient::new(&state).unwrap();
        gradient.inactive.set_color(0x0000ff);
        assert!(matches!(
            gradient.changes(&state, &active).unwrap().as_slice(),
            [Change::Set(Key::Color(2), 0x0000ff)]
        ));
        active.input.pop();
        assert!(gradient.changes(&state, &active).is_err());
    }

    #[test]
    fn gradient_requires_two_visible_levels_and_each_color() {
        assert!(!can_gradient(&levels(1, [0; 4])));
        let mut state = levels(3, [0; 4]);
        state.settings.retain(|s| s.key != Key::Color(3));
        assert!(can_gradient(&state));
        state.settings.retain(|s| s.key != Key::Color(1));
        assert!(!can_gradient(&state));
        assert!(Gradient::new(&state).is_none());
    }
}
