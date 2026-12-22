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

impl Settings {
    // Limit the editor, not the values read from the mouse or saved in profiles.
    pub(super) fn limits(&self, s: &Setting) -> (i32, i32) {
        let cap = if self.limit_dpi && matches!(s.key, Key::DpiX(_) | Key::DpiY(_)) {
            self.dpi_limit
        } else {
            i32::MAX
        };
        if !s.choices.is_empty() {
            let min = *s.choices.iter().min().unwrap();
            let max = s.choices.iter().copied().filter(|&v| v <= cap).max();
            return (min, max.unwrap_or(min));
        }
        let max = if cap < s.max {
            s.min + (cap.max(s.min) - s.min) / s.step * s.step
        } else {
            s.max
        };
        (s.min, max)
    }

    pub(super) fn adjacent(&self, s: &Setting, value: i32, up: bool) -> Option<i32> {
        let (min, max) = self.limits(s);
        if !s.choices.is_empty() {
            let allowed = s.choices.iter().copied().filter(|&v| v <= max);
            return if up {
                allowed.filter(|&v| v > value).min()
            } else {
                allowed.filter(|&v| v < value).max()
            };
        }
        if !up && value > max {
            return Some(max);
        }
        let step = if s.key == settings::DPI_LIMIT {
            self.dpi_step.clamp(1, 1000)
        } else {
            s.step
        };
        let next = if up && value < max {
            value.saturating_add(step).clamp(min, max)
        } else if !up && value > min {
            value.saturating_sub(step).clamp(min, max)
        } else {
            return None;
        };
        if s.step <= 1 {
            return Some(next);
        }
        let remainder = (next - min) % s.step;
        Some(if remainder != 0 && !up && next < max {
            next + s.step - remainder
        } else {
            next - remainder
        })
    }

    fn at_position(&self, s: &Setting, fraction: f32) -> i32 {
        let (min, max) = self.limits(s);
        let offset = (max - min) as f32 * fraction.clamp(0., 1.);
        if s.choices.is_empty() {
            min + ((offset / s.step as f32).round() as i32).min((max - min) / s.step) * s.step
        } else {
            let target = min + offset.round() as i32;
            *s.choices.iter().min_by_key(|v| v.abs_diff(target)).unwrap()
        }
    }
}

pub(super) fn visible_levels(state: &State) -> impl Iterator<Item = u8> + '_ {
    let count = state.setting(Key::DpiCount);
    state
        .settings
        .iter()
        .filter_map(move |setting| match setting.key {
            Key::DpiX(i) if count.is_none_or(|n| i32::from(i) < n.value) => Some(i),
            _ => None,
        })
}

fn sort_slots(state: &State, slots: &mut [u8], descending: bool) {
    let axes = |i| {
        let x = state.setting(Key::DpiX(i)).unwrap().value;
        (x, state.setting(Key::DpiY(i)).map_or(x, |y| y.value))
    };
    slots.sort_by(|&a, &b| {
        let order = axes(a).cmp(&axes(b));
        if descending { order.reverse() } else { order }
    });
}

fn sorted_pairs<'a>(slots: &'a [u8], sorted: &'a [u8]) -> impl Iterator<Item = (u8, u8)> + 'a {
    sorted.iter().copied().zip(slots.iter().copied())
}

fn moved_pairs(slots: &[u8], from: u8, to: u8) -> Option<impl Iterator<Item = (u8, u8)> + '_> {
    let from = slots.iter().position(|&i| i == from)?;
    let to = slots.iter().position(|&i| i == to)?;
    Some((from.min(to)..=from.max(to)).map(move |target| {
        let source = if target == to {
            from
        } else if from < to {
            target + 1
        } else {
            target - 1
        };
        (slots[source], slots[target])
    }))
}

fn level_fields(
    state: &State,
    source: u8,
    target: u8,
) -> impl Iterator<Item = (Option<&Setting>, Option<&Setting>)> {
    let fields: [fn(u8) -> Key; 3] = [Key::DpiX, Key::DpiY, Key::Color];
    fields
        .into_iter()
        .map(move |key| (state.setting(key(source)), state.setting(key(target))))
}

