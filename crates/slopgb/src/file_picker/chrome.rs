// SPDX-License-Identifier: MIT
// Copyright (C) 2026 Richard Moch

//! The picker's bands around the panes: title with the menu buttons,
//! navigation (buttons plus the breadcrumbs or the editable path), the save
//! name, the footer (status, filter, accept + cancel), the key hints, and the
//! card an open prompt shows over the panes. Each draws its band and
//! registers its click targets.

use slopfp::{Crumb, Focus, Key, Mode, PromptView, View};

use super::layout::{BAR_H, Layout, fit, fit_tail, wrap};
use super::menu::Menu;
use super::{Hit, Hits};
use crate::ui::Theme;
use crate::ui::canvas::{Canvas, Rect};
use crate::ui::text::{draw_text, line_height, measure};

/// Horizontal padding inside a button / text box.
const BTN_PAD: i32 = 8;
/// Room for the arrow between two breadcrumbs.
const SEP: &str = "   ";
/// An icon button's width.
const ICON_W: i32 = 23;
/// The prompt card's widest size, padding, and most question lines.
const CARD_W: i32 = 460;
const CARD_PAD: i32 = 12;
const CARD_LINES: i32 = 5;

/// Which way a small arrow points.
#[derive(Clone, Copy)]
pub(super) enum Arrow {
    Left,
    Right,
    Up,
    Down,
}

/// A 4 px deep solid arrow centred on `(cx, cy)`.
pub(super) fn arrow(c: &mut Canvas, cx: i32, cy: i32, dir: Arrow, color: u32) {
    for i in 0..4 {
        let len = 2 * i + 1;
        match dir {
            Arrow::Left => c.vline(cx - 2 + i, cy - i, len, color),
            Arrow::Right => c.vline(cx + 2 - i, cy - i, len, color),
            Arrow::Up => c.hline(cx - i, cy - 2 + i, len, color),
            Arrow::Down => c.hline(cx - i, cy + 2 - i, len, color),
        }
    }
}

/// One clickable button; the `primary` one is filled with the selection
/// colour.
struct Button {
    label: &'static str,
    hit: Hit,
    primary: bool,
}

impl Button {
    fn new(label: &'static str, hit: Hit) -> Self {
        Self {
            label,
            hit,
            primary: false,
        }
    }

    fn primary(label: &'static str, hit: Hit) -> Self {
        Self {
            primary: true,
            ..Self::new(label, hit)
        }
    }
}

fn button_w(label: &str) -> i32 {
    measure(label) + 2 * BTN_PAD
}

/// Text y that centres one line in `r`.
pub(super) fn text_y(r: Rect) -> i32 {
    r.y + (r.h - line_height()) / 2
}

/// Draw `b` at `x` filling `band`'s height; returns its rect.
fn draw_button(c: &mut Canvas, x: i32, band: Rect, b: &Button, theme: &Theme) -> Rect {
    let r = Rect::new(x, band.y, button_w(b.label), band.h);
    let (fill, edge, fg) = if b.primary {
        (theme.selection_bg, theme.selection_bg, theme.selection_fg)
    } else {
        (theme.button_face, theme.border, theme.text)
    };
    c.fill_rect(r, fill);
    theme.frame(c, r, edge);
    draw_text(c, r.x + BTN_PAD, text_y(r), b.label, fg);
    r
}

/// Lay `buttons` left to right from `x`, stopping before one would pass
/// `limit`; each registers its hit. Returns the x after the last.
fn button_row(
    c: &mut Canvas,
    band: Rect,
    x: i32,
    limit: i32,
    buttons: &[Button],
    theme: &Theme,
    hits: &mut Hits,
) -> i32 {
    let mut x = x;
    for b in buttons {
        if x + button_w(b.label) > limit {
            break;
        }
        let r = draw_button(c, x, band, b, theme);
        hits.push((r, b.hit.clone()));
        x = r.right() + 3;
    }
    x
}

/// A recessed one-line text box; a focused one gets the accent frame and a
/// `_` cursor. Long text keeps its end visible.
fn text_box(c: &mut Canvas, r: Rect, text: &str, focused: bool, theme: &Theme) {
    c.fill_rect(r, theme.panel);
    theme.frame(c, r, if focused { theme.accent } else { theme.border });
    let shown = if focused {
        format!("{text}_")
    } else {
        text.to_string()
    };
    let shown = fit_tail(&shown, r.w - 12);
    draw_text(c, r.x + 6, text_y(r), &shown, theme.text);
}

