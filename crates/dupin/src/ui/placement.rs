use dupin_core::{DisplaySelection, Position};
use rune::{Align, DisplayTarget, OverlayPlacement, ResizeAnchor, ScreenEdge, Tx};

use super::Ui;

const SPOTLIGHT_EDGE_MARGIN: f32 = 180.0;

impl Ui {
    pub(super) fn place_panel(&mut self, tx: &mut Tx) {
        self.display_notice = None;
        let edge = panel_edge(self.position);
        tx.set_resize_anchor(resize_anchor(edge));
        let display = (!rune::tooling::is_headless())
            .then(|| selected_display(self.display))
            .flatten();
        let screen = display.as_ref().map(|display| display.screen).or_else(|| {
            rune::tooling::is_headless()
                .then(PanelScreen::simulated)
                .flatten()
        });
        if screen != self.screen {
            self.screen = screen;
            self.prefs
                .update(move |prefs, _| prefs.reflect_panel_screen(screen));
        }
        self.fit_list();
        let (display, align, inset, margin) = if let Some(display) = display {
            self.display_notice = display.notice;
            let place = panel_offsets(
                display.screen.frame,
                display.screen.visible,
                self.theme.panel_width,
                self.position,
            );
            (display.target, Align::Start, place.inset, place.margin)
        } else {
            let display = match self.display {
                DisplaySelection::Mouse => DisplayTarget::UnderPointer,
                DisplaySelection::Main | DisplaySelection::Active => DisplayTarget::Primary,
            };
            (display, Align::Center, 0.0, SPOTLIGHT_EDGE_MARGIN)
        };
        self.me.place(
            display,
            OverlayPlacement::Edge {
                edge,
                margin,
                align,
                inset,
            },
        );
    }

    pub(super) fn fit_list(&mut self) {
        let room = self
            .screen
            .map(|screen| screen.list_room(self.theme.panel_width, self.position));
        self.list_budget = crate::view::list_fit(room, self.rows, f32::from(self.theme.row_height)).budget;
    }
}

struct SelectedDisplay {
    target: DisplayTarget,
    screen: PanelScreen,
    notice: Option<crate::platform::window::DisplayNotice>,
}

#[cfg(target_os = "macos")]
fn selected_display(selection: DisplaySelection) -> Option<SelectedDisplay> {
    let geometry = crate::platform::window::display_geometry(selection)?;
    let frame = geometry.frame;
    let visible = geometry.visible_frame;
    let screen = PanelScreen {
        frame: ScreenRect::new(
            frame.origin.x,
            frame.origin.y,
            frame.size.width,
            frame.size.height,
        ),
        visible: ScreenRect::new(
            visible.origin.x,
            visible.origin.y,
            visible.size.width,
            visible.size.height,
        ),
    };
    Some(SelectedDisplay {
        target: DisplayTarget::Native(rune::NativeDisplayId::MacOS(geometry.native_id)),
        screen,
        notice: geometry.notice,
    })
}

