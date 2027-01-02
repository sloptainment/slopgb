// SPDX-License-Identifier: MIT
// Copyright (C) 2026 Richard Moch

//! Separate Settings window for the Event Viewer (`Frame: Prev / Curr`,
//! `Show Reads`, `Mode 3 delays`, and the collapsible `Events to show`
//! checkbox tree).

use slopgb_core::EventKind;

use crate::ui::Theme;
use crate::ui::canvas::{Canvas, Rect};
use crate::ui::font::GLYPH_H;
use crate::ui::text::{draw_text, line_height, measure};
use crate::ui::widgets::{
    SCROLLBAR_W, checkbox, checkbox_rect, radio_group, radio_rects, scroll_content, vscrollbar,
};

use super::{EventFrameChoice, EventGroup, EventSettings, event_color};

/// Frame radio labels matching the reference Settings window.
const FRAME_OPTIONS: [&str; 2] = ["Prev", "Curr"];

/// Persistent UI state for the separate Event Viewer Settings window.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct EventSettingsState {
    pub settings: EventSettings,
    pub tree_scroll: usize,
}

impl EventSettingsState {
    /// Scroll the `Events to show` tree by `delta_rows`.
    pub fn scroll_tree(&mut self, delta_rows: i32, visible_rows: usize) {
        let total = tree_rows(&self.settings).len();
        let max_scroll = total.saturating_sub(visible_rows);
        if delta_rows < 0 {
            self.tree_scroll = self
                .tree_scroll
                .saturating_sub(delta_rows.unsigned_abs() as usize);
        } else {
            self.tree_scroll = self
                .tree_scroll
                .saturating_add(delta_rows as usize)
                .min(max_scroll);
        }
    }

    #[must_use]
    pub fn scroll_frac(&self, visible_rows: usize) -> (f32, f32) {
        let total = tree_rows(&self.settings).len();
        if total == 0 || total <= visible_rows {
            return (0.0, 1.0);
        }
        let max_scroll = (total - visible_rows) as f32;
        let clamped = (self.tree_scroll as f32).min(max_scroll);
        (clamped / max_scroll, visible_rows as f32 / total as f32)
    }

    pub fn set_scroll(&mut self, frac: f32, visible_rows: usize) {
        let total = tree_rows(&self.settings).len();
        let max_scroll = total.saturating_sub(visible_rows);
        let clamped = frac.clamp(0.0, 1.0);
        self.tree_scroll = ((clamped * max_scroll as f32).round() as usize).min(max_scroll);
    }
}

/// One flattened row inside the `Events to show` tree.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TreeRow {
    Group(EventGroup),
    Kind(EventKind),
}

/// Build the visible flattened rows of the `Events to show` tree based on each
/// group's expanded/collapsed state.
#[must_use]
pub fn tree_rows(settings: &EventSettings) -> Vec<TreeRow> {
    let mut rows = Vec::new();
    for group in EventGroup::ALL {
        rows.push(TreeRow::Group(group));
        let group_index = group as usize;
        if settings.expanded_groups[group_index] {
            for &kind in group.kinds() {
                rows.push(TreeRow::Kind(kind));
            }
        }
    }
    rows
}

/// Geometry of the Event Viewer Settings window.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SettingsLayout {
    pub frame_radios: Vec<Rect>,
    pub show_reads_box: Rect,
    pub mode3_delays_box: Rect,
    pub tree_frame: Rect,
    pub tree_body: Rect,
}