/// The title, and at the right the two menu buttons (lit while open).
/// Returns each menu button's rect, which its popup hangs from.
pub(super) fn title(
    c: &mut Canvas,
    band: Rect,
    v: &View,
    open: Option<Menu>,
    theme: &Theme,
    hits: &mut Hits,
) -> [(Menu, Rect); 2] {
    let width = |m: Menu| measure(m.label()) + 2 * BTN_PAD + 12;
    let view_w = width(Menu::View);
    let file_w = width(Menu::File);
    let view = Rect::new(band.right() - view_w, band.y, view_w, band.h);
    let file = Rect::new(view.x - 2 - file_w, band.y, file_w, band.h);
    let menus = [(Menu::File, file), (Menu::View, view)];
    for (m, r) in menus {
        if open == Some(m) {
            c.fill_rect(r, theme.button_face);
            theme.frame(c, r, theme.border);
        }
        let x = draw_text(c, r.x + BTN_PAD, text_y(r), m.label(), theme.text);
        arrow(c, x + 8, r.y + r.h / 2, Arrow::Down, theme.hilight);
        hits.push((r, Hit::Menu(m)));
    }
    let room = (file.x - 6 - band.x).max(0);
    draw_text(
        c,
        band.x + 2,
        text_y(band),
        &fit(&v.title, room),
        theme.text,
    );
    menus
}

/// Back / forward / up, then the breadcrumbs — or, while the path bar has
/// focus, the editable path. A click on the crumb area's blank part starts
/// editing the path.
pub(super) fn nav(c: &mut Canvas, band: Rect, v: &View, theme: &Theme, hits: &mut Hits) {
    let mut x = band.x;
    for (dir, key, on) in [
        (Arrow::Left, Key::HistoryBack, v.can_back),
        (Arrow::Right, Key::HistoryForward, v.can_forward),
        (Arrow::Up, Key::Parent, v.can_parent),
    ] {
        let r = Rect::new(x, band.y, ICON_W, band.h);
        let color = if on { theme.text } else { theme.disabled_text };
        arrow(c, r.x + r.w / 2, r.y + r.h / 2, dir, color);
        if on {
            hits.push((r, Hit::Tool(key)));
        }
        x = r.right();
    }
    let field = Rect::new(x + 4, band.y, (band.right() - x - 4).max(0), band.h);
    if v.path_focused {
        text_box(c, field, &v.path_bar, true, theme);
    } else {
        crumbs(c, field, &v.crumbs, theme, hits);
    }
    hits.push((field, Hit::Focus(Focus::PathBar)));
}

/// How many leading crumbs to drop so the rest fit in `avail` px (the
/// current folder always stays; a cut is shown as a leading `..`).
pub(super) fn crumbs_from(crumbs: &[Crumb], avail: i32) -> usize {
    let mut first = crumbs.len().saturating_sub(1);
    let mut total = crumbs.last().map_or(0, |c| measure(&c.label));
    while first > 0 {
        let add = measure(&crumbs[first - 1].label) + measure(SEP);
        let ellipsis = if first > 1 {
            measure("..") + measure(SEP)
        } else {
            0
        };
        if total + add + ellipsis > avail {
            break;
        }
        total += add;
        first -= 1;
    }
    first
}

/// The arrow between two breadcrumbs; returns the x after it.
fn crumb_sep(c: &mut Canvas, x: i32, r: Rect, theme: &Theme) -> i32 {
    let w = measure(SEP);
    arrow(c, x + w / 2, r.y + r.h / 2, Arrow::Right, theme.hilight);
    x + w
}

fn crumbs(c: &mut Canvas, r: Rect, crumbs: &[Crumb], theme: &Theme, hits: &mut Hits) {
    c.fill_rect(r, theme.panel);
    theme.frame(c, r, theme.border);
    let first = crumbs_from(crumbs, r.w - 12);
    let y = text_y(r);
    let mut x = r.x + 6;
    if first > 0 {
        x = draw_text(c, x, y, "..", theme.hilight);
        x = crumb_sep(c, x, r, theme);
    }
    for (i, crumb) in crumbs.iter().enumerate().skip(first) {
        if i > first {
            x = crumb_sep(c, x, r, theme);
        }
        let current = i + 1 == crumbs.len();
        let x0 = x;
        let label = fit(&crumb.label, r.right() - 6 - x);
        x = draw_text(
            c,
            x,
            y,
            &label,
            if current { theme.text } else { theme.accent },
        );
        if !current {
            hits.push((
                Rect::new(x0, r.y, x - x0, r.h),
                Hit::Crumb(crumb.path.clone()),
            ));
        }
    }
}

