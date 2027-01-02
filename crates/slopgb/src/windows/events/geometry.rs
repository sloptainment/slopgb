// SPDX-License-Identifier: MIT
// Copyright (C) 2026 Richard Moch

//! Event Viewer cycle-helper geometry: where a `(line, dot)` sits on the
//! visual canvas, and which `(line, dot)` a cursor position reads. Split out
//! of `events.rs` to keep it under the 1000-line cap; the types and
//! constants stay in the parent.

use super::*;

/// Effective Mode 0 transition dot for visible scanline `line` (`0..144`),
/// falling back to [`BASE_MODE0_START_DOT`] if not yet recorded.
#[must_use]
pub fn line_mode0_start(frame: &EventFrame, line: u8) -> i32 {
    if usize::from(line) < frame.mode0_start.len() {
        let recorded = i32::from(frame.mode0_start[usize::from(line)]);
        if (BASE_MODE0_START_DOT..=SCANLINE_DOTS).contains(&recorded) {
            return recorded;
        }
    }
    BASE_MODE0_START_DOT
}

/// X coordinate where Mode 0 (green) starts on visible scanline `line` inside
/// `hblank_rect`. Columns left of this coordinate inside `hblank_rect` are
/// filled with black to show Mode 3 extension.
#[must_use]
pub fn hblank_start_x(frame: &EventFrame, layout_info: &EventLayout, line: u8) -> i32 {
    let mode0_dot = line_mode0_start(frame, line);
    let max_hblank_dots = (SCANLINE_DOTS - BASE_MODE0_START_DOT).max(1);
    let extra_dots = (mode0_dot - BASE_MODE0_START_DOT).clamp(0, max_hblank_dots);
    let shift_px = extra_dots * layout_info.hblank_rect.w / max_hblank_dots;
    layout_info.hblank_rect.x + shift_px
}

/// Map a hardware event's `(line, dot)` onto pixel coordinates `(px, py)` inside
/// the Event Viewer visual canvas. With `mode3_delays`, a Mode 3 dot follows
/// the delayed row [`delayed_column_x`] draws.
#[must_use]
pub fn event_dot_position(
    frame: &EventFrame,
    layout_info: &EventLayout,
    line: u8,
    dot: u16,
    mode3_delays: bool,
) -> (i32, i32) {
    let dot_i32 = i32::from(dot).clamp(0, SCANLINE_DOTS - 1);
    if line >= 144 {
        let vblank_line = i32::from(line - 144).clamp(0, 9);
        let x = layout_info.vblank_rect.x + (dot_i32 * layout_info.vblank_rect.w) / SCANLINE_DOTS;
        let row_h = (layout_info.vblank_rect.h / 10).max(1);
        let y = layout_info.vblank_rect.y + vblank_line * row_h + row_h / 2;
        return (
            x.clamp(
                layout_info.vblank_rect.x,
                layout_info.vblank_rect.right() - 1,
            ),
            y.clamp(
                layout_info.vblank_rect.y,
                layout_info.vblank_rect.bottom() - 1,
            ),
        );
    }

    let y = layout_info.screen_rect.y + i32::from(line) * layout_info.scale + layout_info.scale / 2;
    let mode0_dot = line_mode0_start(frame, line);

    let x = if dot_i32 < MODE3_START_DOT {
        layout_info.mode2_rect.x + (dot_i32 * layout_info.mode2_rect.w) / MODE3_START_DOT
    } else if dot_i32 < mode0_dot {
        if mode3_delays && has_pixel_dots(frame, line) {
            delayed_dot_x(frame, layout_info, line, dot_i32)
        } else {
            let mode3_span = (mode0_dot - MODE3_START_DOT).max(1);
            layout_info.screen_rect.x
                + ((dot_i32 - MODE3_START_DOT) * layout_info.screen_rect.w) / mode3_span
        }
    } else {
        let max_hblank_dots = (SCANLINE_DOTS - BASE_MODE0_START_DOT).max(1);
        layout_info.hblank_rect.x
            + ((dot_i32 - BASE_MODE0_START_DOT) * layout_info.hblank_rect.w) / max_hblank_dots
    };

    (
        x.clamp(
            layout_info.visual_bounds.x,
            layout_info.visual_bounds.right() - 1,
        ),
        y.clamp(
            layout_info.screen_rect.y,
            layout_info.screen_rect.bottom() - 1,
        ),
    )
}

