// SPDX-License-Identifier: MIT
// Copyright (C) 2026 Richard Moch

use std::rc::Rc;

use slopgb_core::{EventAccess, EventDetail, EventFrame, EventKind, GameBoy, HardwareEvent, Model};

use crate::symbols::SymbolTable;
use crate::ui::Theme;
use crate::ui::canvas::{Canvas, Rect};
use crate::windows::events::{
    self, BASE_MODE0_START_DOT, BASE_PIXEL0_DOT, EventClickAction, EventFrameChoice, EventGroup,
    EventSettings, EventViewerState, MODE3_START_DOT, SCANLINE_DOTS, VBLANK_TOTAL_DOTS,
    callout_at_cursor, callout_for_dot, event_dot_position, format_details, format_pc,
    hblank_start_x, hovered_event_dot, layout, render, settings,
};

fn sample_event(
    line: u8,
    dot: u16,
    kind: EventKind,
    access: EventAccess,
    addr: u16,
    values: (Option<u8>, Option<u8>),
    detail: EventDetail,
) -> HardwareEvent {
    HardwareEvent {
        line,
        dot,
        mode: if line >= 144 { 1 } else { 3 },
        kind,
        access,
        addr,
        old_value: values.0,
        new_value: values.1,
        pc: 0x0150,
        pc_bank: 0,
        detail,
    }
}

#[test]
fn layout_uses_largest_integer_scale_that_fits() {
    let small = layout(Rect::new(0, 0, 320, 360));
    assert_eq!(small.scale, 1);
    assert_eq!(small.screen_rect.w, 160);
    assert_eq!(small.screen_rect.h, 144);

    let medium = layout(Rect::new(0, 0, 640, 560));
    assert_eq!(medium.scale, 2);
    assert_eq!(medium.screen_rect.w, 320);
    assert_eq!(medium.screen_rect.h, 288);

    let large = layout(Rect::new(0, 0, 960, 760));
    assert_eq!(large.scale, 3);
    assert_eq!(large.screen_rect.w, 480);
    assert_eq!(large.screen_rect.h, 432);
}

#[test]
fn cycle_helper_callout_covers_all_four_modes_and_black_overhang() {
    let mut frame = EventFrame::empty();
    // Scanline 10 has a bare Mode 0 start; scanline 20 extends Mode 3 to dot 304.
    frame.mode0_start[10] = BASE_MODE0_START_DOT as u16;
    frame.mode0_start[20] = 304;

    // Mode 2: negative offset from start of Mode 3, Next = dots until Mode 3.
    let m2 = callout_for_dot(&frame, 10, 54);
    assert_eq!(m2.mode, 2);
    assert_eq!(m2.relative_dot, 54 - MODE3_START_DOT);
    assert_eq!(m2.next_dots, MODE3_START_DOT - 54);

    // Mode 3: screen-relative offset 0..159, Next = dots until scanline's Mode 0.
    let m3 = callout_for_dot(&frame, 20, 194);
    assert_eq!(m3.mode, 3);
    assert!((0..160).contains(&m3.relative_dot));
    assert_eq!(m3.next_dots, 304 - 194);

    // Mode 0: positive offset from start of Mode 3, Next = dots until 456.
    let m0 = callout_for_dot(&frame, 20, 320);
    assert_eq!(m0.mode, 0);
    assert_eq!(m0.relative_dot, 320 - MODE3_START_DOT);
    assert_eq!(m0.next_dots, SCANLINE_DOTS - 320);

    // Mode 1 (VBlank): offset from start of VBlank, Next = dots until 4560.
    let m1 = callout_for_dot(&frame, 146, 100);
    assert_eq!(m1.mode, 1);
    assert_eq!(m1.relative_dot, 2 * SCANLINE_DOTS + 100);
    assert_eq!(m1.next_dots, VBLANK_TOTAL_DOTS - (2 * SCANLINE_DOTS + 100));

    // Per-scanline Mode 0 shift: scanline 20 starts further right than scanline 10.
    let layout_info = layout(Rect::new(0, 0, 640, 560));
    let start_line10 = hblank_start_x(&frame, &layout_info, 10);
    let start_line20 = hblank_start_x(&frame, &layout_info, 20);
    assert_eq!(start_line10, layout_info.hblank_rect.x);
    assert!(
        start_line20 > start_line10,
        "extended Mode 3 shifts Mode 0 start right"
    );

    // Hovering inside the black overhang on scanline 20 reports Mode 3 + dots until Mode 0.
    let overhang_x = (start_line10 + start_line20) / 2;
    let overhang_y = layout_info.screen_rect.y + 20 * layout_info.scale + 1;
    let overhang_callout = callout_at_cursor(&frame, &layout_info, overhang_x, overhang_y, false)
        .expect("overhang callout");
    assert_eq!(overhang_callout.mode, 3);
    assert!(overhang_callout.relative_dot >= BASE_MODE0_START_DOT - MODE3_START_DOT);
    assert!(overhang_callout.next_dots > 0);
}

