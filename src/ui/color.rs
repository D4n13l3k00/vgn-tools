use super::*;
use gpui::{Bounds, Pixels, Point};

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
        match track {
            Track::Hue => picker.hue = x,
            Track::Field => {
                picker.saturation = x;
                picker.brightness =
                    1. - ((pos.y - bounds.origin.y) / bounds.size.height).clamp(0., 1.);
            }
        }
        // Hue must survive a drag through white or black; never round-trip through HEX here.
        edit.input = format!("{:06X}", picker.current());
        edit.replace = true;
        cx.notify();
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
}