fn can_reorder(state: &State, pairs: impl Iterator<Item = (u8, u8)>) -> bool {
    pairs
        .filter(|(source, target)| source != target)
        .all(|(source, target)| {
            level_fields(state, source, target).all(|(source, target)| match (source, target) {
                (Some(source), Some(target)) => {
                    source.value == target.value || target.accepts(source.value)
                }
                (None, None) => true,
                _ => false,
            })
        })
}

pub(super) fn sort_options(state: &State, slots: &[u8]) -> [bool; 2] {
    if slots.len() < 2 {
        return [false; 2];
    }
    let mut sorted = slots.to_vec();
    [false, true].map(|descending| {
        sort_slots(state, &mut sorted, descending);
        can_reorder(state, sorted_pairs(slots, &sorted))
    })
}

pub(super) fn can_move(state: &State, slots: &[u8], from: u8, to: u8) -> bool {
    from != to && moved_pairs(slots, from, to).is_some_and(|pairs| can_reorder(state, pairs))
}

fn reorder_changes(
    state: &State,
    pairs: impl Iterator<Item = (u8, u8)>,
    mut local: u8,
) -> Result<(Vec<Change>, u8)> {
    let active = state.setting(Key::ActiveDpi);
    let selected = active.map_or(i32::from(local), |s| s.value);
    let mut next = None;
    let mut changes = Vec::new();
    for (source, target) in pairs {
        if source == target {
            continue;
        }
        for (src, dst) in level_fields(state, source, target) {
            match (src, dst) {
                (Some(src), Some(dst)) if src.value != dst.value => {
                    let change = Change::Set(dst.key, src.value);
                    state.validate(&change)?;
                    changes.push(change);
                }
                (Some(_), Some(_)) | (None, None) => {}
                _ => anyhow::bail!(t!(
                    "У этих уровней разные наборы настроек",
                    "These levels have different settings"
                )),
            }
        }
        if i32::from(source) == selected {
            next = Some(target);
        }
    }
    if let Some(next) = next {
        if active.is_some() {
            let change = Change::Set(Key::ActiveDpi, i32::from(next));
            state.validate(&change)?;
            changes.push(change);
        } else {
            local = next;
        }
    }
    Ok((changes, local))
}

impl Hub {
    pub(super) fn sort_levels(&mut self, descending: bool, cx: &mut Context<Self>) -> Result<()> {
        let state = self.state()?;
        let slots: Vec<_> = visible_levels(state).collect();
        let mut sorted = slots.clone();
        sort_slots(state, &mut sorted, descending);
        let (changes, local) =
            reorder_changes(state, sorted_pairs(&slots, &sorted), self.local_level)?;
        self.apply_level_order(changes, local, cx);
        Ok(())
    }

    pub(super) fn move_level(&mut self, from: u8, to: u8, cx: &mut Context<Self>) -> Result<()> {
        let state = self.state()?;
        let slots: Vec<_> = visible_levels(state).collect();
        let pairs = moved_pairs(&slots, from, to)
            .context(t!("Уровень DPI недоступен", "DPI level unavailable"))?;
        let (changes, local) = reorder_changes(state, pairs, self.local_level)?;
        self.apply_level_order(changes, local, cx);
        Ok(())
    }

    fn apply_level_order(&mut self, changes: Vec<Change>, local: u8, cx: &mut Context<Self>) {
        if self.local_level != local {
            self.local_level = local;
            self.edit = None;
        }
        if !changes.is_empty() {
            self.request(false, changes, cx);
        }
    }
}