#[cfg(target_os = "linux")]
fn selected_display(selection: DisplaySelection) -> Option<SelectedDisplay> {
    let display = crate::platform::window::display(selection)?;
    let target = DisplayTarget::Native(display.native_id()?);
    let (x, y) = display.position;
    let (w, h) = display.size;
    let ((vx, vy), (vw, vh)) = display.work_area();
    let scale = display.scale;
    let logical = |pixels: f64| pixels / scale;
    let screen = PanelScreen {
        frame: ScreenRect::new(0.0, 0.0, logical(w.into()), logical(h.into())),
        visible: ScreenRect::new(
            logical(f64::from(vx) - f64::from(x)),
            logical(f64::from(y) + f64::from(h) - f64::from(vy) - f64::from(vh)),
            logical(vw.into()),
            logical(vh.into()),
        ),
    };
    Some(SelectedDisplay {
        target,
        screen,
        notice: None,
    })
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct ScreenRect {
    x: f64,
    y: f64,
    width: f64,
    height: f64,
}

impl ScreenRect {
    fn new(x: f64, y: f64, width: f64, height: f64) -> Self {
        Self { x, y, width, height }
    }

    fn top(self) -> f64 {
        self.y + self.height
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PanelScreen {
    frame: ScreenRect,
    visible: ScreenRect,
}

impl PanelScreen {
    pub fn current(selection: DisplaySelection) -> Option<Self> {
        if rune::tooling::is_headless() {
            return Self::simulated();
        }
        selected_display(selection).map(|display| display.screen)
    }

    fn simulated() -> Option<Self> {
        let value = std::env::var("DUPIN_HEADLESS_DISPLAY").ok()?;
        let screen = Self::parse(&value);
        if screen.is_none() {
            crate::log::warn(&format!(
                "DUPIN_HEADLESS_DISPLAY is {value:?}, not <width>x<height>; using the default list"
            ));
        }
        screen
    }

    fn parse(value: &str) -> Option<Self> {
        let (w, h) = value.split_once('x')?;
        let (w, h) = (w.trim().parse::<f64>().ok()?, h.trim().parse::<f64>().ok()?);
        if !(w > 0.0 && h > 0.0) {
            return None;
        }
        let area = ScreenRect::new(0.0, 0.0, w, h);
        Some(Self {
            frame: area,
            visible: area,
        })
    }

    pub fn list_room(self, width: u16, position: Position) -> f32 {
        panel_offsets(self.frame, self.visible, width, position).list_room
    }
}

#[derive(Debug, PartialEq)]
struct PanelOffsets {
    inset: f32,
    margin: f32,
    list_room: f32,
}

fn panel_edge(position: Position) -> ScreenEdge {
    if position.grows_up() {
        ScreenEdge::Bottom
    } else {
        ScreenEdge::Top
    }
}

fn resize_anchor(edge: ScreenEdge) -> ResizeAnchor {
    match edge {
        ScreenEdge::Bottom => ResizeAnchor::Bottom,
        ScreenEdge::Top => ResizeAnchor::TopLeft,
    }
}

fn panel_offsets(frame: ScreenRect, visible: ScreenRect, width: u16, position: Position) -> PanelOffsets {
    let inset = visible.x - frame.x + ((visible.width - f64::from(width)) / 2.0).max(0.0);
    let outside = match panel_edge(position) {
        ScreenEdge::Top => frame.top() - visible.top(),
        ScreenEdge::Bottom => visible.y - frame.y,
    };
    let room = (visible.height - f64::from(crate::app::HEADER_HEIGHT)).max(0.0);
    let offset = match position {
        Position::Center => room / 2.0,
        Position::Top | Position::Bottom => f64::from(SPOTLIGHT_EDGE_MARGIN).min(room),
    };
    PanelOffsets {
        inset: inset as f32,
        margin: (outside + offset) as f32,
        list_room: (room - offset) as f32,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rect(x: f64, y: f64, width: f64, height: f64) -> ScreenRect {
        ScreenRect::new(x, y, width, height)
    }

    fn offsets(inset: f32, margin: f32, list_room: f32) -> PanelOffsets {
        PanelOffsets {
            inset,
            margin,
            list_room,
        }
    }

    #[test]
    fn places_the_query_inside_the_selected_screens_visible_frame() {
        let frame = rect(100.0, -900.0, 1440.0, 900.0);
        let visible = rect(160.0, -850.0, 1380.0, 820.0);
        assert_eq!(
            panel_offsets(frame, visible, 680, Position::Center),
            offsets(410.0, 408.0, 378.0)
        );
        assert_eq!(
            panel_offsets(frame, visible, 680, Position::Top),
            offsets(410.0, 210.0, 576.0)
        );
        assert_eq!(
            panel_offsets(frame, visible, 400, Position::Center),
            offsets(550.0, 408.0, 378.0)
        );
    }

    #[test]
    fn top_spacing_cannot_push_the_query_below_the_visible_area() {
        let frame = rect(-800.0, 200.0, 800.0, 150.0);
        let visible = rect(-800.0, 200.0, 800.0, 120.0);
        assert_eq!(
            panel_offsets(frame, visible, 680, Position::Top),
            offsets(60.0, 86.0, 0.0)
        );
    }

    #[test]
    fn a_simulated_display_sizes_the_list_as_a_real_one_would() {
        use dupin_core::Rows;
        let budget = |room| crate::view::list_fit(room, Rows::Auto, 52.0).budget;
        let real = rect(0.0, 0.0, 1728.0, 2560.0);
        let room = panel_offsets(real, real, 680, Position::Center).list_room;
        let simulated = PanelScreen::parse("1728x2560").unwrap();
        assert_eq!(simulated.list_room(680, Position::Center), room);
        assert_eq!(
            budget(Some(room)),
            832.0,
            "a 2560-point display reaches the list's maximum"
        );
        let short = PanelScreen::parse("1440x900").unwrap();
        assert_eq!(budget(Some(short.list_room(680, Position::Center))), budget(None));
        for bad in ["", "1440", "1440x", "x900", "0x900", "1440x-1", "wide x tall"] {
            assert_eq!(PanelScreen::parse(bad), None, "{bad:?}");
        }
    }

    #[test]
    fn the_bottom_position_mirrors_the_top_from_the_visible_frames_bottom() {
        let frame = rect(100.0, -900.0, 1440.0, 900.0);
        let visible = rect(160.0, -850.0, 1380.0, 820.0);
        assert_eq!(panel_edge(Position::Bottom), ScreenEdge::Bottom);
        assert_eq!(panel_edge(Position::Top), ScreenEdge::Top);
        assert_eq!(panel_edge(Position::Center), ScreenEdge::Top);
        let anchor = |position| resize_anchor(panel_edge(position));
        assert_eq!(anchor(Position::Bottom), ResizeAnchor::Bottom);
        assert_eq!(anchor(Position::Top), ResizeAnchor::TopLeft);
        assert_eq!(anchor(Position::Center), ResizeAnchor::TopLeft);
        assert_eq!(
            panel_offsets(frame, visible, 680, Position::Bottom),
            offsets(410.0, 230.0, 576.0)
        );
        let short = rect(-800.0, 200.0, 800.0, 120.0);
        assert_eq!(
            panel_offsets(short, short, 680, Position::Bottom),
            offsets(60.0, 56.0, 0.0)
        );
    }

    #[test]
    fn a_taller_display_leaves_the_list_more_room() {
        let short = rect(0.0, 0.0, 1440.0, 900.0);
        let tall = rect(0.0, 0.0, 2560.0, 1440.0);
        for position in [Position::Center, Position::Top, Position::Bottom] {
            let short = panel_offsets(short, short, 680, position).list_room;
            let tall = panel_offsets(tall, tall, 680, position).list_room;
            assert!(tall > short, "{position:?}: {tall} <= {short}");
        }
    }
}