#[test]
fn pc_formatting_uses_symbols_and_banked_fallbacks() {
    let symbols = SymbolTable::parse("00:0150 MainLoop\n02:4010 DrawSprites");
    assert_eq!(format_pc(&symbols, 0, 0x0150), "MainLoop");
    assert_eq!(format_pc(&symbols, 0, 0x0154), "MainLoop+4");
    assert_eq!(format_pc(&symbols, 2, 0x4010), "DrawSprites");
    assert_eq!(format_pc(&symbols, 1, 0x4010), "ROM01:4010");
    assert_eq!(format_pc(&symbols, 0, 0xFF84), "HRAM:FF84");
}

#[test]
fn details_are_maximally_abbreviated() {
    let dma = sample_event(
        147,
        394,
        EventKind::Dma,
        EventAccess::Write,
        0xFF46,
        (Some(0x00), Some(0xC4)),
        EventDetail::Dma {
            source: 0xC400,
            dest: 0xFE00,
        },
    );
    assert_eq!(format_details(&dma), "C400->FE00");

    let hdma = sample_event(
        10,
        260,
        EventKind::Hdma5,
        EventAccess::Write,
        0xFF55,
        (Some(0xFF), Some(0x80)),
        EventDetail::Hdma {
            source: 0xC000,
            dest: 0x8000,
            bytes: 16,
            hblank: true,
        },
    );
    assert_eq!(format_details(&hdma), "H:C000->8000 16B");

    let lcdc_read = sample_event(
        19,
        110,
        EventKind::Lcdc,
        EventAccess::Read,
        0xFF40,
        (Some(0xE3), None),
        EventDetail::None,
    );
    assert_eq!(format_details(&lcdc_read), "Read");

    let lcdc_write = sample_event(
        19,
        114,
        EventKind::Lcdc,
        EventAccess::Write,
        0xFF40,
        (Some(0xE3), Some(0x00)),
        EventDetail::None,
    );
    assert_eq!(format_details(&lcdc_write), "Write");

    let wram_write = sample_event(
        1,
        286,
        EventKind::Wram,
        EventAccess::Write,
        0xC0EC,
        (Some(0x03), Some(0x04)),
        EventDetail::None,
    );
    assert_eq!(format_details(&wram_write), "Write C0EC");
}

#[test]
fn clicking_settings_button_and_event_dots_behave_as_expected() {
    let area = Rect::new(0, 0, 640, 560);
    let layout_info = layout(area);
    let mut state = EventViewerState::default();

    let btn_x = layout_info.settings_button.x + 4;
    let btn_y = layout_info.settings_button.y + 4;
    assert_eq!(
        events::on_click(&mut state, None, area, btn_x, btn_y),
        EventClickAction::ToggleSettingsWindow
    );

    let mut frame = EventFrame::empty();
    for index in 0..30u16 {
        frame.events.push(sample_event(
            1,
            20 + index * 2,
            EventKind::Lcdc,
            EventAccess::Write,
            0xFF40,
            (Some(0x91), Some(0x91)),
            EventDetail::None,
        ));
    }
    frame.events.push(sample_event(
        147,
        200,
        EventKind::Dma,
        EventAccess::Write,
        0xFF46,
        (Some(0x00), Some(0xC0)),
        EventDetail::Dma {
            source: 0xC000,
            dest: 0xFE00,
        },
    ));

    let (dot_x, dot_y) = event_dot_position(&frame, &layout_info, 147, 200, false);
    assert_eq!(
        hovered_event_dot(&frame, &frame.events, &layout_info, dot_x, dot_y, false),
        Some((147, 200))
    );
    assert_eq!(
        events::on_click(&mut state, Some(&frame), area, dot_x, dot_y),
        EventClickAction::Redraw
    );
    assert!(
        state.table_scroll > 0,
        "clicking a lower event scrolls table"
    );
}

