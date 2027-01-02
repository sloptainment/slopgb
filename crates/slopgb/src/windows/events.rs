// SPDX-License-Identifier: MIT
// Copyright (C) 2026 Richard Moch

//! Event Viewer window state, layout geometry, cycle-helper math, formatting,
//! and interaction hit-testing.
//!
//! Renders an integer-scaled live screen flanked by proportional Mode 2 (OAM),
//! Mode 0 (HBlank, with per-line shifted start and black overhang), and Mode 1
//! (VBlank) strips, with dot overlays, a hover cycle-helper callout, and a
//! scrollable event table below.

pub mod render;
pub mod settings;

use std::rc::Rc;

use slopgb_core::{EventAccess, EventDetail, EventFrame, EventKind, HardwareEvent};

use crate::symbols::SymbolTable;
use crate::ui::canvas::Rect;
use crate::ui::font::GLYPH_W;
use crate::ui::text::{line_height, measure};
use crate::ui::widgets::SCROLLBAR_W;

/// Total dots per normal Game Boy scanline (Pan Docs "Rendering").
pub const SCANLINE_DOTS: i32 = 456;
/// Dot where FF41 first reads mode 3 on a normal scanline (`slopgb-core`
/// `ppu/line_clock.rs` `MODE3_DOT`), in the same dot count as event dots.
pub const MODE3_START_DOT: i32 = 81;
/// Dot where FF41 first reads mode 0 on a bare scanline (SCX 0, no window or
/// objects): 172 dots after [`MODE3_START_DOT`], the minimum Mode 3 length
/// (Pan Docs "Mode 3 length"). Pinned by `mode_boundaries_match_the_core_ff41_dots`.
pub const BASE_MODE0_START_DOT: i32 = 253;
/// Dot screen column 0 ships on a bare scanline; column `n` ships `n` dots
/// later (one pixel per dot, Pan Docs "STAT" Terminology). Pinned by
/// `mode_boundaries_match_the_core_ff41_dots`.
pub const BASE_PIXEL0_DOT: i32 = 97;
/// Total dots in the 10-line VBlank period (LY 144..153).
pub const VBLANK_TOTAL_DOTS: i32 = 10 * SCANLINE_DOTS;

/// Logical pixel dimensions (at 1x integer scale) of the composite frame view.
pub const MODE2_LOGICAL_W: i32 = 48;
pub const SCREEN_LOGICAL_W: i32 = 160;
pub const HBLANK_LOGICAL_W: i32 = 80;
pub const COMPOSITE_LOGICAL_W: i32 = MODE2_LOGICAL_W + SCREEN_LOGICAL_W + HBLANK_LOGICAL_W;
pub const SCREEN_LOGICAL_H: i32 = 144;
pub const VBLANK_LOGICAL_H: i32 = 40;
pub const COMPOSITE_LOGICAL_H: i32 = SCREEN_LOGICAL_H + VBLANK_LOGICAL_H;

/// Height of the top toolbar hosting the Settings button.
pub const TOP_BAR_H: i32 = 22;
/// Minimum height reserved for the bottom event table (header + rows).
const MIN_TABLE_H: i32 = 136;

/// Which buffered frame the Event Viewer displays (`Prev` = last completed
/// LY 0..153 frame; `Curr` = current in-progress frame).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EventFrameChoice {
    Prev,
    Curr,
}

/// Top-level category in the Settings window's `Events to show` tree.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EventGroup {
    Ppu = 0,
    Apu = 1,
    Memory = 2,
    Cpu = 3,
    Debug = 4,
}