/// Compute layout rectangles for the Settings window inside `area`.
#[must_use]
pub fn layout(area: Rect) -> SettingsLayout {
    let row_h = line_height();
    let frame_label_w = measure("Frame: ");
    let frame_radios = radio_rects(area.x + 6 + frame_label_w, area.y + 8, &FRAME_OPTIONS);

    let show_reads_y = area.y + 8 + row_h + 6;
    let show_reads_box = checkbox_rect(area.x + 6, show_reads_y, "Show Reads");

    let mode3_delays_y = show_reads_y + row_h + 6;
    let mode3_delays_box = checkbox_rect(area.x + 6, mode3_delays_y, "Mode 3 delays");

    let tree_top = mode3_delays_y + row_h + 10;
    let tree_frame = Rect::new(
        area.x + 6,
        tree_top,
        (area.w - 12).max(0),
        (area.bottom() - tree_top - 6).max(0),
    );
    let tree_body = Rect::new(
        tree_frame.x + 2,
        tree_frame.y + row_h + 2,
        (tree_frame.w - 4).max(0),
        (tree_frame.h - row_h - 4).max(0),
    );

    SettingsLayout {
        frame_radios,
        show_reads_box,
        mode3_delays_box,
        tree_frame,
        tree_body,
    }
}

/// Number of tree rows visible inside `tree_body`.
#[must_use]
pub fn visible_tree_rows(tree_body: Rect) -> usize {
    let row_h = (line_height() + 2).max(1);
    (tree_body.h / row_h).max(0) as usize
}

/// Handle a left-click in the Settings window. Returns `true` if settings or
/// expansion state changed.
pub fn on_click(state: &mut EventSettingsState, area: Rect, px: i32, py: i32) -> bool {
    let layout_info = layout(area);

    for (index, radio_rect) in layout_info.frame_radios.iter().enumerate() {
        if radio_rect.contains(px, py) {
            let new_choice = if index == 0 {
                EventFrameChoice::Prev
            } else {
                EventFrameChoice::Curr
            };
            if state.settings.frame_choice != new_choice {
                state.settings.frame_choice = new_choice;
                return true;
            }
            return false;
        }
    }

    if layout_info.show_reads_box.contains(px, py) {
        state.settings.show_reads = !state.settings.show_reads;
        return true;
    }

    if layout_info.mode3_delays_box.contains(px, py) {
        state.settings.mode3_delays = !state.settings.mode3_delays;
        return true;
    }

    let content = scroll_content(layout_info.tree_body);
    if !content.contains(px, py) {
        return false;
    }

    let row_h = (line_height() + 2).max(1);
    let clicked_offset = ((py - content.y) / row_h).max(0) as usize;
    let rows = tree_rows(&state.settings);
    let visible = visible_tree_rows(layout_info.tree_body);
    let max_scroll = rows.len().saturating_sub(visible);
    let row_index = state.tree_scroll.min(max_scroll) + clicked_offset;

    let Some(&row) = rows.get(row_index) else {
        return false;
    };

    match row {
        TreeRow::Group(group) => {
            // Leftmost 16px toggles expand/collapse; clicking anywhere else on
            // the group row (including the right-aligned checkbox) toggles all
            // events in that group.
            if px < content.x + 16 {
                let group_index = group as usize;
                state.settings.expanded_groups[group_index] =
                    !state.settings.expanded_groups[group_index];
                let new_total = tree_rows(&state.settings).len();
                let new_max = new_total.saturating_sub(visible);
                if state.tree_scroll > new_max {
                    state.tree_scroll = new_max;
                }
            } else {
                state.settings.toggle_group(group);
            }
            true
        }
        TreeRow::Kind(kind) => {
            state.settings.toggle_kind(kind);
            true
        }
    }
}

