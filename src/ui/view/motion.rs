use super::*;
use gpui::{App, RenderOnce};
use std::time::Instant;

// Draw behind the content so a hover never replaces a selection or a color sample.
#[derive(gpui::IntoElement)]
pub(super) struct Hover {
    pub round: bool,
}

impl RenderOnce for Hover {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let hovered = window.use_state(cx, |_, _| false);
        let spring = controls::selection_spring(*hovered.read(cx));
        div()
            .id("hover")
            .absolute()
            .top_0()
            .bottom_0()
            .left_0()
            .right_0()
            .rounded_md()
            .when(self.round, |layer| layer.rounded_full())
            .on_hover(move |over, _, cx| {
                hovered.update(cx, |value, cx| {
                    *value = *over;
                    cx.notify();
                });
            })
            .with_spring("hover-fade", spring, |layer, t| {
                layer.bg(rgb(INK).opacity(0.11 * t.clamp(0., 1.)))
            })
    }
}

// Only the incoming text participates in layout, so a change never adds a row.
#[derive(gpui::IntoElement)]
pub(super) struct Caption(pub &'static str, pub SharedString);

#[derive(gpui::IntoElement)]
pub(super) struct DpiReading(pub SharedString);

struct CaptionState {
    current: SharedString,
    previous: Option<(SharedString, Instant)>,
    width: Option<gpui::Pixels>,
    start_width: Option<gpui::Pixels>,
}

impl RenderOnce for DpiReading {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let style = window.text_style();
        let width = window
            .text_system()
            .layout_line(
                self.0.clone(),
                style.font_size.to_pixels(window.rem_size()),
                &[style.to_run(self.0.len())],
                None,
            )
            .width
            .ceil();
        Caption("active-dpi", self.0).animate(window, cx, Some(width))
    }
}

impl RenderOnce for Caption {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        self.animate(window, cx, None)
    }
}

impl Caption {
    fn animate(self, window: &mut Window, cx: &mut App, width: Option<gpui::Pixels>) -> Div {
        window.with_global_id(self.0.into(), |id, window| {
            window.with_element_state(id, |state: Option<CaptionState>, window| {
                let mut state = state.unwrap_or_else(|| CaptionState {
                    current: self.1.clone(),
                    previous: None,
                    width,
                    start_width: width,
                });
                if state.current != self.1 {
                    state.start_width = state.width;
                    state.previous = Some((
                        std::mem::replace(&mut state.current, self.1),
                        Instant::now(),
                    ));
                }
                let mut label = div().relative();
                let mut t = 1.;
                state.width = width;
                if let Some((old, started)) = &state.previous {
                    let ms = started.elapsed().as_secs_f32() * 1000.;
                    if ms < 250. && !cx.reduce_motion() {
                        window.request_animation_frame();
                        // Make room before wider digits appear. For a shorter value,
                        // keep the suffix clear of the outgoing digits until they fade.
                        if let (Some(from), Some(to)) = (state.start_width, width) {
                            let delay = if to < from { 90. } else { 0. };
                            let slide = ((ms - delay) / 100.).clamp(0., 1.);
                            state.width = Some(from + (to - from) * (1. - (1. - slide).powi(3)));
                        }
                        let out = (ms / 90.).min(1.);
                        t = 1. - (1. - ((ms - 100.) / 150.).max(0.)).powi(3);
                        if out < 1. {
                            label = label.child(
                                div()
                                    .absolute()
                                    .left_0()
                                    .top(px(-6. * out))
                                    .whitespace_nowrap()
                                    .opacity(1. - out)
                                    .child(old.clone()),
                            );
                        }
                    } else {
                        state.previous = None;
                    }
                }
                if let Some(w) = state.width {
                    label = label
                        .w(w)
                        .flex_shrink_0()
                        .whitespace_nowrap()
                        .overflow_hidden();
                }
                (
                    label.child(
                        div()
                            .relative()
                            .top(px(8. * (1. - t)))
                            .opacity(t)
                            .child(state.current.clone()),
                    ),
                    state,
                )
            })
        })
    }
}

pub(super) fn popup(id: &'static str, card: Stateful<Div>, backdrop: Div, inset: f32) -> Div {
    div()
        .absolute()
        .top_0()
        .left_0()
        .size_full()
        .flex()
        .items_center()
        .justify_center()
        .pl(px(inset))
        .child(
            backdrop
                .absolute()
                .top_0()
                .left_0()
                .size_full()
                .occlude()
                .with_animation("dim", transition(190), |layer, t| layer.opacity(t)),
        )
        .child(card.with_animation(id, transition(260), |card, t| {
            card.relative()
                .top(px(24. * (1. - t)))
                .opacity((t * 1.35).min(1.))
        }))
}