impl EventGroup {
    pub const ALL: [EventGroup; 5] = [
        EventGroup::Ppu,
        EventGroup::Apu,
        EventGroup::Memory,
        EventGroup::Cpu,
        EventGroup::Debug,
    ];

    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            EventGroup::Ppu => "PPU",
            EventGroup::Apu => "APU",
            EventGroup::Memory => "Memory",
            EventGroup::Cpu => "CPU",
            EventGroup::Debug => "Debug",
        }
    }

    #[must_use]
    pub const fn kinds(self) -> &'static [EventKind] {
        match self {
            EventGroup::Ppu => &[
                EventKind::Lcdc,
                EventKind::Stat,
                EventKind::Scx,
                EventKind::Scy,
                EventKind::Ly,
                EventKind::Lyc,
                EventKind::Dma,
                EventKind::Bgp,
                EventKind::Obp0,
                EventKind::Obp1,
                EventKind::Wx,
                EventKind::Wy,
                EventKind::Bcps,
                EventKind::Bcpd,
                EventKind::Ocps,
                EventKind::Ocpd,
                EventKind::Hdma1,
                EventKind::Hdma2,
                EventKind::Hdma3,
                EventKind::Hdma4,
                EventKind::Hdma5,
                EventKind::Vbk,
            ],
            EventGroup::Apu => &[
                EventKind::ApuChannel1,
                EventKind::ApuChannel2,
                EventKind::ApuChannel3,
                EventKind::ApuChannel4,
                EventKind::ApuControl,
                EventKind::ApuWave,
            ],
            EventGroup::Memory => &[
                EventKind::Wram,
                EventKind::Hram,
                EventKind::Sram,
                EventKind::Vram,
                EventKind::Oam,
            ],
            EventGroup::Cpu => &[
                EventKind::Halt,
                EventKind::VblankIrq,
                EventKind::StatIrq,
                EventKind::TimerIrq,
                EventKind::SerialIrq,
                EventKind::JoypadIrq,
            ],
            EventGroup::Debug => &[EventKind::Breakpoint, EventKind::Exception],
        }
    }

    #[must_use]
    pub const fn mask(self) -> u64 {
        let kinds = self.kinds();
        let mut combined = 0u64;
        let mut index = 0usize;
        while index < kinds.len() {
            combined |= kinds[index].bit();
            index += 1;
        }
        combined
    }
}

/// Filter and frame-selection settings shared between the Event Viewer and its
/// separate Settings window.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EventSettings {
    pub frame_choice: EventFrameChoice,
    pub show_reads: bool,
    /// Where each line's Mode 3 penalty (SCX, window, objects) is drawn in
    /// black: on, inside the screen row where it happened, pushing the pixels
    /// after it right into the HBlank strip; off, as one block at the start of
    /// the HBlank strip with the screen undistorted.
    pub mode3_delays: bool,
    pub enabled_mask: u64,
    pub expanded_groups: [bool; 5],
}

impl EventSettings {
    /// Bitmask with every [`EventKind`] enabled.
    #[must_use]
    pub const fn all_mask() -> u64 {
        let mut combined = 0u64;
        let mut index = 0usize;
        while index < EventKind::ALL.len() {
            combined |= EventKind::ALL[index].bit();
            index += 1;
        }
        combined
    }

    #[must_use]
    pub fn is_enabled(&self, kind: EventKind) -> bool {
        (self.enabled_mask & kind.bit()) != 0
    }

    #[must_use]
    pub fn matches(&self, event: &HardwareEvent) -> bool {
        if !self.is_enabled(event.kind) {
            return false;
        }
        if event.access == EventAccess::Read && !self.show_reads {
            return false;
        }
        true
    }

    #[must_use]
    pub fn is_group_all_enabled(&self, group: EventGroup) -> bool {
        let group_mask = group.mask();
        (self.enabled_mask & group_mask) == group_mask
    }

    pub fn toggle_kind(&mut self, kind: EventKind) {
        self.enabled_mask ^= kind.bit();
    }

    pub fn toggle_group(&mut self, group: EventGroup) {
        let group_mask = group.mask();
        if self.is_group_all_enabled(group) {
            self.enabled_mask &= !group_mask;
        } else {
            self.enabled_mask |= group_mask;
        }
    }
}

impl Default for EventSettings {
    fn default() -> Self {
        Self {
            // Prev holds the most recent complete LY 0..153 frame (including
            // VBlank), so opening the viewer during live play shows all regions
            // immediately. Switch to Curr in Settings when single-stepping.
            frame_choice: EventFrameChoice::Prev,
            show_reads: true,
            mode3_delays: true,
            enabled_mask: Self::all_mask(),
            expanded_groups: [true; 5],
        }
    }
}

/// Persistent interactive state for the main Event Viewer window.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EventViewerState {
    pub settings: EventSettings,
    pub symbols: Rc<SymbolTable>,
    pub table_scroll: usize,
    /// Filtered event count from the last redraw, used for scrollbar drags.
    pub last_filtered_len: usize,
    /// Cursor coordinates while hovering inside the visual canvas area.
    pub hover_canvas: Option<(i32, i32)>,
    /// Row index in the filtered event list while hovering inside the table.
    pub hover_table_row: Option<usize>,
}

