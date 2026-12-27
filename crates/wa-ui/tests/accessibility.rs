//! The reachable accessibility subset: the focus keys and the Reduce Motion query.

use wa_ui::{UiAction, focus_key_action};
use winit::keyboard::{Key, ModifiersState, NamedKey};

#[test]
fn tab_moves_the_focus_forward_and_shift_tab_back() {
    assert_eq!(
        focus_key_action(&Key::Named(NamedKey::Tab), ModifiersState::empty()),
        Some(UiAction::FocusNext)
    );
    assert_eq!(
        focus_key_action(&Key::Named(NamedKey::Tab), ModifiersState::SHIFT),
        Some(UiAction::FocusPrevious)
    );
}

#[test]
fn enter_activates_the_focused_widget() {
    assert_eq!(
        focus_key_action(&Key::Named(NamedKey::Enter), ModifiersState::empty()),
        Some(UiAction::ActivateFocus)
    );
}

#[test]
fn a_key_with_a_command_or_option_modifier_is_not_a_focus_key() {
    for modifiers in [
        ModifiersState::CONTROL,
        ModifiersState::ALT,
        ModifiersState::SUPER,
    ] {
        assert_eq!(
            focus_key_action(&Key::Named(NamedKey::Tab), modifiers),
            None,
            "{modifiers:?} must not move the focus"
        );
        assert_eq!(
            focus_key_action(&Key::Named(NamedKey::Enter), modifiers),
            None,
            "{modifiers:?} must not activate the focus"
        );
    }
}

#[test]
fn the_other_keys_are_not_focus_keys() {
    assert_eq!(
        focus_key_action(&Key::Named(NamedKey::Space), ModifiersState::empty()),
        None
    );
    assert_eq!(
        focus_key_action(&Key::Character("z".into()), ModifiersState::empty()),
        None
    );
}

#[cfg(not(target_os = "macos"))]
#[test]
fn reduce_motion_is_off_outside_macos() {
    assert!(!wa_ui::reduced_motion());
}