impl Hub {
    pub(super) fn choose(&mut self, key: Key, value: i32, cx: &mut Context<Self>) -> Result<()> {
        if let Some(s) = self.settings.local_setting(key) {
            ensure!(
                s.accepts(value),
                tf!(
                    "Введите число от {} до {}",
                    "Enter a number from {} to {}",
                    s.min,
                    s.max
                )
            );
            if s.value != value {
                if key == settings::DPI_LIMIT {
                    self.settings.update(|s| s.dpi_limit = value)?;
                } else if key == settings::DPI_STEP {
                    self.settings.update(|s| s.dpi_step = value)?;
                } else {
                    self.settings
                        .change_osd(osd::OptionChange::Value(key, value))?;
                }
            }
            self.edit = None;
            return Ok(());
        }
        if self.settings.limit_dpi && matches!(key, Key::DpiX(_) | Key::DpiY(_)) {
            let (_, max) = self.settings.limits(self.setting(key)?);
            ensure!(
                value <= max,
                tf!("Максимум — {max} DPI", "Maximum: {max} DPI")
            );
        }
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
        let Ok(s) = self.control_setting(key) else {
            return;
        };
        let value = self
            .settings
            .at_position(&s, (x - bounds.origin.x) / bounds.size.width);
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
        let prefs = Settings::default();
        let s = state.setting(Key::DpiX(1)).unwrap();
        assert_eq!(
            [-0.1, 0.5, 1.1].map(|x| prefs.at_position(s, x)),
            [50, 21050, 42000]
        );
        let fixed = Setting::choice(Key::DpiX(0), 400, &[400, 800, 1600, 3200]);
        assert_eq!(prefs.at_position(&fixed, 0.5), 1600);
    }

    #[test]
    fn dpi_limit_respects_both_axes_and_sensor_steps() {
        let prefs = Settings {
            limit_dpi: true,
            dpi_limit: 3225,
            ..Settings::default()
        };
        for key in [Key::DpiX(0), Key::DpiY(1)] {
            let axis = Setting::range(key, 6400, 50, 42000, 50);
            assert_eq!(prefs.limits(&axis), (50, 3200));
            assert_eq!(prefs.at_position(&axis, 1.2), 3200);
            let fine = Setting::range(key, 800, 1, 50000, 1);
            assert_eq!(prefs.at_position(&fine, 1.), 3225);
            let fixed = Setting::choice(key, 400, &[400, 800, 1600, 3300]);
            assert_eq!(prefs.at_position(&fixed, 1.), 1600);
            let low = Setting::range(key, 400, 50, 1600, 50);
            assert_eq!(prefs.at_position(&low, 1.), 1600);
        }
        assert_eq!(prefs.at_position(&prefs.dpi_limit_setting(), 1.), 50000);
    }

    #[test]
    fn step_buttons_stop_at_limits_and_snap_typed_values() {
        let mut prefs = Settings {
            limit_dpi: true,
            ..Default::default()
        };
        let limit = prefs.dpi_limit_setting();
        assert_eq!(prefs.adjacent(&limit, 3200, true), Some(3250));
        prefs.dpi_step = 200;
        assert_eq!(prefs.adjacent(&limit, 3201, false), Some(3001));
        let axis = Setting::range(Key::DpiY(1), 800, 50, 42000, 50);
        for (v, up, expected) in [
            (50, false, None),
            (3200, true, None),
            (6400, true, None),
            (6400, false, Some(3200)),
            (825, false, Some(800)),
            (825, true, Some(850)),
        ] {
            assert_eq!(prefs.adjacent(&axis, v, up), expected);
        }
        let choices = Setting::choice(Key::DpiX(1), 800, &[400, 800, 4000]);
        assert_eq!(prefs.adjacent(&choices, 800, true), None);
        assert_eq!(prefs.adjacent(&choices, 4000, false), Some(800));
    }

    fn dpi_rows(rows: &[(i32, i32, i32)]) -> State {
        State {
            settings: rows
                .iter()
                .enumerate()
                .flat_map(|(i, &(x, y, color))| {
                    let i = i as u8;
                    [
                        Setting::range(Key::DpiX(i), x, 50, 4000, 50),
                        Setting::range(Key::DpiY(i), y, 50, 4000, 50),
                        Setting::range(Key::Color(i), color, 0, 0xffffff, 1),
                    ]
                })
                .collect(),
            ..State::default()
        }
    }

    fn apply_rows(state: &mut State, changes: Vec<Change>) {
        for change in changes {
            let Change::Set(key, value) = change else {
                panic!("expected a setting change");
            };
            let setting = state.settings.iter_mut().find(|s| s.key == key).unwrap();
            assert_ne!(setting.value, value, "redundant write to {key:?}");
            setting.value = value;
        }
    }