impl Default for EventViewerState {
    fn default() -> Self {
        Self {
            settings: EventSettings::default(),
            symbols: Rc::new(SymbolTable::default()),
            table_scroll: 0,
            last_filtered_len: 0,
            hover_canvas: None,
            hover_table_row: None,
        }
    }
}

impl EventViewerState {
    pub fn scroll_table(&mut self, delta_rows: i32, total_rows: usize, visible_rows: usize) {
        let max_scroll = total_rows.saturating_sub(visible_rows);
        if delta_rows < 0 {
            self.table_scroll = self
                .table_scroll
                .saturating_sub(delta_rows.unsigned_abs() as usize);
        } else {
            self.table_scroll = self
                .table_scroll
                .saturating_add(delta_rows as usize)
                .min(max_scroll);
        }
    }

    #[must_use]
    pub fn scroll_frac(&self, total_rows: usize, visible_rows: usize) -> (f32, f32) {
        if total_rows == 0 || total_rows <= visible_rows {
            return (0.0, 1.0);
        }
        let max_scroll = (total_rows - visible_rows) as f32;
        let clamped_scroll = (self.table_scroll as f32).min(max_scroll);
        let frac = clamped_scroll / max_scroll;
        let visible_fraction = visible_rows as f32 / total_rows as f32;
        (frac, visible_fraction)
    }

    pub fn set_scroll(&mut self, frac: f32, total_rows: usize, visible_rows: usize) {
        let max_scroll = total_rows.saturating_sub(visible_rows);
        let clamped = frac.clamp(0.0, 1.0);
        self.table_scroll = ((clamped * max_scroll as f32).round() as usize).min(max_scroll);
    }
}

/// Action returned by a left-click inside the Event Viewer window.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EventClickAction {
    None,
    Redraw,
    ToggleSettingsWindow,
}

/// Computed rectangles of every region inside the Event Viewer window.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EventLayout {
    pub scale: i32,
    pub top_bar: Rect,
    pub settings_button: Rect,
    pub visual_bounds: Rect,
    pub mode2_rect: Rect,
    pub screen_rect: Rect,
    pub hblank_rect: Rect,
    pub vblank_rect: Rect,
    pub table_header: Rect,
    pub table_body: Rect,
    pub column_x: [i32; 7],
    pub column_w: [i32; 7],
}

/// Compute the Event Viewer layout for `area`, fitting the largest integer scale
/// for the `160x144` screen plus its proportional off-screen strips.
#[must_use]
pub fn layout(area: Rect) -> EventLayout {
    let top_bar = Rect::new(area.x, area.y, area.w, TOP_BAR_H.min(area.h));
    let button_w = measure("Settings") + 12;
    let settings_button = Rect::new(area.x + 4, area.y + 2, button_w, (TOP_BAR_H - 4).max(1));

    let available_w = (area.w - 8).max(1);
    let available_h = (area.h - top_bar.h - MIN_TABLE_H - 6).max(1);
    let scale_x = available_w / COMPOSITE_LOGICAL_W;
    let scale_y = available_h / COMPOSITE_LOGICAL_H;
    let scale = scale_x.min(scale_y).max(1);

    let mode2_w = MODE2_LOGICAL_W * scale;
    let screen_w = SCREEN_LOGICAL_W * scale;
    let hblank_w = HBLANK_LOGICAL_W * scale;
    let total_w = mode2_w + screen_w + hblank_w;
    let screen_h = SCREEN_LOGICAL_H * scale;
    let vblank_h = VBLANK_LOGICAL_H * scale;
    let total_h = screen_h + vblank_h;

    let origin_x = area.x + ((area.w - total_w) / 2).max(4);
    let origin_y = top_bar.bottom() + 2;

    let mode2_rect = Rect::new(origin_x, origin_y, mode2_w, screen_h);
    let screen_rect = Rect::new(mode2_rect.right(), origin_y, screen_w, screen_h);
    let hblank_rect = Rect::new(screen_rect.right(), origin_y, hblank_w, screen_h);
    let vblank_rect = Rect::new(origin_x, origin_y + screen_h, total_w, vblank_h);
    let visual_bounds = Rect::new(origin_x, origin_y, total_w, total_h);

    let header_h = line_height() + 2;
    let table_top = (visual_bounds.bottom() + 4).min(area.bottom());
    let table_header = Rect::new(
        area.x + 2,
        table_top,
        (area.w - 4).max(0),
        header_h.min((area.bottom() - table_top).max(0)),
    );
    let table_body = Rect::new(
        area.x + 2,
        table_header.bottom(),
        (area.w - 4).max(0),
        (area.bottom() - table_header.bottom() - 2).max(0),
    );

    let content_w = (table_body.w - SCROLLBAR_W).max(0);
    let (column_x, column_w) = compute_table_columns(table_body.x, content_w);

    EventLayout {
        scale,
        top_bar,
        settings_button,
        visual_bounds,
        mode2_rect,
        screen_rect,
        hblank_rect,
        vblank_rect,
        table_header,
        table_body,
        column_x,
        column_w,
    }
}