/// Compute the cycle-helper readout for a known `(line, scanline_dot)` on `frame`.
#[must_use]
pub fn callout_for_dot(frame: &EventFrame, line: u8, scanline_dot: u16) -> DotCallout {
    let dot_i32 = i32::from(scanline_dot).clamp(0, SCANLINE_DOTS - 1);
    if line >= 144 {
        let vblank_offset = i32::from(line - 144) * SCANLINE_DOTS + dot_i32;
        return DotCallout {
            line,
            relative_dot: vblank_offset,
            mode: 1,
            next_dots: (VBLANK_TOTAL_DOTS - vblank_offset).max(0),
            scanline_dot,
        };
    }

    let mode0_dot = line_mode0_start(frame, line);
    if dot_i32 < MODE3_START_DOT {
        return DotCallout {
            line,
            relative_dot: dot_i32 - MODE3_START_DOT,
            mode: 2,
            next_dots: MODE3_START_DOT - dot_i32,
            scanline_dot,
        };
    }

    if dot_i32 < mode0_dot {
        let mode3_span = (mode0_dot - MODE3_START_DOT).max(1);
        let screen_offset = ((dot_i32 - MODE3_START_DOT) * 160 / mode3_span).clamp(0, 159);
        return DotCallout {
            line,
            relative_dot: screen_offset,
            mode: 3,
            next_dots: mode0_dot - dot_i32,
            scanline_dot,
        };
    }

    DotCallout {
        line,
        relative_dot: dot_i32 - MODE3_START_DOT,
        mode: 0,
        next_dots: SCANLINE_DOTS - dot_i32,
        scanline_dot,
    }
}

/// Compute the cycle-helper readout for cursor position `(px, py)` over the
/// visual canvas, returning `None` if `(px, py)` lies outside `visual_bounds`.
/// With `mode3_delays`, a delayed row reads through its drawn pixels.
#[must_use]
pub fn callout_at_cursor(
    frame: &EventFrame,
    layout_info: &EventLayout,
    px: i32,
    py: i32,
    mode3_delays: bool,
) -> Option<DotCallout> {
    if !layout_info.visual_bounds.contains(px, py) {
        return None;
    }

    if layout_info.vblank_rect.contains(px, py) {
        let row_h = (layout_info.vblank_rect.h / 10).max(1);
        let vblank_line = ((py - layout_info.vblank_rect.y) / row_h).clamp(0, 9);
        let line = 144 + vblank_line as u8;
        let dot = ((px - layout_info.vblank_rect.x) * SCANLINE_DOTS
            / layout_info.vblank_rect.w.max(1))
        .clamp(0, SCANLINE_DOTS - 1) as u16;
        return Some(callout_for_dot(frame, line, dot));
    }

    let line = ((py - layout_info.screen_rect.y) / layout_info.scale.max(1)).clamp(0, 143) as u8;
    let mode0_dot = line_mode0_start(frame, line);

    if layout_info.mode2_rect.contains(px, py) {
        let dot = ((px - layout_info.mode2_rect.x) * MODE3_START_DOT
            / layout_info.mode2_rect.w.max(1))
        .clamp(0, MODE3_START_DOT - 1) as u16;
        return Some(callout_for_dot(frame, line, dot));
    }

    if mode3_delays && let Some(callout) = delayed_row_callout(frame, layout_info, line, px) {
        return Some(callout);
    }

    if layout_info.screen_rect.contains(px, py) {
        let screen_x = ((px - layout_info.screen_rect.x) / layout_info.scale.max(1)).clamp(0, 159);
        let mode3_span = (mode0_dot - MODE3_START_DOT).max(1);
        let scanline_dot =
            (MODE3_START_DOT + (screen_x * mode3_span) / 160).clamp(MODE3_START_DOT, mode0_dot - 1);
        return Some(DotCallout {
            line,
            relative_dot: screen_x,
            mode: 3,
            next_dots: (mode0_dot - scanline_dot).max(0),
            scanline_dot: scanline_dot as u16,
        });
    }

    if layout_info.hblank_rect.contains(px, py) {
        let max_hblank_dots = (SCANLINE_DOTS - BASE_MODE0_START_DOT).max(1);
        let dot = (BASE_MODE0_START_DOT
            + ((px - layout_info.hblank_rect.x) * max_hblank_dots)
                / layout_info.hblank_rect.w.max(1))
        .clamp(BASE_MODE0_START_DOT, SCANLINE_DOTS - 1);
        if dot < mode0_dot {
            // Inside the black shifted region where Mode 3 extended into the
            // nominal HBlank window.
            return Some(DotCallout {
                line,
                relative_dot: dot - MODE3_START_DOT,
                mode: 3,
                next_dots: mode0_dot - dot,
                scanline_dot: dot as u16,
            });
        }
        return Some(callout_for_dot(frame, line, dot as u16));
    }

    None
}

