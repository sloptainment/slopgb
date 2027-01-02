// SPDX-License-Identifier: MIT
// Copyright (C) 2026 Richard Moch

//! Renderer for the Event Viewer window: top bar, integer-scaled screen with
//! Mode 2 / shifted Mode 0 / Mode 1 areas, event dot overlays, hover callout,
//! and scrollable event table.

use slopgb_core::{EventFrame, GameBoy, HardwareEvent, SCREEN_H, SCREEN_W};

use crate::ui::Theme;
use crate::ui::canvas::{Canvas, Rect};
use crate::ui::font::GLYPH_W;
use crate::ui::text::{draw_text, line_height, measure};
use crate::ui::widgets::{button, scroll_content, vscrollbar};

use super::{
    BASE_MODE0_START_DOT, BASE_PIXEL0_DOT, DotCallout, EventFrameChoice, EventLayout,
    EventViewerState, SCANLINE_DOTS, callout_at_cursor, callout_for_dot, event_color,
    event_dot_position, filtered_events, format_details, format_pc, hblank_start_x,
    hovered_event_dot, layout, visible_table_rows,
};

/// Mode region fill colors matching `~/drawing-1.svg`.
const COLOR_MODE2: u32 = 0x00F0_CB48;
const COLOR_MODE0: u32 = 0x0048_F04B;
const COLOR_MODE0_STALL: u32 = 0x0000_0000;
const COLOR_MODE1: u32 = 0x0048_BEF0;
const COLOR_HOVER_MARKER: u32 = 0x00FB_1A1A;
const COLOR_BORDER_DARK: u32 = 0x0000_0000;

/// Column header labels matching the mockup (`LY | DOT | Event | Old | New | PC | Details`).
const TABLE_HEADERS: [&str; 7] = ["LY", "DOT", "Event", "Old", "New", "PC", "Details"];

/// Select the active `(EventFrame, screen_pixels)` for `state.settings.frame_choice`.
pub(crate) fn select_frame(
    gb: &GameBoy,
    choice: EventFrameChoice,
) -> (Option<&EventFrame>, &[u32]) {
    if let Some((prev_frame, curr_frame)) = gb.event_frames() {
        match choice {
            EventFrameChoice::Prev => {
                let pixels: &[u32] = if prev_frame.has_screen {
                    &prev_frame.screen[..]
                } else {
                    &gb.frame()[..]
                };
                (Some(prev_frame), pixels)
            }
            EventFrameChoice::Curr => (Some(curr_frame), &gb.frame()[..]),
        }
    } else {
        (None, &gb.frame()[..])
    }
}

/// Render the full Event Viewer window into `canvas`.
pub fn render_event_viewer(
    gb: &GameBoy,
    canvas: &mut Canvas,
    area: Rect,
    theme: &Theme,
    state: &EventViewerState,
) {
    let layout_info = layout(area);
    draw_top_bar(canvas, &layout_info, theme, state);

    let fallback_frame = EventFrame::empty();
    let (frame_opt, screen_pixels) = select_frame(gb, state.settings.frame_choice);
    let active_frame = match frame_opt {
        Some(frame) => frame,
        None => &fallback_frame,
    };
    let filtered = filtered_events(active_frame, &state.settings);

    // Resolve the hovered `(line, dot)` bidirectionally from either the canvas
    // or the event table, so all overlapping events on that dot highlight.
    let mut highlighted_dot: Option<(u8, u16)> = None;
    let mut callout: Option<(DotCallout, i32, i32)> = None;

    if let Some((cursor_x, cursor_y)) = state.hover_canvas {
        if let Some((event_line, event_dot)) =
            hovered_event_dot(active_frame, &filtered, &layout_info, cursor_x, cursor_y)
        {
            highlighted_dot = Some((event_line, event_dot));
            let info = callout_for_dot(active_frame, event_line, event_dot);
            callout = Some((info, cursor_x, cursor_y));
        } else if let Some(info) = callout_at_cursor(active_frame, &layout_info, cursor_x, cursor_y)
        {
            callout = Some((info, cursor_x, cursor_y));
        }
    } else if let Some(row_index) = state.hover_table_row
        && let Some(event) = filtered.get(row_index)
    {
        highlighted_dot = Some((event.line, event.dot));
    }

    draw_visual_regions(
        canvas,
        &layout_info,
        active_frame,
        screen_pixels,
        state.settings.mode3_delays,
    );
    draw_event_dots(
        canvas,
        &layout_info,
        active_frame,
        &filtered,
        highlighted_dot,
    );
    if let Some((info, anchor_x, anchor_y)) = callout {
        draw_hover_callout(canvas, &layout_info, info, anchor_x, anchor_y, theme);
    }

    draw_event_table(
        canvas,
        &layout_info,
        &filtered,
        state,
        highlighted_dot,
        theme,
    );
}