/// Column widths for `LY | DOT | Event | Old | New | PC | Details`, with a
/// 6px color swatch strip on the left edge of the LY column.
fn compute_table_columns(origin_x: i32, total_w: i32) -> ([i32; 7], [i32; 7]) {
    let char_w = GLYPH_W as i32;
    let ly_w = 6 + char_w * 4 + 4;
    let dot_w = char_w * 4 + 4;
    let event_w = char_w * 11 + 6;
    let old_w = char_w * 4 + 4;
    let new_w = char_w * 4 + 4;
    let pc_w = char_w * 14 + 6;
    let fixed_w = ly_w + dot_w + event_w + old_w + new_w + pc_w;
    let details_w = (total_w - fixed_w).max(char_w * 8);

    let widths = [ly_w, dot_w, event_w, old_w, new_w, pc_w, details_w];
    let mut xs = [0i32; 7];
    let mut cursor_x = origin_x;
    for index in 0..7 {
        xs[index] = cursor_x;
        cursor_x += widths[index];
    }
    (xs, widths)
}

/// Number of full event rows visible inside `table_body`.
#[must_use]
pub fn visible_table_rows(table_body: Rect) -> usize {
    let row_h = line_height().max(1);
    (table_body.h / row_h).max(0) as usize
}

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
/// the Event Viewer visual canvas.
#[must_use]
pub fn event_dot_position(
    frame: &EventFrame,
    layout_info: &EventLayout,
    line: u8,
    dot: u16,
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
        let mode3_span = (mode0_dot - MODE3_START_DOT).max(1);
        layout_info.screen_rect.x
            + ((dot_i32 - MODE3_START_DOT) * layout_info.screen_rect.w) / mode3_span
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

/// Cycle-helper readout shown in the hover callout box.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DotCallout {
    pub line: u8,
    /// Relative dot offset:
    /// - Mode 2: negative offset from start of Mode 3 (`dot - 84`)
    /// - Mode 3 (screen): screen-relative pixel offset (`0..159`), or positive
    ///   offset from start of Mode 3 when hovering the black Mode 3 extension
    /// - Mode 0: positive offset from start of Mode 3 (`dot - 84`)
    /// - Mode 1: offset from start of Mode 1 (`0..4559`)
    pub relative_dot: i32,
    pub mode: u8,
    /// Dots remaining until the next PPU mode begins.
    pub next_dots: i32,
    /// Exact scanline dot `0..455` represented by this point.
    pub scanline_dot: u16,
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
#[must_use]
pub fn callout_at_cursor(
    frame: &EventFrame,
    layout_info: &EventLayout,
    px: i32,
    py: i32,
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
) -> Option<(u8, u16)> {
    if !layout_info.visual_bounds.contains(px, py) {
        return None;
    }
    let hit_radius = (layout_info.scale / 2 + 3).max(4);
    let mut best_distance = i32::MAX;
    let mut best_dot: Option<(u8, u16)> = None;

    for event in filtered {
        let (dot_x, dot_y) = event_dot_position(frame, layout_info, event.line, event.dot);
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

/// Filter `frame.events` according to `settings`.
#[must_use]
pub fn filtered_events(frame: &EventFrame, settings: &EventSettings) -> Vec<HardwareEvent> {
    let mut out = Vec::new();
    for event in &frame.events {
        if settings.matches(event) {
            out.push(*event);
        }
    }
    out
}

/// Distinct XRGB8888 overlay color for each [`EventKind`].
#[must_use]
pub const fn event_color(kind: EventKind) -> u32 {
    match kind {
        EventKind::Lcdc => 0x0000_6400,
        EventKind::Stat => 0x002E_8B57,
        EventKind::Scx => 0x007C_B342,
        EventKind::Scy => 0x00C0_CA33,
        EventKind::Ly => 0x000D_47A1,
        EventKind::Lyc => 0x001E_88E5,
        EventKind::Dma => 0x008E_6BBF,
        EventKind::Bgp => 0x00FF_7043,
        EventKind::Obp0 => 0x00F4_511E,
        EventKind::Obp1 => 0x00BF_360C,
        EventKind::Wx => 0x00A5_2A2A,
        EventKind::Wy => 0x00E6_5100,
        EventKind::Bcps => 0x00EC_407A,
        EventKind::Bcpd => 0x00D8_1B60,
        EventKind::Ocps => 0x00AB_47BC,
        EventKind::Ocpd => 0x008E_24AA,
        EventKind::Hdma1
        | EventKind::Hdma2
        | EventKind::Hdma3
        | EventKind::Hdma4
        | EventKind::Hdma5 => 0x006A_1B9A,
        EventKind::Vbk => 0x0000_897B,
        EventKind::ApuChannel1 => 0x0039_49AB,
        EventKind::ApuChannel2 => 0x001E_88E5,
        EventKind::ApuChannel3 => 0x0000_ACC1,
        EventKind::ApuChannel4 => 0x0000_838F,
        EventKind::ApuControl => 0x0015_65C0,
        EventKind::ApuWave => 0x0026_C6DA,
        EventKind::Wram => 0x009E_9D24,
        EventKind::Hram => 0x00FD_D835,
        EventKind::Sram => 0x00FB_8C00,
        EventKind::Vram => 0x0026_A69A,
        EventKind::Oam => 0x00E9_1E63,
        EventKind::Halt => 0x0060_7D8B,
        EventKind::VblankIrq => 0x0000_E5FF,
        EventKind::StatIrq => 0x0064_FFDA,
        EventKind::TimerIrq => 0x00B2_FF59,
        EventKind::SerialIrq => 0x00FF_D740,
        EventKind::JoypadIrq => 0x00FF_80AB,
        EventKind::Breakpoint => 0x00FF_1744,
        EventKind::Exception => 0x00D5_00F9,
    }
}

/// Format an event's `PC` column using loaded `.sym` symbols when available,
/// falling back to slopgb's banked location format (e.g. `ROM00:10E9`,
/// `HRAM:FF84`).
#[must_use]
pub fn format_pc(symbols: &SymbolTable, pc_bank: u16, pc: u16) -> String {
    if let Some(name) = symbols.name_at(pc_bank, pc) {
        return name.to_string();
    }
    if let Some((name, sym_addr)) = symbols.nearest_before(pc_bank, pc) {
        let delta = pc.wrapping_sub(sym_addr);
        if delta <= 0x100 {
            return format!("{name}+{delta:X}");
        }
    }
    match pc {
        0x0000..=0x3FFF => format!("ROM00:{pc:04X}"),
        0x4000..=0x7FFF => format!("ROM{pc_bank:02X}:{pc:04X}"),
        0x8000..=0x9FFF => format!("VRM{pc_bank}:{pc:04X}"),
        0xA000..=0xBFFF => format!("SRM{pc_bank:02X}:{pc:04X}"),
        0xC000..=0xCFFF => format!("WRM0:{pc:04X}"),
        0xD000..=0xDFFF => format!("WRM{pc_bank}:{pc:04X}"),
        0xFE00..=0xFE9F => format!("OAM:{pc:04X}"),
        0xFF80..=0xFFFE => format!("HRAM:{pc:04X}"),
        _ => format!("{pc:04X}"),
    }
}

/// Abbreviated `Details` column string for an event:
/// - DMA: `C400->FE00`
/// - HDMA: `H:C000->8000` / `G:C000->8000`
/// - Single-register read/write: `Read` / `Write`
/// - Multi-address Memory/APU read/write: `R C0EB` / `W C0EB`
/// - IRQs / HALT / Breakpoint / Exception: compact short tag
#[must_use]
pub fn format_details(event: &HardwareEvent) -> String {
    match event.detail {
        EventDetail::Dma { source, dest } => {
            return format!("{source:04X}->{dest:04X}");
        }
        EventDetail::Hdma {
            source,
            dest,
            bytes,
            hblank,
        } => {
            let prefix = if hblank { "H" } else { "G" };
            return format!("{prefix}:{source:04X}->{dest:04X} {bytes}B");
        }
        EventDetail::Exception { addr } => {
            return format!("Exc {addr:04X}");
        }
        EventDetail::None => {}
    }

    match event.access {
        EventAccess::Read => {
            if is_multi_address_kind(event.kind) {
                format!("Read {:04X}", event.addr)
            } else {
                "Read".to_string()
            }
        }
        EventAccess::Write => {
            if is_multi_address_kind(event.kind) {
                format!("Write {:04X}", event.addr)
            } else {
                "Write".to_string()
            }
        }
        EventAccess::Signal => match event.kind {
            EventKind::Halt => "HALT".to_string(),
            EventKind::VblankIrq
            | EventKind::StatIrq
            | EventKind::TimerIrq
            | EventKind::SerialIrq
            | EventKind::JoypadIrq => format!("Vec {:02X}", event.addr),
            EventKind::Breakpoint => format!("BP {:04X}", event.addr),
            _ => String::new(),
        },
    }
}

fn is_multi_address_kind(kind: EventKind) -> bool {
    matches!(
        kind,
        EventKind::Wram
            | EventKind::Hram
            | EventKind::Sram
            | EventKind::Vram
            | EventKind::Oam
            | EventKind::ApuChannel1
            | EventKind::ApuChannel2
            | EventKind::ApuChannel3
            | EventKind::ApuChannel4
            | EventKind::ApuControl
            | EventKind::ApuWave
    )
}

/// Update hover state on cursor movement; returns whether a redraw is needed.
pub fn on_hover(state: &mut EventViewerState, area: Rect, px: i32, py: i32) -> bool {
    let layout_info = layout(area);
    let new_canvas = if layout_info.visual_bounds.contains(px, py) {
        Some((px, py))
    } else {
        None
    };

    let table_content = Rect::new(
        layout_info.table_body.x,
        layout_info.table_body.y,
        (layout_info.table_body.w - SCROLLBAR_W).max(0),
        layout_info.table_body.h,
    );
    let new_table_row = if table_content.contains(px, py) {
        let row_offset = ((py - table_content.y) / line_height().max(1)).max(0) as usize;
        Some(state.table_scroll + row_offset)
    } else {
        None
    };

    let changed = state.hover_canvas != new_canvas || state.hover_table_row != new_table_row;
    state.hover_canvas = new_canvas;
    state.hover_table_row = new_table_row;
    changed
}

/// Clear hover state when the cursor leaves the Event Viewer window.
pub fn on_cursor_left(state: &mut EventViewerState) -> bool {
    let had_hover = state.hover_canvas.is_some() || state.hover_table_row.is_some();
    state.hover_canvas = None;
    state.hover_table_row = None;
    had_hover
}

/// Handle a left-click in the Event Viewer window: clicking `Settings` toggles
/// the Settings window; clicking an event dot scrolls the table to its first
/// matching event.
pub fn on_click(
    state: &mut EventViewerState,
    frame: Option<&EventFrame>,
    area: Rect,
    px: i32,
    py: i32,
) -> EventClickAction {
    let layout_info = layout(area);
    if layout_info.settings_button.contains(px, py) {
        return EventClickAction::ToggleSettingsWindow;
    }

    if let Some(active_frame) = frame
        && layout_info.visual_bounds.contains(px, py)
    {
        let filtered = filtered_events(active_frame, &state.settings);
        if let Some((target_line, target_dot)) =
            hovered_event_dot(active_frame, &filtered, &layout_info, px, py)
        {
            for (index, event) in filtered.iter().enumerate() {
                if event.line == target_line && event.dot == target_dot {
                    let visible = visible_table_rows(layout_info.table_body);
                    let max_scroll = filtered.len().saturating_sub(visible);
                    state.table_scroll = index.min(max_scroll);
                    return EventClickAction::Redraw;
                }
            }
        }
    }

    EventClickAction::None
}

#[cfg(test)]
#[path = "events_tests.rs"]
mod tests;