/// Render the separate Event Viewer Settings window into `canvas`.
pub fn render_settings(canvas: &mut Canvas, area: Rect, theme: &Theme, state: &EventSettingsState) {
    let layout_info = layout(area);
    let row_h = line_height();

    draw_text(canvas, area.x + 6, area.y + 8, "Frame:", theme.text);
    let selected_frame = match state.settings.frame_choice {
        EventFrameChoice::Prev => 0,
        EventFrameChoice::Curr => 1,
    };
    let frame_label_w = measure("Frame: ");
    radio_group(
        canvas,
        area.x + 6 + frame_label_w,
        area.y + 8,
        &FRAME_OPTIONS,
        selected_frame,
        theme,
    );

    checkbox(
        canvas,
        layout_info.show_reads_box.x,
        layout_info.show_reads_box.y,
        state.settings.show_reads,
        "Show Reads",
        theme,
    );
    checkbox(
        canvas,
        layout_info.mode3_delays_box.x,
        layout_info.mode3_delays_box.y,
        state.settings.mode3_delays,
        "Mode 3 delays",
        theme,
    );

    // Group box for `Events to show`.
    canvas.fill_rect(layout_info.tree_frame, theme.panel);
    theme.frame(canvas, layout_info.tree_frame, theme.border);
    draw_text(
        canvas,
        layout_info.tree_frame.x + 6,
        layout_info.tree_frame.y + 2,
        "Events to show",
        theme.text,
    );
    canvas.hline(
        layout_info.tree_frame.x,
        layout_info.tree_frame.y + row_h + 1,
        layout_info.tree_frame.w,
        theme.border,
    );

    let rows = tree_rows(&state.settings);
    let visible = visible_tree_rows(layout_info.tree_body);
    let max_scroll = rows.len().saturating_sub(visible);
    let scroll_top = state.tree_scroll.min(max_scroll);
    let content = scroll_content(layout_info.tree_body);
    let item_h = (row_h + 2).max(1);
    let box_sz = (GLYPH_H as i32 - 2).max(6);
    let check_x = content.right() - box_sz - 4;

    let saved_clip = canvas.push_clip(content);
    for visible_index in 0..visible {
        let Some(&row) = rows.get(scroll_top + visible_index) else {
            break;
        };
        let y = content.y + visible_index as i32 * item_h;
        match row {
            TreeRow::Group(group) => {
                let expanded = state.settings.expanded_groups[group as usize];
                let marker = if expanded { "-" } else { "+" };
                draw_text(canvas, content.x + 4, y + 1, marker, theme.text);
                draw_text(canvas, content.x + 16, y + 1, group.label(), theme.text);
                let all_on = state.settings.is_group_all_enabled(group);
                draw_check_square(canvas, check_x, y + 1, box_sz, all_on, theme);
            }
            TreeRow::Kind(kind) => {
                // Tree guide line + color swatch + label + right-aligned checkbox.
                canvas.vline(content.x + 8, y, item_h, theme.border);
                canvas.hline(content.x + 8, y + item_h / 2, 8, theme.border);
                canvas.fill_rect(
                    Rect::new(content.x + 18, y + 2, 6, (item_h - 4).max(2)),
                    event_color(kind),
                );
                draw_text(canvas, content.x + 28, y + 1, kind.label(), theme.text);
                let checked = state.settings.is_enabled(kind);
                draw_check_square(canvas, check_x, y + 1, box_sz, checked, theme);
            }
        }
    }
    canvas.set_clip(saved_clip);

    let (frac, vis) = state.scroll_frac(visible);
    vscrollbar(canvas, layout_info.tree_body, frac, vis, theme);
}

fn draw_check_square(
    canvas: &mut Canvas,
    x: i32,
    y: i32,
    box_sz: i32,
    checked: bool,
    theme: &Theme,
) {
    let rect = Rect::new(x, y, box_sz, box_sz);
    canvas.fill_rect(rect, theme.bg);
    canvas.outline_rect(rect, theme.text);
    if checked {
        canvas.fill_rect(
            Rect::new(x + 2, y + 2, (box_sz - 4).max(1), (box_sz - 4).max(1)),
            theme.accent,
        );
    }
}

/// The scrollbar track rect for the Settings tree, used by drag hit-testing.
#[must_use]
pub fn tree_body_rect(area: Rect) -> Rect {
    let _ = SCROLLBAR_W;
    layout(area).tree_body
}
