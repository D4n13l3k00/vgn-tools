pub(super) mod bytech;
pub(super) mod jm;
pub(super) mod kc;
pub(super) mod king;
pub(super) mod ld;
pub(super) mod ry;
pub(super) mod yjx;

use super::model::{Binding, Key, Playback, State};

pub(crate) fn supports_action(
    family: &str,
    state: &State,
    index: usize,
    binding: &Binding,
) -> bool {
    match family {
        "vgn-f1-pm" | "vgn-y2" => {
            !matches!(binding, Binding::ProfileCycle) || state.setting(Key::Profile).is_some()
        }
        "vgn-byMs" => match binding {
            Binding::ProfileCycle => state.profile_cycle,
            Binding::WheelLeft | Binding::WheelRight | Binding::WheelUp | Binding::WheelDown => {
                false
            }
            _ => true,
        },
        "vgn-ldMs" => ld::supports_action(binding),
        "vgn-ry-mouse" => ry::supports_action(binding),
        "vgn-kc2" => kc::supports_action(binding),
        "vgn-king" => king::supports_action(binding),
        "yongjiaxin" => yjx::supports_action(index, binding),
        _ => false,
    }
}

pub(crate) fn supports_playback(family: &str, firmware: &str, mode: Playback) -> bool {
    match family {
        "vgn-ldMs" => mode != Playback::SameKey,
        "vgn-ry-mouse" => mode != Playback::AnyKey,
        "vgn-king" if matches!(firmware.split_whitespace().next(), Some("3.2.8" | "3.2.99")) => {
            mode == Playback::Count
        }
        _ => true,
    }
}