    fn rows(state: &State) -> Vec<(i32, i32, i32)> {
        state
            .settings
            .iter()
            .filter_map(|s| {
                let Key::DpiX(i) = s.key else { return None };
                Some((
                    s.value,
                    state.setting(Key::DpiY(i)).unwrap().value,
                    state.setting(Key::Color(i)).unwrap().value,
                ))
            })
            .collect()
    }

    #[test]
    fn sorting_is_stable_in_both_directions_and_keeps_the_active_level() {
        let high = (1600, 400, 0x008877);
        let low = (800, 400, 0x880077);
        let first = (800, 800, 0x887700);
        let second = (800, 800, 0x770088);
        let disabled = (400, 400, 0x778800);
        for (descending, expected, active) in [
            (false, [low, first, second, high, disabled], 1),
            (true, [high, first, second, low, disabled], 1),
        ] {
            let mut state = dpi_rows(&[first, high, low, second, disabled]);
            state
                .settings
                .push(Setting::range(Key::DpiCount, 4, 1, 5, 1));
            state
                .settings
                .push(Setting::range(Key::ActiveDpi, 0, 0, 3, 1));
            let slots: Vec<_> = visible_levels(&state).collect();
            let mut sorted = slots.clone();
            sort_slots(&state, &mut sorted, descending);
            let (changes, _) = reorder_changes(&state, sorted_pairs(&slots, &sorted), 0).unwrap();
            apply_rows(&mut state, changes);
            assert_eq!(rows(&state), expected);
            assert_eq!(state.setting(Key::ActiveDpi).unwrap().value, active);
            assert_eq!(state.setting(Key::DpiCount).unwrap().value, 4);
        }
    }

    #[test]
    fn moving_a_level_shifts_its_neighbors_and_follows_local_selection() {
        let a = (400, 400, 1);
        let b = (800, 400, 2);
        let c = (1600, 800, 3);
        let d = (3200, 1600, 4);
        let mut state = dpi_rows(&[a, b, c, d]);
        let slots: Vec<_> = visible_levels(&state).collect();
        let (changes, local) =
            reorder_changes(&state, moved_pairs(&slots, 0, 2).unwrap(), 1).unwrap();
        apply_rows(&mut state, changes);
        assert_eq!(rows(&state), [b, c, a, d]);
        assert_eq!(local, 0);

        let (changes, local) =
            reorder_changes(&state, moved_pairs(&slots, 3, 0).unwrap(), local).unwrap();
        apply_rows(&mut state, changes);
        assert_eq!(rows(&state), [d, b, c, a]);
        assert_eq!(local, 1);
    }

    #[test]
    fn reordering_uses_only_available_fields_and_rejects_incompatible_slots() {
        let mut state = State {
            settings: vec![
                Setting::choice(Key::DpiX(1), 800, &[400, 800]),
                Setting::choice(Key::DpiX(3), 400, &[400, 800]),
                Setting::range(Key::DpiCount, 4, 1, 5, 1),
                Setting::choice(Key::DpiX(4), 1600, &[1600]),
            ],
            ..State::default()
        };
        let slots: Vec<_> = visible_levels(&state).collect();
        assert!(moved_pairs(&slots, 1, 4).is_none());
        let plan = |state: &State| reorder_changes(state, moved_pairs(&slots, 1, 3).unwrap(), 1);
        let (changes, local) = plan(&state).unwrap();
        assert!(matches!(
            changes.as_slice(),
            [
                Change::Set(Key::DpiX(1), 400),
                Change::Set(Key::DpiX(3), 800)
            ]
        ));
        assert_eq!(local, 3);

        state.settings[1] = Setting::choice(Key::DpiX(3), 400, &[400, 1600]);
        assert!(plan(&state).is_err());
        state.settings[1] = Setting::choice(Key::DpiX(3), 400, &[400, 800]);
        state
            .settings
            .push(Setting::range(Key::DpiY(1), 800, 50, 4000, 50));
        assert!(plan(&state).is_err());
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
