use super::*;

const SIZE: (f32, f32) = (720.0, 900.0);

fn runtime(view: fn(&Demo, &mut Cx<Demo>) -> El) -> Runtime<Demo> {
    let mut runtime = Runtime::new(Demo::default(), view, SIZE, rune::Env::default());
    runtime.frame(0.0);
    runtime
}

fn tab(runtime: &mut Runtime<Demo>, shift: bool) {
    runtime.key(KeyEvent {
        key: Key::Tab,
        mods: rune::Mods {
            shift,
            ..Default::default()
        },
    });
    runtime.frame(0.0);
}

/// The focused element's path, and whether it is the first or the last stop.
fn focus(runtime: &mut Runtime<Demo>) -> (String, bool, bool) {
    let path = runtime
        .elements()
        .into_iter()
        .find(|element| element.focused)
        .map(|element| element.path)
        .unwrap_or_default();
    let mut ends = (false, false);
    runtime.update(|_, tx| ends = (tx.focus_within(FIRST_STOP), tx.focus_within(LAST_STOP)));
    (path, ends.0, ends.1)
}

fn press(runtime: &mut Runtime<Demo>, key: &str) {
    let (x, y) = runtime.find(key).unwrap_or_else(|| panic!("{key} is drawn"));
    runtime.pointer_down(x, y);
    runtime.pointer_up(x, y);
    runtime.frame(0.0);
}

#[test]
fn every_bundled_shader_compiles_for_the_page() {
    assert_eq!(Demo::default().examples.len(), dupin_shader::EXAMPLES.len());
}

#[test]
fn the_stops_tab_leaves_from_are_the_ends_of_the_tab_order() {
    // Without the hook Tab wraps, so one lap of it is the whole order.
    let mut runtime = runtime(page);
    // A changed theme enables Reset, which joins the order.
    runtime.update(|s, _| s.theme.panel_width = 900);
    runtime.frame(0.0);
    let mut lap = Vec::new();
    loop {
        tab(&mut runtime, false);
        let stop = focus(&mut runtime);
        if lap.first() == Some(&stop) {
            break;
        }
        assert!(lap.len() < 32, "Tab never came back round: {lap:?}");
        lap.push(stop);
    }
    let firsts: Vec<_> = lap.iter().map(|(_, first, _)| *first).collect();
    let lasts: Vec<_> = lap.iter().map(|(_, _, last)| *last).collect();
    assert!(lap.len() > 2, "{lap:?}");
    assert_eq!(firsts.iter().position(|first| *first), Some(0), "{lap:?}");
    assert_eq!(firsts.iter().filter(|first| **first).count(), 1, "{lap:?}");
    assert_eq!(
        lasts.iter().position(|last| *last),
        Some(lap.len() - 1),
        "{lap:?}"
    );
}

#[test]
fn tab_past_either_end_is_left_to_the_page() {
    let mut runtime = runtime(view);
    tab(&mut runtime, false);
    let first = focus(&mut runtime);
    assert!(first.1, "{first:?}");
    // Shift+Tab from the first stop would wrap to the last; the page takes it instead.
    tab(&mut runtime, true);
    assert_eq!(focus(&mut runtime), first);

    runtime.update(|_, tx| tx.focus(LAST_STOP, true));
    runtime.frame(0.0);
    let last = focus(&mut runtime);
    assert!(last.2, "{last:?}");
    tab(&mut runtime, false);
    assert_eq!(focus(&mut runtime), last);
    // Inside the demo Tab still moves.
    tab(&mut runtime, true);
    assert_ne!(focus(&mut runtime), last);
}

#[test]
fn entering_focuses_the_end_tab_came_in_at() {
    let mut runtime = runtime(view);
    for (dark, segment) in [
        (None, "segment2"),
        (Some(false), "segment0"),
        (Some(true), "segment1"),
    ] {
        runtime.update(move |s, tx| {
            s.preview_dark = dark;
            // Elsewhere first, so landing on the stop is the entry's doing.
            tx.focus("color-0", true);
        });
        runtime.frame(0.0);
        runtime.update(|s, tx| tx.focus(entry_stop(s, false), true));
        runtime.frame(0.0);
        let (path, first, _) = focus(&mut runtime);
        assert!(first && path.ends_with(segment), "{dark:?}: {path}");
    }
    runtime.update(|s, tx| tx.focus(entry_stop(s, true), true));
    runtime.frame(0.0);
    let (path, _, last) = focus(&mut runtime);
    assert!(last, "{path}");
}

#[test]
fn the_backdrop_menu_offers_the_examples_and_a_pick_draws_its_shader() {
    let mut runtime = runtime(view);
    assert_eq!(runtime.state.backdrop_title(), "Flow");
    press(&mut runtime, "backdrop-trigger");
    let menu = runtime.popup_menu().expect("the Backdrop menu opens");
    let snow = "shaders/snow.wgsl";
    assert!(format!("{menu:?}").contains(snow), "{menu:?}");
    runtime.resolve_popup(Some(snow)).unwrap();
    runtime.frame(0.0);
    assert_eq!(runtime.state.backdrop, Backdrop::File(snow.to_owned()));
    assert_eq!(runtime.state.backdrop_title(), "Snow");
    let drawn = scene(&runtime, false).expect("Snow draws").module;
    assert!(Arc::ptr_eq(&drawn, &runtime.state.example(snow).unwrap().module));

    press(&mut runtime, "backdrop-trigger");
    runtime.resolve_popup(Some(OFF)).unwrap();
    runtime.frame(0.0);
    assert!(scene(&runtime, false).is_none());
}

#[test]
fn the_controls_change_the_theme_the_preview_draws() {
    let mut runtime = runtime(view);
    let caption = |runtime: &Runtime<Demo>| {
        runtime
            .elements()
            .into_iter()
            .filter_map(|element| element.text)
            .find(|text| text.contains(" pt corners"))
            .expect("the preview's caption")
    };
    assert_eq!(caption(&runtime), "680 × 52 · 15 pt · 14 pt corners");
    // Ocean, the second palette.
    press(&mut runtime, "color-1");
    assert_eq!(runtime.state.theme.dark.accent.as_deref(), Some("#176EA6"));
    runtime.update(|s, _| {
        s.set_theme(|t| {
            t.panel_width = 900;
            t.corner_radius = 28;
        })
    });
    runtime.frame(0.0);
    assert_eq!(caption(&runtime), "900 × 52 · 15 pt · 28 pt corners");
    press(&mut runtime, "reset-theme");
    assert_eq!(runtime.state.theme, Theme::default());
}

#[test]
fn the_backdrop_animates_only_while_the_page_shows_it() {
    let mut runtime = runtime(view);
    assert!(scene(&runtime, false).expect("Flow draws").live);
    runtime.update(|s, _| s.on_screen = false);
    runtime.frame(0.0);
    assert!(!scene(&runtime, false).expect("Flow still draws").live);
    runtime.update(|s, _| s.on_screen = true);
    runtime.frame(0.0);
    assert!(scene(&runtime, false).expect("Flow draws").live);
}
