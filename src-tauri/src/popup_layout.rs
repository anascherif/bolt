use crate::capture::{Target, is_terminal_host};
use serde::Serialize;

// Logical pixels; multiplied by the monitor's scale factor before use.
pub const MARGIN: i32 = 24;
pub const GAP: i32 = 10;
pub const MIN_W: i32 = 440;
pub const MAX_W: i32 = 720;
pub const FREE_W: i32 = 560;
pub const DOCK_MIN_W: i32 = 520;
pub const EDGE: i32 = 8;
pub const POINTER_INSET: i32 = 24;
pub const MIN_CARD_H: i32 = 260;
const CURSOR_OFFSET: i32 = 12;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

impl Rect {
    pub fn right(&self) -> i32 {
        self.x + self.w
    }

    pub fn bottom(&self) -> i32 {
        self.y + self.h
    }

    pub fn center_x(&self) -> i32 {
        self.x + self.w / 2
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Point {
    pub x: i32,
    pub y: i32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Theme {
    Light,
    Terminal,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Side {
    Above,
    Below,
    Free,
    Docked,
}

// Every monitor rect is the work area, so the card never sits under the taskbar.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Anchor {
    TextBox {
        rect: Rect,
        cursor: Point,
        monitor: Rect,
    },
    Dock {
        window: Option<Rect>,
        monitor: Rect,
    },
    Cursor {
        point: Point,
        monitor: Rect,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct Placement {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
    pub side: Side,
    pub pointer_x: Option<i32>,
}

pub fn theme_for(target: &Target) -> Theme {
    match target {
        Target::File(_) => Theme::Terminal,
        Target::Window { exe, .. } if is_terminal_host(exe) => Theme::Terminal,
        Target::Window { .. } => Theme::Light,
    }
}

fn px(logical: i32, scale: f64) -> i32 {
    (logical as f64 * scale).round() as i32
}

fn keep_inside(start: i32, len: i32, lo: i32, hi: i32) -> i32 {
    start.min(hi - len).max(lo)
}

fn cap_height(h: i32, monitor: Rect) -> i32 {
    h.min(monitor.h * 7 / 10)
}

// Chromium reports the whole window pane until focus moves once; such a rect says nothing about the box.
fn plausible(rect: Rect, monitor: Rect) -> bool {
    rect.w > 0
        && rect.h > 0
        && rect.x >= monitor.x
        && rect.y >= monitor.y
        && rect.right() <= monitor.right()
        && rect.bottom() <= monitor.bottom()
        && (rect.w as f64) < monitor.w as f64 * 0.9
        && (rect.h as f64) < monitor.h as f64 * 0.9
}

// An implausible box says nothing about where the user is looking; the cursor's monitor does.
pub fn box_or_cursor(rect: Rect, rect_monitor: Rect, cursor: Point, cursor_monitor: Rect) -> Anchor {
    if plausible(rect, rect_monitor) {
        Anchor::TextBox { rect, cursor, monitor: rect_monitor }
    } else {
        Anchor::Cursor { point: cursor, monitor: cursor_monitor }
    }
}

// The transparent margin would otherwise swallow clicks meant for the edge of the box it points at.
// Window-relative; None means the whole window.
pub fn hit_area(p: &Placement, anchor: &Anchor) -> Option<Rect> {
    let Anchor::TextBox { rect, .. } = *anchor else { return None };
    match p.side {
        Side::Above if p.y + p.h > rect.y => Some(Rect { x: 0, y: 0, w: p.w, h: rect.y - p.y }),
        Side::Below if rect.bottom() > p.y => {
            let top = rect.bottom() - p.y;
            Some(Rect { x: 0, y: top, w: p.w, h: p.h - top })
        }
        _ => None,
    }
}

// Move events from our own placement arrive late and can carry an intermediate position (a DPI change
// mid-move); only a position the window still has, and that is not ours, was set by the user.
pub fn is_user_move(event: Point, current: Point, placed: Option<Point>) -> bool {
    event == current && placed != Some(current)
}

pub fn moved_by_user(p: &Placement, window_h: i32, pos: Point, monitor: Rect) -> Placement {
    let h = cap_height(window_h, monitor);
    Placement {
        x: keep_inside(pos.x, p.w, monitor.x, monitor.right()),
        y: keep_inside(pos.y, h, monitor.y, monitor.bottom()),
        w: p.w,
        h,
        side: if p.side == Side::Docked { Side::Docked } else { Side::Free },
        pointer_x: None,
    }
}

pub fn layout(anchor: &Anchor, window_h: i32, scale: f64) -> Placement {
    match *anchor {
        Anchor::TextBox { rect, monitor, .. } if plausible(rect, monitor) => {
            near_box(rect, monitor, window_h, scale)
        }
        Anchor::TextBox {
            cursor, monitor, ..
        }
        | Anchor::Cursor {
            point: cursor,
            monitor,
        } => near_cursor(cursor, monitor, window_h, scale),
        Anchor::Dock { window, monitor } => docked(window, monitor, window_h, scale),
    }
}

fn near_box(anchor: Rect, monitor: Rect, window_h: i32, scale: f64) -> Placement {
    let (margin, edge) = (px(MARGIN, scale), px(EDGE, scale));
    let card_w = anchor.w.clamp(px(MIN_W, scale), px(MAX_W, scale));
    let card_x = keep_inside(
        anchor.center_x() - card_w / 2,
        card_w,
        monitor.x + edge,
        monitor.right() - edge,
    );
    let card_h = cap_height(window_h, monitor) - 2 * margin;
    let gap = px(GAP, scale);
    let (top, bottom) = (monitor.y + edge, monitor.bottom() - edge);
    let x = card_x - margin;
    let w = card_w + 2 * margin;
    let room_above = anchor.y - gap - top;
    let room_below = bottom - (anchor.bottom() + gap);
    let (side, card_h) = if card_h <= room_above {
        (Side::Above, card_h)
    } else if card_h <= room_below {
        (Side::Below, card_h)
    } else if room_above.max(room_below) >= px(MIN_CARD_H, scale) {
        // Staying attached to the box beats covering it; the card scrolls inside the smaller height.
        if room_above >= room_below {
            (Side::Above, room_above)
        } else {
            (Side::Below, room_below)
        }
    } else {
        // A tall box on a short screen: the card has to cover part of it, so it points at nothing.
        let card_y = keep_inside(anchor.bottom() + gap, card_h, top, bottom);
        return Placement {
            x,
            y: card_y - margin,
            w,
            h: card_h + 2 * margin,
            side: Side::Free,
            pointer_x: None,
        };
    };
    let h = card_h + 2 * margin;
    let card_y = match side {
        Side::Above => anchor.y - gap - card_h,
        _ => anchor.bottom() + gap,
    };
    let inset = px(POINTER_INSET, scale) + margin;
    let pointer_x = (anchor.center_x() - x).clamp(inset, w - inset);
    Placement {
        x,
        y: card_y - margin,
        w,
        h,
        side,
        pointer_x: Some(pointer_x),
    }
}

fn near_cursor(cursor: Point, monitor: Rect, window_h: i32, scale: f64) -> Placement {
    let w = px(FREE_W, scale) + 2 * px(MARGIN, scale);
    let h = cap_height(window_h, monitor);
    let offset = px(CURSOR_OFFSET, scale);
    let x = keep_inside(cursor.x + offset, w, monitor.x, monitor.right());
    let y = keep_inside(cursor.y + offset, h, monitor.y, monitor.bottom());
    Placement {
        x,
        y,
        w,
        h,
        side: Side::Free,
        pointer_x: None,
    }
}

fn docked(window: Option<Rect>, monitor: Rect, window_h: i32, scale: f64) -> Placement {
    let h = cap_height(window_h, monitor);
    let (x, w, bottom) = match window {
        Some(win) => (win.x, win.w.max(px(DOCK_MIN_W, scale)), win.bottom()),
        None => {
            let w = px(MAX_W, scale);
            (
                monitor.x + (monitor.w - w) / 2,
                w,
                monitor.y + monitor.h * 2 / 3 + h / 2,
            )
        }
    };
    let w = w.min(monitor.w);
    let x = keep_inside(x, w, monitor.x, monitor.right());
    let y = keep_inside(bottom - h, h, monitor.y, monitor.bottom());
    Placement {
        x,
        y,
        w,
        h,
        side: Side::Docked,
        pointer_x: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::capture::Target;

    const MON: Rect = Rect {
        x: 0,
        y: 0,
        w: 1920,
        h: 1040,
    };
    const CURSOR: Point = Point { x: 500, y: 500 };

    fn text_box(rect: Rect) -> Anchor {
        Anchor::TextBox {
            rect,
            cursor: CURSOR,
            monitor: MON,
        }
    }

    #[test]
    fn box_at_bottom_opens_above() {
        let p = layout(
            &text_box(Rect {
                x: 400,
                y: 900,
                w: 800,
                h: 90,
            }),
            300,
            1.0,
        );
        assert_eq!(p.side, Side::Above);
        assert_eq!(p.w, 720 + 48);
        assert_eq!(p.y + p.h - 24, 900 - 10);
    }

    #[test]
    fn box_near_top_opens_below() {
        let p = layout(
            &text_box(Rect {
                x: 400,
                y: 40,
                w: 600,
                h: 60,
            }),
            300,
            1.0,
        );
        assert_eq!(p.side, Side::Below);
        assert_eq!(p.y + 24, 110);
    }

    #[test]
    fn card_stays_inside_monitor() {
        let p = layout(
            &text_box(Rect {
                x: 1800,
                y: 900,
                w: 100,
                h: 40,
            }),
            300,
            1.0,
        );
        assert!(p.x + p.w - 24 <= 1920 - 8, "{p:?}");
        let ptr = p.pointer_x.expect("pointer");
        assert!(ptr >= 48 && ptr <= p.w - 48, "{p:?}");
    }

    #[test]
    fn implausible_box_falls_back_to_the_cursor_monitor() {
        let right = Rect { x: 1920, y: 0, w: 1920, h: 1040 };
        let pane = Rect { x: 0, y: 0, w: 1920, h: 1040 };
        let cursor = Point { x: 2500, y: 400 };
        assert_eq!(box_or_cursor(pane, MON, cursor, right), Anchor::Cursor { point: cursor, monitor: right });
    }

    #[test]
    fn plausible_box_stays_the_anchor() {
        let rect = Rect { x: 400, y: 700, w: 800, h: 150 };
        assert_eq!(box_or_cursor(rect, MON, CURSOR, MON), Anchor::TextBox { rect, cursor: CURSOR, monitor: MON });
    }

    #[test]
    fn window_above_the_box_stops_clicks_at_the_box_edge() {
        let rect = Rect { x: 400, y: 700, w: 800, h: 150 };
        let p = layout(&text_box(rect), 300, 1.0);
        assert_eq!(p.side, Side::Above);
        assert!(p.y + p.h > rect.y, "the margin overlaps the box: {p:?}");
        assert_eq!(hit_area(&p, &text_box(rect)), Some(Rect { x: 0, y: 0, w: p.w, h: rect.y - p.y }));
    }

    #[test]
    fn window_below_the_box_starts_clicks_at_the_box_edge() {
        let rect = Rect { x: 400, y: 100, w: 800, h: 150 };
        let p = layout(&text_box(rect), 300, 1.0);
        assert_eq!(p.side, Side::Below);
        let top = rect.bottom() - p.y;
        assert_eq!(hit_area(&p, &text_box(rect)), Some(Rect { x: 0, y: top, w: p.w, h: p.h - top }));
    }

    #[test]
    fn free_and_docked_windows_take_clicks_everywhere() {
        let p = layout(&Anchor::Cursor { point: CURSOR, monitor: MON }, 300, 1.0);
        assert_eq!(hit_area(&p, &Anchor::Cursor { point: CURSOR, monitor: MON }), None);
    }

    #[test]
    fn a_move_counts_as_the_users_only_when_it_is_where_the_window_is() {
        let placed = Point { x: 100, y: 200 };
        assert!(is_user_move(Point { x: 300, y: 250 }, Point { x: 300, y: 250 }, Some(placed)));
        assert!(!is_user_move(placed, placed, Some(placed)));
        assert!(!is_user_move(Point { x: 90, y: 190 }, placed, Some(placed)));
    }

    #[test]
    fn a_dragged_card_keeps_its_place_and_points_at_nothing() {
        let p = layout(&text_box(Rect { x: 400, y: 700, w: 800, h: 150 }), 300, 1.0);
        let moved = moved_by_user(&p, 400, Point { x: 50, y: 60 }, MON);
        assert_eq!((moved.x, moved.y, moved.w, moved.h), (50, 60, p.w, 400));
        assert_eq!((moved.side, moved.pointer_x), (Side::Free, None));
    }

    #[test]
    fn a_dragged_card_stays_on_its_monitor() {
        let p = layout(&Anchor::Cursor { point: CURSOR, monitor: MON }, 300, 1.0);
        let moved = moved_by_user(&p, 600, Point { x: 1800, y: 900 }, MON);
        assert_eq!((moved.x + moved.w, moved.y + moved.h), (MON.right(), MON.bottom()));
    }

    #[test]
    fn a_dragged_terminal_panel_stays_docked_in_look() {
        let p = layout(&Anchor::Dock { window: None, monitor: MON }, 300, 1.0);
        assert_eq!(moved_by_user(&p, 300, Point { x: 10, y: 10 }, MON).side, Side::Docked);
    }

    #[test]
    fn card_shrinks_into_the_roomier_side() {
        let p = layout(&text_box(Rect { x: 400, y: 540, w: 800, h: 150 }), 700, 1.0);
        assert_eq!(p.side, Side::Above);
        assert_eq!(p.y + p.h - MARGIN, 540 - GAP);
        assert_eq!(p.y + MARGIN, MON.y + EDGE);
        assert!(p.pointer_x.is_some());
    }

    #[test]
    fn card_shrinks_below_when_below_has_more_room() {
        let p = layout(&text_box(Rect { x: 400, y: 200, w: 800, h: 150 }), 900, 1.0);
        assert_eq!(p.side, Side::Below);
        assert_eq!(p.y + MARGIN, 350 + GAP);
        assert_eq!(p.y + p.h - MARGIN, MON.bottom() - EDGE);
    }

    #[test]
    fn card_that_fits_neither_side_stays_on_screen() {
        let p = layout(&text_box(Rect { x: 400, y: 200, w: 800, h: 700 }), 700, 1.0);
        let (card_top, card_bottom) = (p.y + MARGIN, p.y + p.h - MARGIN);
        assert!(card_top >= MON.y + EDGE && card_bottom <= MON.bottom() - EDGE, "{p:?}");
        assert_eq!(p.side, Side::Free);
        assert_eq!(p.pointer_x, None);
    }

    #[test]
    fn card_goes_below_only_when_it_fits_there() {
        let p = layout(&text_box(Rect { x: 400, y: 300, w: 800, h: 100 }), 500, 1.0);
        assert_eq!(p.side, Side::Below);
        assert!(p.y + p.h <= MON.bottom(), "{p:?}");
    }

    #[test]
    fn whole_window_anchor_falls_back_to_cursor() {
        let p = layout(
            &text_box(Rect {
                x: 0,
                y: 0,
                w: 1900,
                h: 1000,
            }),
            300,
            1.0,
        );
        assert_eq!(p.side, Side::Free);
        assert_eq!(p.pointer_x, None);
        assert_eq!(p.x, 512);
    }

    #[test]
    fn zero_anchor_falls_back_to_cursor() {
        let p = layout(
            &text_box(Rect {
                x: 0,
                y: 0,
                w: 0,
                h: 0,
            }),
            300,
            1.0,
        );
        assert_eq!(p.side, Side::Free);
    }

    #[test]
    fn narrow_and_wide_boxes_clamp_width() {
        let narrow = layout(
            &text_box(Rect {
                x: 800,
                y: 900,
                w: 200,
                h: 40,
            }),
            300,
            1.0,
        );
        assert_eq!(narrow.w, 440 + 48);
        let wide = layout(
            &text_box(Rect {
                x: 100,
                y: 900,
                w: 1600,
                h: 40,
            }),
            300,
            1.0,
        );
        assert_eq!(wide.w, 720 + 48);
    }

    #[test]
    fn tall_content_is_capped() {
        let p = layout(
            &text_box(Rect {
                x: 400,
                y: 900,
                w: 800,
                h: 90,
            }),
            2000,
            1.0,
        );
        assert_eq!(p.h, 728);
    }

    #[test]
    fn place_on_left_monitor_at_150_percent() {
        let monitor = Rect {
            x: -2560,
            y: 0,
            w: 2560,
            h: 1400,
        };
        let anchor = Anchor::TextBox {
            rect: Rect {
                x: -2000,
                y: 1200,
                w: 1000,
                h: 120,
            },
            cursor: Point { x: -1500, y: 1250 },
            monitor,
        };
        let p = layout(&anchor, 450, 1.5);
        assert_eq!(p.w, 1000 + 72);
        assert!(p.x >= -2560 && p.x + p.w <= 0, "{p:?}");
        assert_eq!(p.side, Side::Above);
    }

    #[test]
    fn dock_fills_terminal_bottom() {
        let anchor = Anchor::Dock {
            window: Some(Rect {
                x: 100,
                y: 100,
                w: 1200,
                h: 700,
            }),
            monitor: MON,
        };
        let p = layout(&anchor, 260, 1.0);
        assert_eq!((p.x, p.w, p.y + p.h), (100, 1200, 800));
        assert_eq!(p.side, Side::Docked);
        assert_eq!(p.pointer_x, None);
    }

    #[test]
    fn dock_without_window_centres_lower_third() {
        let p = layout(
            &Anchor::Dock {
                window: None,
                monitor: MON,
            },
            260,
            1.0,
        );
        assert_eq!(p.w, 720);
        assert_eq!(p.x, (1920 - 720) / 2);
    }

    #[test]
    fn theme_for_targets() {
        let window = |exe: &str| Target::Window {
            hwnd: 1,
            exe: exe.into(),
            title: "t".into(),
        };
        assert_eq!(theme_for(&Target::File("p.md".into())), Theme::Terminal);
        assert_eq!(theme_for(&window("WindowsTerminal.exe")), Theme::Terminal);
        assert_eq!(theme_for(&window("Claude.exe")), Theme::Light);
        assert_eq!(theme_for(&window("chrome.exe")), Theme::Light);
    }
}