/// Save mode's name row; its label turns into the overwrite question.
pub(super) fn save_name(c: &mut Canvas, band: Rect, v: &View, theme: &Theme, hits: &mut Hits) {
    let Some(name) = &v.save_name else {
        return;
    };
    let (label, color) = if v.overwrite_pending {
        ("Overwrite? Enter again:", theme.breakpoint)
    } else {
        ("Save as", theme.text)
    };
    let x = draw_text(c, band.x + 2, text_y(band), label, color) + 8;
    let r = Rect::new(x, band.y, (band.right() - x).max(0), band.h);
    text_box(c, r, name, v.focus == Focus::SaveName, theme);
    hits.push((r, Hit::Focus(Focus::SaveName)));
}

/// The keys that apply right now, as `(key, label)`: the focused pane's, or
/// an open prompt's.
pub(super) fn hints(v: &View) -> &'static [(&'static str, &'static str)] {
    if let Some(p) = &v.prompt {
        return match (p.danger, p.input.is_some()) {
            (true, _) => &[
                ("type delete, Enter", "delete permanently"),
                ("Esc", "cancel"),
            ],
            (false, true) => &[("Enter", "ok"), ("Esc", "cancel")],
            (false, false) => &[("Enter", "yes"), ("Esc", "no")],
        };
    }
    match v.focus {
        Focus::Browse => &[
            ("Tab", "pane"),
            ("Bksp", "up"),
            ("Alt+Left/Right", "history"),
            ("F2", "rename"),
            ("Del", "delete"),
            ("^C/^X/^V", "clipboard"),
            ("^Shift+N", "folder"),
            ("^D", "bookmark"),
            ("^L", "path"),
            ("^H", "hidden"),
            ("^T", "tree"),
            ("F5", "reload"),
        ],
        Focus::Places => &[
            ("Enter", "open"),
            ("Del", "remove bookmark"),
            ("^D", "bookmark"),
            ("Tab", "pane"),
        ],
        Focus::Tree => &[
            ("Up/Down", "go"),
            ("Left/Right", "fold"),
            ("^T", "hide tree"),
            ("Tab", "pane"),
        ],
        Focus::PathBar => &[("Enter", "go"), ("Tab", "complete"), ("Esc", "back")],
        Focus::SaveName => &[("Enter", "save"), ("Tab", "pane"), ("Esc", "back")],
    }
}

/// The hint line. Hints that don't fit are left off whole, last first.
pub(super) fn hint(c: &mut Canvas, band: Rect, v: &View, theme: &Theme) {
    let mut x = band.x + 2;
    for (key, label) in hints(v) {
        if x + measure(key) + measure(" ") + measure(label) > band.right() {
            break;
        }
        x = draw_text(c, x, band.y, key, theme.text) + measure(" ");
        x = draw_text(c, x, band.y, label, theme.hilight) + measure("  ");
    }
}

/// Whether the filter (`side_w` wide, ending at `right`) fits beside a status
/// `text_w` wide starting at `x`, and the width the status may take.
pub(super) fn footer_split(x: i32, right: i32, text_w: i32, side_w: i32) -> (bool, i32) {
    let beside = right - side_w - 16 - x;
    if side_w > 0 && beside >= text_w {
        (true, beside)
    } else {
        (false, (right - x).max(0))
    }
}

/// The status, then the file filter (click it to switch to all files and
/// back), then the accept button and Cancel. The filter gives way to the
/// status when both don't fit.
pub(super) fn footer(
    c: &mut Canvas,
    band: Rect,
    v: &View,
    mode: Mode,
    theme: &Theme,
    hits: &mut Hits,
) {
    let accept = match mode {
        Mode::Open => "Open",
        Mode::Save => "Save",
        Mode::Directory => "Select this folder",
    };
    let buttons = [
        Button::primary(accept, Hit::Accept),
        Button::new("Cancel", Hit::Close),
    ];
    let first = band.right() - button_w(accept) - button_w("Cancel") - 3;
    button_row(c, band, first, band.right() + 1, &buttons, theme, hits);
    let right = first - 12;
    let (text, alarm) = if v.prompt.is_some() {
        ("", false)
    } else {
        status_line(v)
    };
    let y = text_y(band);
    let side = if v.filters.is_empty() {
        String::new()
    } else if v.all_files {
        "All files".to_string()
    } else {
        let exts: Vec<String> = v.filters.iter().map(|e| format!("*.{e}")).collect();
        exts.join(" ")
    };
    let x = band.x + 2;
    let side_x = right - measure(&side);
    let (show_side, room) = footer_split(x, right, measure(text), measure(&side));
    if show_side {
        draw_text(c, side_x, y, &side, theme.hilight);
        let r = Rect::new(side_x - 4, band.y, right - side_x + 8, band.h);
        hits.push((r, Hit::Tool(Key::ToggleAllFiles)));
    }
    let color = if alarm { theme.breakpoint } else { theme.text };
    draw_text(c, x, y, &fit(text, room), color);
}

