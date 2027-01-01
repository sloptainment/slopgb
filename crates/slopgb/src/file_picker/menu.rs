// SPDX-License-Identifier: MIT
// Copyright (C) 2026 Richard Moch

//! The File and View menus: every file operation and view toggle with its
//! keyboard shortcut, in a popup hung from its title-band button. An entry
//! feeds the same [`Key`] the shortcut does.

use slopfp::{Key, View};

use super::layout::row_h;
use super::{Hit, Hits};
use crate::ui::Theme;
use crate::ui::canvas::{Canvas, Rect};
use crate::ui::text::{draw_text, measure};

/// Left column holding the on mark, right padding, label-to-shortcut gap.
const MARK_W: i32 = 20;
const PAD_R: i32 = 10;
const COL_GAP: i32 = 24;
/// Height of a separator, and the popup's top / bottom padding.
const SEP_H: i32 = 7;
const PAD_Y: i32 = 4;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Menu {
    File,
    View,
}

/// One menu row; `None` in a list of these is a separator.
struct Item {
    label: &'static str,
    shortcut: &'static str,
    key: Key,
    enabled: bool,
    on: bool,
}

fn item(label: &'static str, shortcut: &'static str, key: Key) -> Item {
    Item {
        label,
        shortcut,
        key,
        enabled: true,
        on: false,
    }
}

impl Item {
    fn enabled(self, enabled: bool) -> Option<Self> {
        Some(Self { enabled, ..self })
    }

    fn on(self, on: bool) -> Option<Self> {
        Some(Self { on, ..self })
    }
}

impl Menu {
    pub(super) fn label(self) -> &'static str {
        match self {
            Self::File => "File",
            Self::View => "View",
        }
    }

    fn items(self, v: &View, tree_on: bool) -> Vec<Option<Item>> {
        let any = v.total > 0;
        match self {
            Self::File => vec![
                item("New folder", "Ctrl+Shift+N", Key::NewFolder).enabled(true),
                item("Rename", "F2", Key::Rename).enabled(any),
                item("Delete", "Del", Key::Delete).enabled(any),
                None,
                item("Cut", "Ctrl+X", Key::Cut).enabled(any),
                item("Copy", "Ctrl+C", Key::Copy).enabled(any),
                item("Paste", "Ctrl+V", Key::Paste).enabled(v.can_paste),
                None,
                item("Bookmark this folder", "Ctrl+D", Key::Bookmark).on(v.bookmarked),
            ],
            Self::View => {
                let mut items = vec![
                    item("Folder tree", "Ctrl+T", Key::ToggleTree).on(tree_on),
                    item("Hidden files", "Ctrl+H", Key::ToggleHidden).on(v.show_hidden),
                ];
                if !v.filters.is_empty() {
                    let all = item("All file types", "Ctrl+A", Key::ToggleAllFiles);
                    items.push(all.on(v.all_files));
                }
                items.extend([
                    None,
                    item("Edit path", "Ctrl+L", Key::FocusPath).enabled(true),
                    item("Reload", "F5", Key::Refresh).enabled(true),
                ]);
                items
            }
        }
    }
}

/// Draw `menu` under its `button`, right-aligned to it and kept inside
/// `panel`, and register its entries. Entries past the panel's bottom (a
/// tiny window) are left out.
pub(super) fn popup(
    c: &mut Canvas,
    panel: Rect,
    button: Rect,
    menu: Menu,
    (v, tree_on): (&View, bool),
    theme: &Theme,
    hits: &mut Hits,
) {
    let items = menu.items(v, tree_on);
    let text_w = items
        .iter()
        .flatten()
        .map(|i| measure(i.label) + COL_GAP + measure(i.shortcut))
        .max()
        .unwrap_or(0);
    let w = MARK_W + text_w + PAD_R;
    let row = |i: &Option<Item>| if i.is_some() { row_h() } else { SEP_H };
    let h = items.iter().map(row).sum::<i32>() + 2 * PAD_Y;
    let x = (button.right() - w).max(panel.x + 2);
    let r = Rect::new(x, button.bottom() + 2, w, h);
    c.fill_rect(r, theme.panel);
    theme.frame(c, r, theme.scrollbar);
    let mut y = r.y + PAD_Y;
    for entry in &items {
        let rr = Rect::new(r.x + 1, y, r.w - 2, row(entry));
        y = rr.bottom();
        if y > panel.bottom() {
            break;
        }
        let Some(i) = entry else {
            c.hline(rr.x + 8, rr.y + SEP_H / 2, rr.w - 16, theme.border);
            continue;
        };
        let (fg, dim) = if i.enabled {
            (theme.text, theme.hilight)
        } else {
            (theme.disabled_text, theme.disabled_text)
        };
        if i.on {
            c.fill_rect(Rect::new(rr.x + 7, rr.y + rr.h / 2 - 2, 5, 5), theme.accent);
        }
        draw_text(c, rr.x + MARK_W, rr.y + 2, i.label, fg);
        let sx = rr.right() - PAD_R - measure(i.shortcut);
        draw_text(c, sx, rr.y + 2, i.shortcut, dim);
        if i.enabled {
            hits.push((rr, Hit::Tool(i.key)));
        }
    }
}