fn draw_top_bar(
    canvas: &mut Canvas,
    layout_info: &EventLayout,
    theme: &Theme,
    state: &EventViewerState,
) {
    canvas.fill_rect(layout_info.top_bar, theme.bg);
    canvas.hline(
        layout_info.top_bar.x,
        layout_info.top_bar.bottom() - 1,
        layout_info.top_bar.w,
        theme.border,
    );
    button(
        canvas,
        layout_info.settings_button,
        "Settings",
        false,
        theme,
    );

    let frame_tag = match state.settings.frame_choice {
        EventFrameChoice::Prev => "Frame: Prev",
        EventFrameChoice::Curr => "Frame: Curr",
    };
    let status_text = format!("{frame_tag}  {}x", layout_info.scale);
    let text_x = layout_info.settings_button.right() + 10;
    let text_y = layout_info.top_bar.y + 4;
    draw_text(canvas, text_x, text_y, &status_text, theme.disabled_text);
}

fn draw_visual_regions(
    canvas: &mut Canvas,
    layout_info: &EventLayout,
    frame: &EventFrame,
    screen_pixels: &[u32],
    mode3_delays: bool,
) {
    // Left strip: Mode 2 (OAM scan).
    canvas.fill_rect(layout_info.mode2_rect, COLOR_MODE2);
    let scale = layout_info.scale;

    // Right strip: Mode 0 (HBlank), each scanline's start column shifted by
    // its recorded Mode 3 penalty and the gap filled in black. Drawn before
    // the screen, which `mode3_delays` pushes into that gap.
    for line in 0..144u8 {
        let row_y = layout_info.hblank_rect.y + i32::from(line) * scale;
        let green_start = hblank_start_x(frame, layout_info, line);
        let black_w = (green_start - layout_info.hblank_rect.x).max(0);
        if black_w > 0 {
            canvas.fill_rect(
                Rect::new(layout_info.hblank_rect.x, row_y, black_w, scale),
                COLOR_MODE0_STALL,
            );
        }
        let green_w = (layout_info.hblank_rect.right() - green_start).max(0);
        if green_w > 0 {
            canvas.fill_rect(Rect::new(green_start, row_y, green_w, scale), COLOR_MODE0);
        }
    }

    draw_screen(canvas, layout_info, frame, screen_pixels, mode3_delays);

    // Bottom strip: Mode 1 (VBlank, LY 144..153).
    canvas.fill_rect(layout_info.vblank_rect, COLOR_MODE1);

    // Crisp black borders separating the four hardware areas.
    canvas.outline_rect(layout_info.mode2_rect, COLOR_BORDER_DARK);
    canvas.outline_rect(layout_info.screen_rect, COLOR_BORDER_DARK);
    canvas.outline_rect(layout_info.hblank_rect, COLOR_BORDER_DARK);
    canvas.outline_rect(layout_info.vblank_rect, COLOR_BORDER_DARK);
}

/// Integer-scaled 160x144 Game Boy screen. With `mode3_delays`, each row is
/// cleared to black and every pixel shifts right by the Mode 3 stall before
/// it shipped, so the delays sit where they happened.
fn draw_screen(
    canvas: &mut Canvas,
    layout_info: &EventLayout,
    frame: &EventFrame,
    screen_pixels: &[u32],
    mode3_delays: bool,
) {
    let scale = layout_info.scale;
    for screen_y in 0..SCREEN_H {
        let row_offset = screen_y * SCREEN_W;
        let dest_y = layout_info.screen_rect.y + screen_y as i32 * scale;
        if mode3_delays {
            let row = Rect::new(
                layout_info.screen_rect.x,
                dest_y,
                layout_info.screen_rect.w,
                scale,
            );
            canvas.fill_rect(row, COLOR_MODE0_STALL);
        }
        for screen_x in 0..SCREEN_W {
            let color = screen_pixels[row_offset + screen_x];
            let mut dest_x = layout_info.screen_rect.x + screen_x as i32 * scale;
            if mode3_delays {
                dest_x += pixel_delay_px(frame, layout_info, screen_y, screen_x);
            }
            canvas.fill_rect(Rect::new(dest_x, dest_y, scale, scale), color);
        }
    }
}