#[test]
fn settings_window_toggles_frame_reads_groups_and_children() {
    let area = Rect::new(0, 0, 230, 480);
    let settings_layout = settings::layout(area);
    let mut state = settings::EventSettingsState::default();
    assert_eq!(state.settings.frame_choice, EventFrameChoice::Prev);
    assert!(state.settings.show_reads);
    assert!(state.settings.is_group_all_enabled(EventGroup::Ppu));

    // Click "Curr" radio button.
    let curr_rect = settings_layout.frame_radios[1];
    assert!(settings::on_click(
        &mut state,
        area,
        curr_rect.x + 2,
        curr_rect.y + 2
    ));
    assert_eq!(state.settings.frame_choice, EventFrameChoice::Curr);

    // Click "Show Reads" checkbox.
    assert!(settings::on_click(
        &mut state,
        area,
        settings_layout.show_reads_box.x + 2,
        settings_layout.show_reads_box.y + 2
    ));
    assert!(!state.settings.show_reads);

    // Click PPU group row (right of the collapse marker) to toggle all PPU events off.
    let ppu_row_y = settings_layout.tree_body.y + 4;
    assert!(settings::on_click(
        &mut state,
        area,
        settings_layout.tree_body.x + 24,
        ppu_row_y
    ));
    assert!(!state.settings.is_enabled(EventKind::Lcdc));
    assert!(!state.settings.is_group_all_enabled(EventGroup::Ppu));

    // Click PPU collapse marker on the left edge -> hides PPU's 22 children.
    let before_rows = settings::tree_rows(&state.settings).len();
    assert!(settings::on_click(
        &mut state,
        area,
        settings_layout.tree_body.x + 6,
        ppu_row_y
    ));
    let after_rows = settings::tree_rows(&state.settings).len();
    assert_eq!(before_rows - after_rows, EventGroup::Ppu.kinds().len());
}

#[test]
fn render_event_viewer_and_settings_draw_without_panic() {
    let mut rom = vec![0u8; 0x8000];
    rom[0x0100..0x0107].copy_from_slice(&[0x3E, 0x05, 0xE0, 0x43, 0xEA, 0x00, 0xC0]);
    let mut gb = GameBoy::new(Model::Dmg, rom).unwrap();
    gb.set_event_logging(true);
    gb.run_frame();
    gb.run_frame();

    let (w, h) = (640usize, 560usize);
    let mut buf = vec![0u32; w * h];
    let mut state = EventViewerState {
        symbols: Rc::new(SymbolTable::parse("00:0100 Entry")),
        ..EventViewerState::default()
    };
    let area = Rect::new(0, 0, w as i32, h as i32);
    let layout_info = layout(area);
    state.hover_canvas = Some((
        layout_info.screen_rect.x + 20,
        layout_info.screen_rect.y + 20,
    ));

    {
        let mut canvas = Canvas::new(&mut buf, w, h);
        render::render_event_viewer(&gb, &mut canvas, area, &Theme::BGB, &state);
    }
    // Verify Mode 2 yellow and Mode 1 blue strips actually rendered.
    let m2_idx =
        (layout_info.mode2_rect.y as usize + 4) * w + (layout_info.mode2_rect.x as usize + 4);
    assert_eq!(buf[m2_idx], 0x00F0_CB48, "Mode 2 area filled yellow");

    // Verify Settings window renders cleanly too.
    let (sw, sh) = (230usize, 480usize);
    let mut sbuf = vec![0u32; sw * sh];
    let sstate = settings::EventSettingsState::default();
    {
        let mut canvas = Canvas::new(&mut sbuf, sw, sh);
        settings::render_settings(
            &mut canvas,
            Rect::new(0, 0, sw as i32, sh as i32),
            &Theme::BGB,
            &sstate,
        );
    }
    assert!(sbuf.contains(&Theme::BGB.text), "Settings text rendered");
    let _ = EventSettings::default();
}

