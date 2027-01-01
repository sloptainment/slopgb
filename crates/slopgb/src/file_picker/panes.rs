// SPDX-License-Identifier: MIT
// Copyright (C) 2026 Richard Moch

//! The three panes: places, the directory tree, and the listing with its
//! sortable column headers. The listing is a framed, recessed box; the side
//! panes sit flat on the panel and get an accent frame while focused. The
//! focused pane paints its highlighted row in the selection colours (an
//! unfocused pane's highlight is a muted bar).

use slopfp::{Pane, PlaceRow, SortDir, SortKey, TreeRow, View};

use super::chrome::{Arrow, arrow};
use super::layout::{columns, fit, header_h, inner, row_h};
use super::{Hit, Hits};
use crate::ui::Theme;
use crate::ui::canvas::{Canvas, Rect};
use crate::ui::font::GLYPH_W;
use crate::ui::text::{draw_text, measure};

const GW: i32 = GLYPH_W as i32;

/// Gap between a pane's edge and its text.
const INSET: i32 = 6;
/// Gap between a row's top and its text.
const TEXT_DY: i32 = 2;

/// A side pane's text area, framed only while focused.
fn side(c: &mut Canvas, r: Rect, focused: bool, theme: &Theme) -> Rect {
    if focused {
        theme.frame(c, r, theme.accent);
    }
    inner(r)
}

/// Paint row `r` as highlighted; returns the text colour to draw over it.
fn highlight(c: &mut Canvas, r: Rect, focused: bool, theme: &Theme) -> u32 {
    if focused {
        c.fill_rect(r, theme.selection_bg);
        theme.selection_fg
    } else {
        c.fill_rect(r, theme.border);
        theme.text
    }
}

/// Row `i`'s rect inside text area `area`, starting `top` px down.
fn row_rect(area: Rect, top: i32, i: usize) -> Rect {
    Rect::new(area.x, area.y + top + i as i32 * row_h(), area.w, row_h())
}

pub(super) fn places(
    c: &mut Canvas,
    r: Rect,
    pane: &Pane<PlaceRow>,
    focused: bool,
    theme: &Theme,
    hits: &mut Hits,
) {
    let area = side(c, r, focused, theme);
    let saved = c.push_clip(area);
    for (i, row) in pane.rows.iter().enumerate() {
        let rr = row_rect(area, 0, i);
        if row.header {
            let label = fit(&row.label, rr.w - 2 * INSET);
            draw_text(c, rr.x + INSET, rr.y + TEXT_DY, &label, theme.hilight);
            continue;
        }
        let fg = if pane.highlight == Some(i) {
            highlight(c, rr, focused, theme)
        } else {
            theme.text
        };
        let label = fit(&row.label, rr.w - 2 * INSET - GW);
        draw_text(c, rr.x + INSET + GW, rr.y + TEXT_DY, &label, fg);
        hits.push((rr, Hit::Place(pane.offset + i)));
    }
    c.set_clip(saved);
    hits.push((r, Hit::Focus(slopfp::Focus::Places)));
}

/// A tree row's indent: two characters per level below the shallowest row
/// in view (so a deep window keeps its nesting visible), capped so the label
/// stays in view.
pub(super) fn indent(depth: usize, base: usize, area_w: i32) -> i32 {
    (depth.saturating_sub(base) as i32 * 2 * GW).min(area_w * 2 / 3)
}

