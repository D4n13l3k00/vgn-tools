use super::*;
use gpui::{Bounds, Pixels};

// A linked level on the Hub is a single control, even on mice with two registers.
fn setting_changes(state: &State, key: Key, value: i32, split: bool) -> Result<Vec<Change>> {
    let source = state
        .setting(key)
        .context(t!("Настройка недоступна", "Setting unavailable"))?;
    if source.value == value {
        return Ok(Vec::new());
    }
    let mut changes = vec![Change::Set(key, value)];
    if let Key::DpiX(i) = key
        && !split
        && state
            .setting(Key::DpiY(i))
            .is_some_and(|y| y.value == source.value)
    {
        changes.push(Change::Set(Key::DpiY(i), value));
    }
    if key == Key::DpiCount {
        ensure!(
            !state
                .setting(Key::ActiveDpi)
                .is_some_and(|s| s.value >= value),
            t!(
                "Сначала выберите уровень, который останется в списке",
                "Select a DPI level that will stay in the list first"
            )
        );
    }
    for change in &changes {
        state.validate(change)?;
    }
    Ok(changes)
}

pub(super) fn limits(s: &Setting) -> (i32, i32) {
    if s.choices.is_empty() {
        (s.min, s.max)
    } else {
        (
            *s.choices.iter().min().unwrap(),
            *s.choices.iter().max().unwrap(),
        )
    }
}

fn at_position(s: &Setting, fraction: f32) -> i32 {
    let (min, max) = limits(s);
    let offset = (max - min) as f32 * fraction.clamp(0., 1.);
    if s.choices.is_empty() {
        min + ((offset / s.step as f32).round() as i32).min((max - min) / s.step) * s.step
    } else {
        let target = min + offset.round() as i32;
        *s.choices.iter().min_by_key(|v| v.abs_diff(target)).unwrap()
    }
}

impl Hub {
    pub(super) fn choose(&mut self, key: Key, value: i32, cx: &mut Context<Self>) -> Result<()> {
        let changes = setting_changes(self.state()?, key, value, self.split_axes)?;
        self.edit = None;
        if changes.is_empty() {
            return Ok(());
        }
        if matches!(key, Key::ActiveDpi | Key::Profile) {
            self.split_axes = false;
        }
        self.request(false, changes, cx);
        Ok(())
    }

    pub(super) fn preview(&mut self, x: Pixels, cx: &mut Context<Self>) {
        let Some((key, bounds)) = self.drag else {
            return;
        };
        let Ok(s) = self.setting(key) else { return };
        let value = at_position(s, (x - bounds.origin.x) / bounds.size.width);
        if self
            .edit
            .as_ref()
            .is_some_and(|e| e.key == key && e.input.parse() == Ok(value))
        {
            return;
        }
        self.edit = Some(Edit {
            key,
            input: value.to_string(),
            replace: true,
            picker: None,
        });
        cx.notify();
    }

    pub(super) fn begin_drag(
        &mut self,
        key: Key,
        bounds: Bounds<Pixels>,
        x: Pixels,
        cx: &mut Context<Self>,
    ) {
        if self.busy || bounds.size.width <= gpui::px(0.) {
            return;
        }
        self.drag = Some((key, bounds));
        self.preview(x, cx);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn levels() -> State {
        State {
            settings: vec![
                Setting::range(Key::ActiveDpi, 1, 0, 2, 1),
                Setting::range(Key::DpiCount, 3, 1, 8, 1),
                Setting::range(Key::DpiX(1), 800, 50, 42000, 50),
                Setting::range(Key::DpiY(1), 800, 50, 42000, 50),
            ],
            ..State::default()
        }
    }
    #[test]
    fn switch_one_level_without_rewriting_sensitivity() {
        let state = levels();
        let select = |i| setting_changes(&state, Key::ActiveDpi, i, false);
        assert!(matches!(
            select(2).unwrap().as_slice(),
            [Change::Set(Key::ActiveDpi, 2)]
        ));
        assert!(select(1).unwrap().is_empty());
        assert!(select(3).is_err());
        assert!(setting_changes(&state, Key::DpiCount, 1, false).is_err());
    }
    #[test]
    fn linked_dpi_keeps_both_axes_equal_but_preserves_custom_y() {
        let mut state = levels();
        let update = |s: &State, split| setting_changes(s, Key::DpiX(1), 1600, split).unwrap();
        assert!(matches!(
            update(&state, false).as_slice(),
            [
                Change::Set(Key::DpiX(1), 1600),
                Change::Set(Key::DpiY(1), 1600)
            ]
        ));
        assert!(matches!(
            update(&state, true).as_slice(),
            [Change::Set(Key::DpiX(1), 1600)]
        ));
        state.settings.last_mut().unwrap().value = 400;
        assert!(matches!(
            update(&state, false).as_slice(),
            [Change::Set(Key::DpiX(1), 1600)]
        ));
    }
    #[test]
    fn slider_snaps_to_supported_values() {
        let state = levels();
        let s = state.setting(Key::DpiX(1)).unwrap();
        assert_eq!(
            [-0.1, 0.5, 1.1].map(|x| at_position(s, x)),
            [50, 21050, 42000]
        );
        let fixed = Setting::choice(Key::DpiX(0), 400, &[400, 800, 1600, 3200]);
        assert_eq!(at_position(&fixed, 0.5), 1600);
    }
}

impl Hub {
    pub(super) fn finish_drag(
        &mut self,
        e: &gpui::MouseUpEvent,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.pick_color(e.position, true, cx) {
            return;
        }
        if self.drag.is_none() {
            return;
        }
        self.preview(e.position.x, cx);
        self.drag = None;
        if let Err(e) = self.accept(cx) {
            self.fail(e);
        }
        cx.notify();
    }
}