/// An open prompt as a card over the panes: its question, the answer box
/// (name prompts and the permanent delete), and its buttons. In a tiny window
/// the question loses lines and the card moves up, so the buttons stay in
/// the panel.
pub(super) fn prompt(
    c: &mut Canvas,
    lay: &Layout,
    v: &View,
    p: &PromptView,
    theme: &Theme,
    hits: &mut Hits,
) {
    let (text, alarm) = status_line(v);
    let (panel, top) = (lay.panel, lay.nav.bottom());
    let w = CARD_W.min(lay.nav.w);
    let inner_w = (w - 2 * CARD_PAD).max(0);
    let input_h = if p.input.is_some() { BAR_H + 8 } else { 0 };
    let line_h = line_height() + 2;
    let fixed = 2 * CARD_PAD + 8 + input_h + BAR_H;
    let max_lines = ((panel.h - fixed) / line_h).clamp(1, CARD_LINES);
    let lines = wrap(text, inner_w, max_lines as usize);
    let h = fixed + lines.len() as i32 * line_h;
    let y = top + ((panel.bottom() - top - h) / 3).max(0);
    let card = Rect::new(
        lay.nav.x + (lay.nav.w - w) / 2,
        y.min(panel.bottom() - h),
        w,
        h,
    );
    c.fill_rect(card, theme.bg);
    theme.frame(
        c,
        card,
        if p.danger {
            theme.breakpoint
        } else {
            theme.accent
        },
    );
    let x = card.x + CARD_PAD;
    let mut y = card.y + CARD_PAD;
    let color = if alarm { theme.breakpoint } else { theme.text };
    for line in &lines {
        draw_text(c, x, y, line, color);
        y += line_h;
    }
    y += 8;
    if let Some(input) = &p.input {
        text_box(c, Rect::new(x, y, inner_w, BAR_H), input, true, theme);
        y += input_h;
    }
    let band = Rect::new(x, y, inner_w, BAR_H);
    prompt_buttons(c, band, p, theme, hits);
}

/// OK / Cancel for a name, Yes / No for a confirmation, or the permanent
/// delete's button and Cancel.
fn prompt_buttons(c: &mut Canvas, band: Rect, p: &PromptView, theme: &Theme, hits: &mut Hits) {
    if p.danger {
        // The irreversible answer is Enter with the word typed into the
        // box, and its button sits at the far left, away from where the
        // trash prompt's Yes was. Cancel is always drawn; Delete only where
        // it fits clear of Cancel (on a narrow card Enter is the way to
        // confirm).
        let delete = Button::new("Delete permanently", Hit::Prompt(Key::Enter));
        let cancel = Button::new("Cancel", Hit::Prompt(Key::Cancel));
        let cancel_x = band.right() - button_w("Cancel");
        button_row(c, band, cancel_x, band.right() + 1, &[cancel], theme, hits);
        button_row(c, band, band.x, cancel_x - 6, &[delete], theme, hits);
        return;
    }
    let (yes, no) = if p.input.is_some() {
        ("OK", "Cancel")
    } else {
        ("Yes", "No")
    };
    let buttons = [
        Button::primary(yes, Hit::Prompt(Key::Enter)),
        Button::new(no, Hit::Prompt(Key::Cancel)),
    ];
    let right = band.right() - button_w(yes) - button_w(no) - 3;
    button_row(c, band, right, band.right() + 1, &buttons, theme, hits);
}

/// The status text and whether it is red: an open prompt's question (red
/// when irreversible), else the picker's status (red for an error). A
/// prompt's refused answer ("enter a name") is an error while the prompt
/// stays open, so it shows until the next key.
pub(super) fn status_line(v: &View) -> (&str, bool) {
    match &v.prompt {
        Some(p) if !v.error => (&p.message, p.danger),
        _ => (&v.status, v.error),
    }
}