pub(super) fn tree(
    c: &mut Canvas,
    r: Rect,
    pane: &Pane<TreeRow>,
    focused: bool,
    theme: &Theme,
    hits: &mut Hits,
) {
    let area = side(c, r, focused, theme);
    let saved = c.push_clip(area);
    let base = pane.rows.iter().map(|r| r.depth).min().unwrap_or(0);
    for (i, row) in pane.rows.iter().enumerate() {
        let rr = row_rect(area, 0, i);
        let x = rr.x + 2 + indent(row.depth, base, rr.w);
        let (fg, dim) = if pane.highlight == Some(i) {
            let fg = highlight(c, rr, focused, theme);
            (fg, fg)
        } else {
            (theme.text, theme.hilight)
        };
        if let Some(open) = row.expanded {
            let dir = if open { Arrow::Down } else { Arrow::Right };
            arrow(c, x + 3, rr.y + rr.h / 2, dir, dim);
        }
        let label = fit(&row.label, rr.right() - x - 2 * GW);
        draw_text(c, x + 2 * GW, rr.y + TEXT_DY, &label, fg);
        if row.expanded.is_some() {
            let toggle = Rect::new(x - 2, rr.y, 2 * GW, rr.h);
            hits.push((toggle, Hit::TreeToggle(pane.offset + i)));
        }
        hits.push((rr, Hit::Tree(pane.offset + i)));
    }
    c.set_clip(saved);
    hits.push((r, Hit::Focus(slopfp::Focus::Tree)));
}

/// Draw one column header, `right`-aligned over a column of numbers, with an
/// arrow beside the sort column's label.
fn header(c: &mut Canvas, r: Rect, name: &str, key: SortKey, right: bool, v: &View, theme: &Theme) {
    let active = v.sort_key == key;
    let w = measure(name);
    let x = if right { r.right() - w } else { r.x };
    let color = if active { theme.text } else { theme.hilight };
    draw_text(c, x, r.y + 3, name, color);
    if active {
        let dir = match v.sort_dir {
            SortDir::Asc => Arrow::Up,
            SortDir::Desc => Arrow::Down,
        };
        let ax = if right { x - 9 } else { x + w + 9 };
        arrow(c, ax, r.y + r.h / 2, dir, theme.hilight);
    }
}

pub(super) fn list(
    c: &mut Canvas,
    r: Rect,
    v: &View,
    focused: bool,
    theme: &Theme,
    hits: &mut Hits,
) {
    c.fill_rect(r, theme.panel);
    theme.frame(c, r, theme.border);
    let area = inner(r);
    let saved = c.push_clip(area);
    let (name_w, size_w, date_w) = columns(area.w - 2 * INSET);
    let name_x = area.x + INSET;
    let size_x = name_x + name_w + if size_w > 0 { 2 * GW } else { 0 };
    let date_x = size_x + size_w + if date_w > 0 { 2 * GW } else { 0 };
    // Column headers: click to sort, again to reverse.
    let hh = header_h();
    c.hline(area.x, area.y + hh - 1, area.w, theme.border);
    for (x, w, name, key) in [
        (name_x, name_w, "Name", SortKey::Name),
        (size_x, size_w, "Size", SortKey::Size),
        (date_x, date_w, "Modified", SortKey::Mtime),
    ] {
        if w > 0 {
            let r = Rect::new(x, area.y, w, hh);
            header(c, r, name, key, key == SortKey::Size, v, theme);
            hits.push((Rect::new(x - GW, area.y, w + 2 * GW, hh), Hit::Sort(key)));
        }
    }
    for (i, row) in v.rows.iter().enumerate() {
        let rr = row_rect(area, hh, i);
        let (fg, dim) = if v.highlight == Some(i) {
            let fg = highlight(c, rr, focused, theme);
            (fg, fg)
        } else {
            (theme.text, theme.hilight)
        };
        let ty = rr.y + TEXT_DY;
        let name = if row.is_dir {
            format!("{}/", row.name)
        } else {
            row.name.clone()
        };
        draw_text(c, name_x, ty, &fit(&name, name_w), fg);
        if size_w > 0 {
            draw_text(c, size_x + size_w - measure(&row.size), ty, &row.size, dim);
        }
        if date_w > 0 {
            draw_text(c, date_x, ty, &row.mtime, dim);
        }
        hits.push((rr, Hit::Row(v.offset + i)));
    }
    if v.total == 0 {
        let empty = if v.all_files {
            "(empty)"
        } else {
            "(no matching files)"
        };
        draw_text(c, name_x, area.y + hh + TEXT_DY, empty, theme.disabled_text);
    }
    c.set_clip(saved);
    hits.push((r, Hit::Focus(slopfp::Focus::Browse)));
}
