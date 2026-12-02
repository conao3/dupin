use std::rc::Rc;

use rune::{El, Mods, PhysicalInput, PhysicalKeyCode, Shortcut, ShortcutError, col, icon, row, text};
use rune_kit::{Kit, shortcut_error_message};
use rune_theme_opencode::icons::CLOSE;

use super::Prefs;

const ERROR_MAX_W: f32 = 220.0;

#[derive(Clone, Debug, Default)]
pub(super) struct ShortcutState {
    shortcut: Option<Shortcut>,
    phase: Phase,
    held: Mods,
    unregistered: bool,
}

#[derive(Clone, Debug, Default)]
enum Phase {
    #[default]
    Idle,
    Capturing {
        refusal: Option<Refusal>,
        finishing: Option<PhysicalKeyCode>,
    },
    Swallowing {
        key: PhysicalKeyCode,
    },
}

#[derive(Clone, Debug)]
struct Refusal {
    error: ShortcutError,
    chord: Option<Shortcut>,
}

enum Step {
    Pass,
    Consumed,
    Propose(Option<Shortcut>),
}

impl ShortcutState {
    pub(super) fn new(shortcut: Option<Shortcut>) -> Self {
        Self {
            shortcut,
            ..Self::default()
        }
    }

    pub(super) fn shortcut(&self) -> Option<&Shortcut> {
        self.shortcut.as_ref()
    }

    pub(super) fn is_recording(&self) -> bool {
        matches!(self.phase, Phase::Capturing { .. })
    }

    pub(super) fn mark_unregistered(&mut self) {
        self.unregistered = true;
    }

    fn refusal(&self) -> Option<&Refusal> {
        match &self.phase {
            Phase::Capturing { refusal, .. } => refusal.as_ref(),
            _ => None,
        }
    }

    pub(super) fn error(&self) -> Option<&ShortcutError> {
        self.refusal().map(|refusal| &refusal.error)
    }

    pub(super) fn refused(&self) -> Option<&Shortcut> {
        self.refusal().and_then(|refusal| refusal.chord.as_ref())
    }

    pub(super) fn keycaps(&self) -> Vec<String> {
        if let Some(chord) = self.refused() {
            chord.keycaps()
        } else if self.is_recording() {
            rune::modifier_keycaps(self.held)
        } else {
            self.shortcut.as_ref().map(Shortcut::keycaps).unwrap_or_default()
        }
    }

    pub(super) fn begin(&mut self) {
        self.phase = Phase::Capturing {
            refusal: None,
            finishing: None,
        };
    }

    fn finishing(&self) -> Option<PhysicalKeyCode> {
        match self.phase {
            Phase::Capturing { finishing, .. } => finishing,
            Phase::Swallowing { key } => Some(key),
            Phase::Idle => None,
        }
    }

    pub(super) fn cancel(&mut self) {
        self.phase = match self.finishing() {
            Some(key) => Phase::Swallowing { key },
            None => Phase::Idle,
        };
        self.held = Mods::default();
    }

    fn refuse(&mut self, error: ShortcutError, chord: Option<Shortcut>) {
        if let Phase::Capturing { refusal, .. } = &mut self.phase {
            *refusal = Some(Refusal { error, chord });
        }
    }

    fn hold(&mut self, mods: Mods) {
        let held = self.held;
        let pressed = (mods.ctrl && !held.ctrl)
            || (mods.alt && !held.alt)
            || (mods.shift && !held.shift)
            || (mods.cmd && !held.cmd)
            || (mods.logo && !held.logo);
        if pressed && let Phase::Capturing { refusal, .. } = &mut self.phase {
            *refusal = None;
        }
        self.held = mods;
    }

    fn input(&mut self, event: &PhysicalInput, disabled: bool) -> Step {
        if disabled && !matches!(event, PhysicalInput::FocusLost) {
            return Step::Pass;
        }
        match *event {
            PhysicalInput::FocusLost => {
                let active = !matches!(self.phase, Phase::Idle);
                self.held = Mods::default();
                self.phase = Phase::Idle;
                if active { Step::Consumed } else { Step::Pass }
            }
            PhysicalInput::Modifiers(mods) => {
                self.hold(mods);
                if self.is_recording() {
                    Step::Consumed
                } else {
                    Step::Pass
                }
            }
            PhysicalInput::Key {
                key,
                mods,
                pressed,
                repeat,
                ..
            } => {
                self.hold(mods);
                if self.finishing() == Some(key) {
                    if !pressed {
                        self.phase = match self.phase {
                            Phase::Capturing { ref refusal, .. } => Phase::Capturing {
                                refusal: refusal.clone(),
                                finishing: None,
                            },
                            _ => Phase::Idle,
                        };
                    }
                    return Step::Consumed;
                }
                if !self.is_recording() {
                    return Step::Pass;
                }
                if !pressed || repeat || is_modifier(key) {
                    return Step::Consumed;
                }
                if let Phase::Capturing { finishing, .. } = &mut self.phase {
                    *finishing = Some(key);
                }
                match key {
                    PhysicalKeyCode::Escape => {
                        self.cancel();
                        Step::Consumed
                    }
                    PhysicalKeyCode::Backspace => Step::Propose(None),
                    _ => match Shortcut::from_physical_key(key, mods) {
                        Ok(chord) => match chord.require_modifier() {
                            Ok(()) => Step::Propose(Some(chord)),
                            Err(error) => {
                                self.refuse(error, Some(chord));
                                Step::Consumed
                            }
                        },
                        Err(error) => {
                            self.refuse(error, None);
                            Step::Consumed
                        }
                    },
                }
            }
        }
    }