/// Find the closest filtered event dot within hit radius of `(px, py)` on the
/// visual canvas, returning its `(line, dot)` if hit.
#[must_use]
pub fn hovered_event_dot(
    frame: &EventFrame,
    filtered: &[HardwareEvent],
    layout_info: &EventLayout,
    px: i32,
    py: i32,
    mode3_delays: bool,
) -> Option<(u8, u16)> {
    if !layout_info.visual_bounds.contains(px, py) {
        return None;
    }
    let hit_radius = (layout_info.scale / 2 + 3).max(4);
    let mut best_distance = i32::MAX;
    let mut best_dot: Option<(u8, u16)> = None;

    for event in filtered {
        let (dot_x, dot_y) =
            event_dot_position(frame, layout_info, event.line, event.dot, mode3_delays);
        let dx = (px - dot_x).abs();
        let dy = (py - dot_y).abs();
        if dx <= hit_radius && dy <= hit_radius {
            let distance = dx + dy;
            if distance < best_distance {
                best_distance = distance;
                best_dot = Some((event.line, event.dot));
            }
        }
    }
    best_dot
}

/// HBlank-strip px for `dots` stall dots: the scale [`hblank_start_x`] shifts
/// Mode 0 by, so a delayed row's pixels and its Mode 0 start line up.
fn stall_px(layout_info: &EventLayout, dots: i32) -> i32 {
    let max_hblank_dots = (SCANLINE_DOTS - BASE_MODE0_START_DOT).max(1);
    dots.clamp(0, max_hblank_dots) * layout_info.hblank_rect.w / max_hblank_dots
}

/// Whether visible `line` recorded its pixels' ship dots.
fn has_pixel_dots(frame: &EventFrame, line: u8) -> bool {
    line < 144 && frame.pixel_dots[usize::from(line)][0] != 0
}

/// Left x of screen pixel `column` on `line` with the delays drawn in the
/// row: shifted right by the stall before it shipped, its recorded dot past
/// the bare-line dot for that column. Unshifted when unrecorded.
pub(super) fn delayed_column_x(
    frame: &EventFrame,
    layout_info: &EventLayout,
    line: u8,
    column: usize,
) -> i32 {
    let base_x = layout_info.screen_rect.x + column as i32 * layout_info.scale;
    let shipped = i32::from(frame.pixel_dots[usize::from(line)][column]);
    if shipped == 0 {
        return base_x;
    }
    base_x + stall_px(layout_info, shipped - BASE_PIXEL0_DOT - column as i32)
}

/// Canvas x of Mode 3 dot `dot` on a delayed row: past every pixel shipped
/// before it, plus the stall dots before it (so a ship dot lands on its
/// pixel's left edge).
fn delayed_dot_x(frame: &EventFrame, layout_info: &EventLayout, line: u8, dot: i32) -> i32 {
    let row = &frame.pixel_dots[usize::from(line)];
    let mut shipped = 0usize;
    while shipped < row.len() && i32::from(row[shipped]) < dot {
        shipped += 1;
    }
    let stall_dots = dot - BASE_PIXEL0_DOT - shipped as i32;
    layout_info.screen_rect.x
        + shipped as i32 * layout_info.scale
        + stall_px(layout_info, stall_dots)
}

/// The readout for cursor x `px` on a delayed row, from the screen's left edge
/// to its Mode 0 start: the pixel under it (its column and ship dot), or in a
/// black gap the stall dot before the next pixel. `None` off the row, right of
/// its last pixel, or with no recorded dots.
fn delayed_row_callout(
    frame: &EventFrame,
    layout_info: &EventLayout,
    line: u8,
    px: i32,
) -> Option<DotCallout> {
    if !has_pixel_dots(frame, line)
        || px < layout_info.screen_rect.x
        || px >= hblank_start_x(frame, layout_info, line)
    {
        return None;
    }
    let max_hblank_dots = (SCANLINE_DOTS - BASE_MODE0_START_DOT).max(1);
    let row = &frame.pixel_dots[usize::from(line)];
    for (column, &ship_dot) in row.iter().enumerate() {
        let column_x = delayed_column_x(frame, layout_info, line, column);
        let dot = if px < column_x {
            let dots_back =
                ((column_x - px) * max_hblank_dots / layout_info.hblank_rect.w.max(1)).max(1);
            (i32::from(ship_dot) - dots_back).max(MODE3_START_DOT)
        } else if px < column_x + layout_info.scale {
            i32::from(ship_dot)
        } else {
            continue;
        };
        let mode0_dot = line_mode0_start(frame, line);
        if dot >= mode0_dot {
            return Some(callout_for_dot(frame, line, dot as u16));
        }
        return Some(DotCallout {
            line,
            relative_dot: column as i32,
            mode: 3,
            next_dots: mode0_dot - dot,
            scanline_dot: dot as u16,
        });
    }
    None
}