/// A DMG machine with one 8x8 object on line 10 at OAM X 8 (an 11-dot Mode 3
/// penalty before screen column 0, Pan Docs "OBJ penalty algorithm"), every
/// palette white so no screen pixel is black, event logging on and a complete
/// `Prev` frame captured.
fn machine_with_object_on_line10() -> GameBoy {
    let program = [
        0xAF, 0xE0, 0x40, // xor a ; ldh (LCDC), a
        0x21, 0x00, 0xFE, // ld hl, 0xFE00
        0x06, 0xA0, // ld b, 160
        0x22, 0x05, 0x20, 0xFC, // clear: ld (hl+), a ; dec b ; jr nz, clear
        0x21, 0x00, 0xFE, // ld hl, 0xFE00
        0x36, 0x1A, 0x23, // ld (hl), 26 ; inc hl  (Y 26 = line 10)
        0x36, 0x08, // ld (hl), 8
        0xAF, 0xE0, 0x47, 0xE0, 0x48, // xor a ; ldh (BGP), a ; ldh (OBP0), a
        0x3E, 0x93, 0xE0, 0x40, // ld a, 0x93 ; ldh (LCDC), a
        0x18, 0xFE, // jr -2
    ];
    let mut rom = vec![0u8; 0x8000];
    rom[0x0100..0x0100 + program.len()].copy_from_slice(&program);
    let mut gb = GameBoy::new(Model::Dmg, rom).unwrap();
    gb.run_frame();
    gb.run_frame();
    gb.set_event_logging(true);
    gb.run_frame();
    gb.run_frame();
    gb
}

#[test]
fn mode_boundaries_match_the_core_ff41_dots() {
    let gb = machine_with_object_on_line10();
    let (prev_frame, _) = gb.event_frames().expect("event log active");
    // Line 20 has no object, SCX 0: its Mode 0 dot is the bare-line base.
    assert_eq!(i32::from(prev_frame.mode0_start[20]), BASE_MODE0_START_DOT);
    assert_eq!(i32::from(prev_frame.pixel_dots[20][0]), BASE_PIXEL0_DOT);
    // Pan Docs "Mode 3 length": the minimum Mode 3 is 160 + 12 = 172 dots.
    assert_eq!(BASE_MODE0_START_DOT - MODE3_START_DOT, 172);
}

/// Canvas pixel on `line`'s row at `column` logical-px from the screen's
/// left edge (the HBlank strip starts at 160).
fn canvas_pixel(gb: &GameBoy, mode3_delays: bool, line: i32, column: i32) -> u32 {
    let (width, height) = (640usize, 560usize);
    let mut buf = vec![0u32; width * height];
    let mut state = EventViewerState::default();
    state.settings.mode3_delays = mode3_delays;
    let area = Rect::new(0, 0, width as i32, height as i32);
    {
        let mut canvas = Canvas::new(&mut buf, width, height);
        render::render_event_viewer(gb, &mut canvas, area, &Theme::BGB, &state);
    }
    let layout_info = layout(area);
    let x = layout_info.screen_rect.x + column * layout_info.scale + 1;
    let y = layout_info.screen_rect.y + line * layout_info.scale + 1;
    buf[y as usize * width + x as usize]
}