    fn finish(&mut self, next: Option<Shortcut>, result: Result<(), ShortcutError>) {
        match result {
            Ok(()) => {
                self.shortcut = next;
                self.unregistered = false;
                self.cancel();
            }
            Err(error) => self.refuse(error, next),
        }
    }
}

fn is_modifier(key: PhysicalKeyCode) -> bool {
    use PhysicalKeyCode::*;
    matches!(
        key,
        ShiftLeft
            | ShiftRight
            | ControlLeft
            | ControlRight
            | AltLeft
            | AltRight
            | SuperLeft
            | SuperRight
            | Fn
            | FnLock
    )
}

type Access = Rc<dyn Fn(&mut Prefs) -> &mut ShortcutState>;
type Change = Rc<dyn Fn(&mut Prefs, Option<&Shortcut>) -> Result<(), ShortcutError>>;

fn propose(s: &mut Prefs, access: &Access, change: &Change, next: Option<Shortcut>) {
    let state = access(s);
    if state.shortcut == next && !state.unregistered {
        state.finish(next, Ok(()));
        return;
    }
    let result = change(s, next.as_ref());
    access(s).finish(next, result);
}

pub(super) struct ShortcutKeycap<'a> {
    key: String,
    label: String,
    state: &'a ShortcutState,
    locked: bool,
    conflict: Option<String>,
}

impl<'a> ShortcutKeycap<'a> {
    pub(super) fn new(key: impl Into<String>, label: impl Into<String>, state: &'a ShortcutState) -> Self {
        Self {
            key: key.into(),
            label: label.into(),
            state,
            locked: false,
            conflict: None,
        }
    }

    pub(super) fn locked(mut self, locked: bool) -> Self {
        self.locked = locked;
        self
    }

    pub(super) fn conflict(mut self, conflict: Option<String>) -> Self {
        self.conflict = conflict;
        self
    }