/// Stall before screen pixel (`line`, `column`) shipped, in HBlank-strip px
/// (the scale `hblank_start_x` uses): its recorded dot past the bare-line dot
/// for that column. `0` when unrecorded.
fn pixel_delay_px(
    frame: &EventFrame,
    layout_info: &EventLayout,
    line: usize,
    column: usize,
) -> i32 {
    let shipped = i32::from(frame.pixel_dots[line][column]);
    if shipped == 0 {
        return 0;
    }
    let max_hblank_dots = (SCANLINE_DOTS - BASE_MODE0_START_DOT).max(1);
    let delay_dots = (shipped - BASE_PIXEL0_DOT - column as i32).clamp(0, max_hblank_dots);
    delay_dots * layout_info.hblank_rect.w / max_hblank_dots
}

fn draw_event_dots(
    canvas: &mut Canvas,
    layout_info: &EventLayout,
    frame: &EventFrame,
    filtered: &[HardwareEvent],
    highlighted_dot: Option<(u8, u16)>,
) {
    let saved_clip = canvas.push_clip(layout_info.visual_bounds);
    let dot_size = (layout_info.scale + 1).clamp(3, 7);
    let half_size = dot_size / 2;

    for event in filtered {
        if highlighted_dot == Some((event.line, event.dot)) {
            continue;
        }
        let (dot_x, dot_y) = event_dot_position(frame, layout_info, event.line, event.dot);
        let color = event_color(event.kind);
        canvas.fill_rect(
            Rect::new(dot_x - half_size, dot_y - half_size, dot_size, dot_size),
            color,
        );
    }

    // Draw the highlighted dot on top so it is never buried under neighbors.
    if let Some((hl_line, hl_dot)) = highlighted_dot {
        let (dot_x, dot_y) = event_dot_position(frame, layout_info, hl_line, hl_dot);
        let marker_size = dot_size + 2;
        let marker_half = marker_size / 2;
        let marker_rect = Rect::new(
            dot_x - marker_half,
            dot_y - marker_half,
            marker_size,
            marker_size,
        );
        canvas.fill_rect(marker_rect, COLOR_HOVER_MARKER);
        canvas.outline_rect(marker_rect, COLOR_BORDER_DARK);
    }

    canvas.set_clip(saved_clip);
}

fn draw_hover_callout(
    canvas: &mut Canvas,
    layout_info: &EventLayout,
    callout: DotCallout,
    anchor_x: i32,
    anchor_y: i32,
    theme: &Theme,
) {
    let dot_line = if callout.mode == 0 && callout.relative_dot >= 0 {
        format!("dot: +{}", callout.relative_dot)
    } else {
        format!("dot: {}", callout.relative_dot)
    };
    let lines = [
        format!("LY: {}", callout.line),
        dot_line,
        format!("mode: {}", callout.mode),
        format!("Next: {}", callout.next_dots),
    ];

    let mut max_text_w = 0i32;
    for line in &lines {
        let width = measure(line);
        if width > max_text_w {
            max_text_w = width;
        }
    }

    let row_h = line_height();
    let pad = 4;
    let box_w = max_text_w + pad * 2;
    let box_h = row_h * (lines.len() as i32) + pad * 2;

    let mut box_x = anchor_x + 10;
    let mut box_y = anchor_y + 10;
    if box_x + box_w > layout_info.visual_bounds.right() {
        box_x = (anchor_x - box_w - 8).max(layout_info.visual_bounds.x);
    }
    if box_y + box_h > layout_info.visual_bounds.bottom() {
        box_y = (anchor_y - box_h - 8).max(layout_info.visual_bounds.y);
    }

    let box_rect = Rect::new(box_x, box_y, box_w, box_h);
    canvas.fill_rect(box_rect, theme.panel);
    canvas.outline_rect(box_rect, COLOR_BORDER_DARK);

    for (index, line) in lines.iter().enumerate() {
        let text_y = box_rect.y + pad + index as i32 * row_h;
        draw_text(canvas, box_rect.x + pad, text_y, line, theme.text);
    }
}