#[test]
fn mode3_delays_checkbox_chooses_where_the_delay_is_drawn() {
    let gb = machine_with_object_on_line10();
    let (prev_frame, _) = gb.event_frames().expect("event log active");
    let white = prev_frame.screen[10 * 160];
    assert_ne!(white, 0, "screen pixels are not black");
    assert!(EventSettings::default().mode3_delays, "on by default");

    // Off: the screen is undistorted and the delay is black at HBlank's start.
    assert_eq!(
        canvas_pixel(&gb, false, 10, 0),
        white,
        "off: column 0 drawn"
    );
    assert_eq!(canvas_pixel(&gb, false, 10, 161), 0, "off: HBlank overhang");

    // On: the delay sits where it happened, before column 0, pushing the row
    // right into the overhang. Line 20 has no delay and stays undistorted.
    assert_eq!(
        canvas_pixel(&gb, true, 20, 0),
        white,
        "on: bare line column 0"
    );
    assert_eq!(
        canvas_pixel(&gb, true, 20, 161),
        0x0048_F04B,
        "on: bare HBlank"
    );
    assert_eq!(
        canvas_pixel(&gb, true, 10, 0),
        0,
        "on: delay before column 0"
    );
    assert_eq!(
        canvas_pixel(&gb, true, 10, 161),
        white,
        "on: row pushed right"
    );

    let area = Rect::new(0, 0, 230, 480);
    let settings_layout = settings::layout(area);
    let mut state = settings::EventSettingsState::default();
    let toggle = settings_layout.mode3_delays_box;
    assert!(settings::on_click(
        &mut state,
        area,
        toggle.x + 2,
        toggle.y + 2
    ));
    assert!(!state.settings.mode3_delays);
}

/// The Event Viewer drawn at 640x560, with its layout.
fn render_viewer(gb: &GameBoy, mode3_delays: bool) -> (Vec<u32>, events::EventLayout) {
    let (width, height) = (640usize, 560usize);
    let mut buf = vec![0u32; width * height];
    let mut state = EventViewerState::default();
    state.settings.mode3_delays = mode3_delays;
    let area = Rect::new(0, 0, width as i32, height as i32);
    {
        let mut canvas = Canvas::new(&mut buf, width, height);
        render::render_event_viewer(gb, &mut canvas, area, &Theme::BGB, &state);
    }
    (buf, layout(area))
}

#[test]
fn delayed_rows_map_dots_and_the_cursor_through_the_drawn_pixels() {
    let gb = machine_with_object_on_line10();
    let (frame, _) = gb.event_frames().expect("event log active");
    let (buf, layout_info) = render_viewer(&gb, true);
    let canvas_at = |x: i32, y: i32| buf[y as usize * 640 + x as usize];
    let white = frame.screen[10 * 160];
    let ships = frame.pixel_dots[10];

    // A pixel's ship dot lands on that drawn pixel, and hovering it reads
    // the dot back with the pixel's column.
    for column in [0usize, 50] {
        let (x, y) = event_dot_position(frame, &layout_info, 10, ships[column], true);
        assert_eq!(canvas_at(x, y), white, "column {column} drawn at its dot");
        let callout = callout_at_cursor(frame, &layout_info, x, y, true).expect("callout");
        assert_eq!(callout.mode, 3);
        assert_eq!(callout.scanline_dot, ships[column]);
        assert_eq!(callout.relative_dot, column as i32);
    }

    // A stall dot lands in the black delay before column 0 and reads back.
    let stall_dot = ships[0] - 5;
    let (x, y) = event_dot_position(frame, &layout_info, 10, stall_dot, true);
    assert_eq!(canvas_at(x, y), 0, "stall dot inside the black delay");
    let callout = callout_at_cursor(frame, &layout_info, x, y, true).expect("callout");
    assert_eq!(callout.mode, 3);
    assert!(
        callout.scanline_dot.abs_diff(stall_dot) <= 1,
        "{}",
        callout.scanline_dot
    );

    // A line with no delay keeps one pixel column per dot from column 0.
    let bare_ship = frame.pixel_dots[20][30];
    let (x, _) = event_dot_position(frame, &layout_info, 20, bare_ship, true);
    assert_eq!(x, layout_info.screen_rect.x + 30 * layout_info.scale);
}
