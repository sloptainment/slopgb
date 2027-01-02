// SPDX-License-Identifier: MIT
// Copyright (C) 2026 Richard Moch

//! Pure geometry for the file picker: where each band and pane sits for a
//! window size, which side panes fit, how the listing's columns share its
//! width, and text fitting. No drawing — unit-tested directly.

use crate::ui::canvas::Rect;
use crate::ui::font::GLYPH_W;
use crate::ui::text::{line_height, measure};

/// Gap between the panel and the window edge.
const MARGIN: i32 = 8;
/// Upper size bound so a fullscreen window doesn't stretch rows edge to edge.
const MAX_W: i32 = 1100;
const MAX_H: i32 = 820;
/// Padding inside the panel, and between panes.
pub(super) const PAD: i32 = 8;
const GAP: i32 = 8;
/// Band height: a line plus room for a button frame.
pub(super) const BAR_H: i32 = 21;
const GW: i32 = GLYPH_W as i32;
/// Places column width (18 characters), tree column (24), and the narrowest
/// listing that still shows a useful name column (36).
const PLACES_W: i32 = 18 * GW + 8;
const TREE_W: i32 = 24 * GW + 8;
const LIST_MIN_W: i32 = 36 * GW;
/// The listing's size and date column widths.
const SIZE_W: i32 = 10 * GW;
const DATE_W: i32 = 10 * GW;
const COL_GAP: i32 = 2 * GW;
/// The name column never shrinks below this before a column is dropped.
const NAME_MIN_W: i32 = 16 * GW;

/// Where everything goes for one frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Layout {
    pub(super) panel: Rect,
    /// The purpose's title, with the File / View menu buttons at the right.
    pub(super) title: Rect,
    /// Back / forward / up + the breadcrumbs or path field.
    pub(super) nav: Rect,
    pub(super) places: Option<Rect>,
    pub(super) tree: Option<Rect>,
    /// The listing, its column-header row included.
    pub(super) list: Rect,
    /// The save name's row (Save mode only).
    pub(super) name: Option<Rect>,
    /// Status, file filter, accept + cancel.
    pub(super) footer: Rect,
    /// The keys that apply right now.
    pub(super) hint: Rect,
}

/// The layout for a `window_w` x `window_h` surface. The panel fills the
/// window up to a cap; the tree column is dropped first, then the places
/// column, when the listing would get narrower than its minimum. `save` adds
/// the name row above the footer.
pub(super) fn layout(window_w: i32, window_h: i32, tree_on: bool, save: bool) -> Layout {
    let w = (window_w - 2 * MARGIN).clamp(0, MAX_W);
    let h = (window_h - 2 * MARGIN).clamp(0, MAX_H);
    let panel = Rect::new((window_w - w) / 2, (window_h - h) / 2, w, h);
    let x = panel.x + PAD;
    let inner_w = (w - 2 * PAD).max(0);
    let title = Rect::new(x, panel.y + PAD - 2, inner_w, BAR_H);
    let nav = Rect::new(x, title.bottom() + 4, inner_w, BAR_H);
    let hint = Rect::new(
        x,
        panel.bottom() - 6 - line_height(),
        inner_w,
        line_height(),
    );
    let footer = Rect::new(x, hint.y - 6 - BAR_H, inner_w, BAR_H);
    let name = save.then(|| Rect::new(x, footer.y - 6 - BAR_H, inner_w, BAR_H));
    let body_y = nav.bottom() + PAD;
    let body_end = name.unwrap_or(footer).y - PAD;
    let body = Rect::new(x, body_y, inner_w, (body_end - body_y).max(0));

    let show_places = inner_w >= LIST_MIN_W + PLACES_W + GAP;
    let show_tree = tree_on && show_places && inner_w >= LIST_MIN_W + PLACES_W + TREE_W + 2 * GAP;
    let mut cx = body.x;
    let mut column = |show: bool, w: i32| {
        show.then(|| {
            let r = Rect::new(cx, body.y, w, body.h);
            cx += w + GAP;
            r
        })
    };
    let places = column(show_places, PLACES_W);
    let tree = column(show_tree, TREE_W);
    let list = Rect::new(cx, body.y, body.right() - cx, body.h);
    Layout {
        panel,
        title,
        nav,
        places,
        tree,
        list,
        name,
        footer,
        hint,
    }
}

/// A framed pane's text area (inside its 1px frame).
pub(super) fn inner(r: Rect) -> Rect {
    Rect::new(r.x + 1, r.y + 1, (r.w - 2).max(0), (r.h - 2).max(0))
}

/// Height of a pane or menu row: a text line with air around it.
pub(super) const fn row_h() -> i32 {
    line_height() + 4
}

/// Height of the listing's column-header row.
pub(super) fn header_h() -> i32 {
    row_h() + 2
}

/// Whole text rows a side pane shows.
pub(super) fn pane_rows(r: Rect) -> usize {
    (inner(r).h / row_h()).max(0) as usize
}

/// Whole rows the listing shows below its header.
pub(super) fn list_rows(r: Rect) -> usize {
    ((inner(r).h - header_h()) / row_h()).max(0) as usize
}

/// The listing's column widths `(name, size, date)` for a text area `w` wide:
/// the date column goes first, then the size column, when the name column
/// would drop below its minimum. A dropped column is 0 wide.
pub(super) fn columns(w: i32) -> (i32, i32, i32) {
    let name = |cols: i32| w - cols;
    if name(SIZE_W + DATE_W + 2 * COL_GAP) >= NAME_MIN_W {
        (name(SIZE_W + DATE_W + 2 * COL_GAP), SIZE_W, DATE_W)
    } else if name(SIZE_W + COL_GAP) >= NAME_MIN_W {
        (name(SIZE_W + COL_GAP), SIZE_W, 0)
    } else {
        (w.max(0), 0, 0)
    }
}

/// `text` cut to fit `w` pixels, with a trailing `~` when cut.
pub(super) fn fit(text: &str, w: i32) -> String {
    if measure(text) <= w {
        return text.to_string();
    }
    let keep = (w / GW - 1).max(0) as usize;
    let mut s: String = text.chars().take(keep).collect();
    s.push('~');
    s
}

/// `text` cut from the front to fit `w` pixels (the end of a long path is
/// the part that matters), with a leading `~` when cut.
pub(super) fn fit_tail(text: &str, w: i32) -> String {
    if measure(text) <= w {
        return text.to_string();
    }
    let keep = (w / GW - 1).max(0) as usize;
    let skip = text.chars().count().saturating_sub(keep);
    let mut s = String::from("~");
    s.extend(text.chars().skip(skip));
    s
}

/// `text` broken into lines of at most `w` pixels, at spaces where possible
/// (a longer word, such as a file name, is cut mid-word). At most `max`
/// lines; a cut is marked with a trailing `~`.
pub(super) fn wrap(text: &str, w: i32, max: usize) -> Vec<String> {
    let cols = (w / GW).max(1) as usize;
    let mut rest: Vec<char> = text.chars().collect();
    let mut lines = Vec::new();
    while rest.len() > cols && lines.len() + 1 < max {
        let cut = rest[..=cols]
            .iter()
            .rposition(|ch| *ch == ' ')
            .filter(|i| *i > 0);
        let tail = rest.split_off(cut.map_or(cols, |i| i + 1));
        lines.push(rest.iter().collect::<String>().trim_end().to_string());
        rest = tail;
    }
    lines.push(fit(&rest.iter().collect::<String>(), w));
    lines
}