fn draw_event_table(
    canvas: &mut Canvas,
    layout_info: &EventLayout,
    filtered: &[HardwareEvent],
    state: &EventViewerState,
    highlighted_dot: Option<(u8, u16)>,
    theme: &Theme,
) {
    let header = layout_info.table_header;
    let body = layout_info.table_body;
    if header.h <= 0 || body.h <= 0 {
        return;
    }

    // Header row.
    canvas.fill_rect(header, theme.button_face);
    canvas.outline_rect(header, theme.border);
    for (col_index, header_label) in TABLE_HEADERS.iter().enumerate() {
        let col_x = layout_info.column_x[col_index];
        if col_index > 0 {
            canvas.vline(col_x, header.y, header.h, theme.border);
        }
        let text_offset = if col_index == 0 { 8 } else { 3 };
        draw_text(
            canvas,
            col_x + text_offset,
            header.y + 1,
            header_label,
            theme.text,
        );
    }

    // Scrollable body.
    canvas.fill_rect(body, theme.panel);
    canvas.outline_rect(body, theme.border);

    let visible_rows = visible_table_rows(body);
    let total_rows = filtered.len();
    let max_scroll = total_rows.saturating_sub(visible_rows);
    let scroll_top = state.table_scroll.min(max_scroll);

    let content = scroll_content(body);
    let row_h = line_height().max(1);
    let saved_clip = canvas.push_clip(content);

    for visible_index in 0..visible_rows {
        let event_index = scroll_top + visible_index;
        let Some(event) = filtered.get(event_index) else {
            break;
        };
        let row_y = content.y + visible_index as i32 * row_h;
        let is_highlighted = highlighted_dot == Some((event.line, event.dot));
        draw_event_row(
            canvas,
            layout_info,
            content,
            row_y,
            row_h,
            event,
            state,
            is_highlighted,
            theme,
        );
    }

    // Vertical column dividers across the body.
    for col_index in 1..7 {
        canvas.vline(
            layout_info.column_x[col_index],
            content.y,
            content.h,
            theme.border,
        );
    }

    canvas.set_clip(saved_clip);

    let (frac, vis) = state.scroll_frac(total_rows, visible_rows);
    vscrollbar(canvas, body, frac, vis, theme);
}

#[allow(clippy::too_many_arguments)]
fn draw_event_row(
    canvas: &mut Canvas,
    layout_info: &EventLayout,
    content: Rect,
    row_y: i32,
    row_h: i32,
    event: &HardwareEvent,
    state: &EventViewerState,
    is_highlighted: bool,
    theme: &Theme,
) {
    let text_color = if is_highlighted {
        canvas.fill_rect(
            Rect::new(content.x, row_y, content.w, row_h),
            theme.selection_bg,
        );
        theme.selection_fg
    } else {
        theme.text
    };

    // Left color swatch bar matching the dot overlay color.
    canvas.fill_rect(
        Rect::new(content.x + 1, row_y + 1, 5, (row_h - 2).max(1)),
        event_color(event.kind),
    );

    let old_text = match event.old_value {
        Some(byte) => format!("{byte:02X}"),
        None => String::new(),
    };
    let new_text = match event.new_value {
        Some(byte) => format!("{byte:02X}"),
        None => String::new(),
    };
    let pc_text = format_pc(&state.symbols, event.pc_bank, event.pc);
    let details_text = format_details(event);

    let cells = [
        event.line.to_string(),
        event.dot.to_string(),
        event.kind.label().to_string(),
        old_text,
        new_text,
        pc_text,
        details_text,
    ];

    let char_w = GLYPH_W as i32;
    for (col_index, cell_text) in cells.iter().enumerate() {
        let cell_x = layout_info.column_x[col_index];
        let cell_w = layout_info.column_w[col_index];
        let pad_x = if col_index == 0 { 8 } else { 3 };
        let max_chars = ((cell_w - pad_x - 2) / char_w.max(1)).max(0) as usize;
        let clipped = truncate_str(cell_text, max_chars);
        draw_text(canvas, cell_x + pad_x, row_y, clipped, text_color);
    }

    canvas.hline(content.x, row_y + row_h - 1, content.w, theme.border);
}

fn truncate_str(text: &str, max_chars: usize) -> &str {
    if text.len() <= max_chars {
        return text;
    }
    let mut end = 0usize;
    for (count, (byte_idx, _)) in text.char_indices().enumerate() {
        if count >= max_chars {
            break;
        }
        end = byte_idx;
    }
    if max_chars == 0 {
        ""
    } else {
        // Include the last permitted character.
        let mut iter = text[end..].chars();
        if let Some(ch) = iter.next() {
            &text[..end + ch.len_utf8()]
        } else {
            text
        }
    }
}