    pub(super) fn build(
        self,
        k: &Kit,
        access: impl Fn(&mut Prefs) -> &mut ShortcutState + 'static,
        change: impl Fn(&mut Prefs, Option<&Shortcut>) -> Result<(), ShortcutError> + 'static,
    ) -> El {
        let c = &k.c;
        let access: Access = Rc::new(access);
        let change: Change = Rc::new(change);
        let state = self.state;
        let recording = state.is_recording();
        let caps = state.keycaps();
        let keys = caps.join("");
        let (words, ink) = match (caps.is_empty(), recording) {
            (false, _) => (keys.clone(), c.text_base),
            (true, true) => ("Press keys".to_owned(), c.text_muted),
            (true, false) => ("Record".to_owned(), c.text_muted),
        };
        let mut keycap = row()
            .key(&self.key)
            .role("button")
            .label(&self.label)
            .a11y_value(if keys.is_empty() {
                "Not set".to_owned()
            } else {
                keys
            })
            .focusable(!self.locked)
            .disabled(self.locked)
            .focus_ring(2.0, 0.0, c.border_focus)
            .h(24.0)
            .min_w(24.0)
            .px(8.0)
            .center()
            .radius(k.radius.sm)
            .child(text(words).font(k.ty.ui_medium.lh(16.0)).color(ink).a11y_hidden());
        keycap = if let Some(_error) = state.error() {
            keycap.fill(c.bg_base).border(1.0, c.danger.border)
        } else if recording {
            keycap.fill(c.bg_base).border(1.0, c.border_focus)
        } else {
            let mut raised = keycap
                .fill(c.bg_button_neutral)
                .hover(c.surface_raised_hover)
                .press(c.pressed);
            for shadow in &k.elevation.button_neutral {
                raised = raised.box_shadow(*shadow);
            }
            raised
        };
        if recording {
            keycap = keycap.description("Press a shortcut. Escape cancels; Backspace clears.");
        }
        if !self.locked {
            let begin = access.clone();
            keycap = keycap.on_press(move |s: &mut Prefs| begin(s).begin());
        }
        let (input, proposed, locked) = (access.clone(), change.clone(), self.locked);
        keycap =
            keycap.on_physical_input(
                move |s: &mut Prefs, event, _| match input(s).input(event, locked) {
                    Step::Pass => false,
                    Step::Consumed => true,
                    Step::Propose(next) => {
                        propose(s, &input, &proposed, next);
                        true
                    }
                },
            );

        let mut controls = row().gap(4.0).center_y();
        if state.shortcut().is_some() && !recording && !self.locked {
            let (access, change) = (access.clone(), change.clone());
            controls = controls.child(
                row()
                    .key(format!("{}-clear", self.key))
                    .role("button")
                    .label("Clear")
                    .focusable(true)
                    .focus_ring(2.0, 0.0, c.border_focus)
                    .size(24.0, 24.0)
                    .center()
                    .radius(k.radius.sm)
                    .hover(c.hover)
                    .press(c.pressed)
                    .on_press(move |s: &mut Prefs| {
                        access(s).begin();
                        propose(s, &access, &change, None);
                    })
                    .child(icon(&CLOSE, 16.0).color(c.icon_muted)),
            );
        }
        let controls = controls.child(keycap);
        let mut root = col()
            .key(format!("{}-field", self.key))
            .gap(4.0)
            .items_end()
            .child(controls);
        if let Some(error) = state.error() {
            let message = self
                .conflict
                .filter(|_| *error == ShortcutError::Conflict)
                .unwrap_or_else(|| shortcut_error_message(error, state.refused()));
            root = root.child(
                text(message)
                    .key("error")
                    .role("alert")
                    .font(k.ty.small_medium)
                    .color(c.danger.fg)
                    .wrap()
                    .max_w(ERROR_MAX_W),
            );
        }
        if self.locked {
            root.layer_opacity(0.5)
        } else {
            root
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(state: &mut ShortcutState, key: PhysicalKeyCode, mods: Mods, pressed: bool) -> Step {
        state.input(
            &PhysicalInput::Key {
                key,
                mods,
                pressed,
                repeat: false,
                text: None,
                consumed_mods: Default::default(),
            },
            false,
        )
    }

    #[test]
    fn a_capture_proposes_a_chord_refuses_one_without_a_modifier_and_swallows_its_release() {
        let ctrl = Mods {
            ctrl: true,
            ..Mods::default()
        };
        let mut state = ShortcutState::new(Some("ctrl+k".parse().unwrap()));
        assert!(matches!(
            key(&mut state, PhysicalKeyCode::KeyJ, ctrl, true),
            Step::Pass
        ));
        state.begin();
        assert!(matches!(
            key(&mut state, PhysicalKeyCode::KeyJ, Mods::default(), true),
            Step::Consumed
        ));
        assert!(state.error().is_some());
        assert_eq!(state.shortcut().unwrap().to_string(), "ctrl+k");
        let Step::Propose(Some(chord)) = key(&mut state, PhysicalKeyCode::KeyQ, ctrl, true) else {
            panic!("⌃Q is proposed");
        };
        state.finish(Some(chord), Ok(()));
        assert!(!state.is_recording());
        let ctrl_label = if cfg!(target_os = "macos") { "⌃" } else { "Ctrl" };
        assert_eq!(state.keycaps(), [ctrl_label, "Q"]);
        assert!(matches!(
            key(&mut state, PhysicalKeyCode::KeyQ, ctrl, false),
            Step::Consumed
        ));
        assert!(matches!(
            key(&mut state, PhysicalKeyCode::KeyQ, ctrl, false),
            Step::Pass
        ));
    }

    #[test]
    fn modifiers_show_in_order_and_escape_keeps_the_shortcut() {
        let mut state = ShortcutState::new(Some("cmd+space".parse().unwrap()));
        state.begin();
        let all = Mods {
            ctrl: true,
            alt: true,
            shift: true,
            logo: true,
            ..Mods::default()
        };
        state.input(&PhysicalInput::Modifiers(all), false);
        let expected = if cfg!(target_os = "macos") {
            ["⌃", "⌥", "⇧", "⌘"]
        } else {
            ["Ctrl", "Alt", "Shift", "Super"]
        };
        assert_eq!(state.keycaps(), expected);
        key(&mut state, PhysicalKeyCode::Escape, Mods::default(), true);
        assert!(!state.is_recording());
        assert_eq!(state.shortcut(), Some(&"cmd+space".parse().unwrap()));
    }
}
