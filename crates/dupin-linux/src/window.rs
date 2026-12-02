use dupin_core::DisplaySelection;
use x11rb::connection::Connection;
use x11rb::protocol::xproto::ConnectionExt as _;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum DisplayNotice {
    AccessibilityRequired,
    FocusedWindowUnavailable,
}

pub fn display(selection: DisplaySelection) -> Option<rune::Display> {
    let displays = rune::displays();
    let primary = || {
        displays
            .iter()
            .find(|display| display.primary)
            .or_else(|| displays.first())
    };
    if selection == DisplaySelection::Mouse
        && let Some((x, y)) = pointer()
        && let Some(display) = displays.iter().find(|display| {
            let (left, top) = display.position;
            let (width, height) = display.size;
            (left..left + width as i32).contains(&x) && (top..top + height as i32).contains(&y)
        })
    {
        return Some(display.clone());
    }
    primary().cloned()
}

fn pointer() -> Option<(i32, i32)> {
    let (connection, screen) = x11rb::connect(None).ok()?;
    let root = connection.setup().roots.get(screen)?.root;
    let reply = connection.query_pointer(root).ok()?.reply().ok()?;
    reply
        .same_screen
        .then(|| (i32::from(reply.root_x), i32::from(reply.root_y)))
}
