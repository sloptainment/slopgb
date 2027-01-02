// SPDX-License-Identifier: MIT
// Copyright (C) 2026 Richard Moch

use super::*;

#[test]
fn event_logging_does_not_perturb_emulation() {
    // Run a ROM that touches PPU regs, WRAM, HRAM, OAM DMA, and HALT, comparing
    // a machine with event logging off vs on to verify the golden-safe law.
    let rom = exc_rom(&[
        0x3E, 0x05, // ld a, 0x05
        0xE0, 0x43, // ldh (SCX), a
        0x3E, 0x42, // ld a, 0x42
        0xEA, 0x00, 0xC0, // ld (0xC000), a
        0xFA, 0x00, 0xC0, // ld a, (0xC000)
        0xE0, 0x80, // ldh (0xFF80), a
        0x3E, 0xC0, // ld a, 0xC0
        0xE0, 0x46, // ldh (DMA), a
        0x18, 0xFE, // jr -2
    ]);

    let mut plain = GameBoy::new(Model::Dmg, rom.clone()).unwrap();
    let mut logged = GameBoy::new(Model::Dmg, rom).unwrap();
    logged.set_event_logging(true);

    for _ in 0..3 {
        plain.run_frame();
        logged.run_frame();
    }

    assert_eq!(plain.cycles(), logged.cycles(), "cycles must match");
    assert_eq!(plain.cpu_regs(), logged.cpu_regs(), "CPU regs must match");
    assert_eq!(plain.frame(), logged.frame(), "framebuffer must match");
    for address in 0u32..=0xFFFF {
        let addr = address as u16;
        assert_eq!(
            plain.debug_read(addr),
            logged.debug_read(addr),
            "memory at {addr:#06X} diverged"
        );
    }
}

#[test]
fn event_log_captures_ppu_memory_dma_irq_halt_and_mode0_starts() {
    // Enable VBlank IRQ, write SCX/WRAM/DMA (in that order so OAM DMA does not
    // contend the ROM fetch of `ld (0xC010), a`), then HALT for VBlank IRQ.
    let mut rom = vec![0u8; 0x8000];
    // VBlank vector at 0x0040: reti
    rom[0x0040] = 0xD9;
    // Place the loop after OAM DMA finishes, or run WRAM/SCX before DMA once per frame.
    let program = [
        0x3E, 0x01, // 0100: ld a, 1
        0xE0, 0xFF, // 0102: ldh (IE), a
        0xFB, // 0104: ei
        0x3E, 0x04, // 0105: ld a, 4
        0xE0, 0x43, // 0107: ldh (SCX), a (4-dot SCX penalty on Mode 3)
        0xEA, 0x10, 0xC0, // 0109: ld (0xC010), a
        0x3E, 0xC4, // 010C: ld a, 0xC4
        0xE0, 0x46, // 010E: ldh (DMA), a
        0x76, // 0110: halt (freezes DMA cleanly until VBlank IRQ wakes)
        0x18, 0xFD, // 0111: jr -3 (back to halt)
    ];
    rom[0x0100..0x0100 + program.len()].copy_from_slice(&program);

    let mut gameboy = GameBoy::new(Model::Dmg, rom).unwrap();
    assert!(!gameboy.event_logging());
    assert!(gameboy.event_frames().is_none());

    gameboy.set_event_logging(true);
    assert!(gameboy.event_logging());

    // Run 2 frames so frame 0 rolls into `prev` (complete LY 0..153 frame) and
    // frame 1 is in `curr`.
    gameboy.run_frame();
    gameboy.run_frame();

    let (prev_frame, curr_frame) = gameboy.event_frames().expect("event log active");
    assert!(prev_frame.has_screen, "completed frame captures screen");
    assert!(
        prev_frame.mode0_start[10] >= 254,
        "scanline 10 should record its Mode 0 transition dot, got {}",
        prev_frame.mode0_start[10]
    );

    let mut saw_scx = false;
    let mut saw_dma = false;
    let mut saw_wram = false;
    let mut saw_halt = false;
    let mut saw_vblank_irq = false;

    for frame in [prev_frame, curr_frame] {
        for event in &frame.events {
            if event.kind == EventKind::Scx && event.access == EventAccess::Write {
                saw_scx = true;
            }
            if event.kind == EventKind::Dma
                && event.detail
                    == (EventDetail::Dma {
                        source: 0xC400,
                        dest: 0xFE00,
                    })
            {
                saw_dma = true;
            }
            if event.kind == EventKind::Wram && event.addr == 0xC010 {
                saw_wram = true;
            }
            if event.kind == EventKind::Halt {
                saw_halt = true;
            }
            if event.kind == EventKind::VblankIrq {
                saw_vblank_irq = true;
            }
        }
    }

    assert!(saw_scx, "expected SCX write event");
    assert!(saw_dma, "expected DMA write event with source/dest detail");
    assert!(saw_wram, "expected WRAM write event");
    assert!(saw_halt, "expected HALT event");
    assert!(saw_vblank_irq, "expected VBLANK_IRQ event");
}

#[test]
fn event_log_captures_breakpoint_and_exception() {
    // Write to echo RAM (0xE000) to trigger EXC_ECHO_RAM, and run to a PC breakpoint.
    let rom = exc_rom(&[
        0x3E, 0x01, // 0100: ld a, 1
        0xEA, 0x00, 0xE0, // 0102: ld (0xE000), a
        0x00, // 0105: nop
        0x18, 0xFE, // 0106: jr -2
    ]);

    let mut gameboy = GameBoy::new(Model::Dmg, rom).unwrap();
    gameboy.set_event_logging(true);
    gameboy.set_exceptions(EXC_ECHO_RAM);

    let exc_hit = gameboy.run_frame_until_breakpoint(&[]);
    assert_eq!(exc_hit, Some(0xE000));

    gameboy.set_exceptions(0);
    let bp_hit = gameboy.run_frame_until_breakpoint(&[(0x0106, None)]);
    assert_eq!(bp_hit, Some(0x0106));

    let (prev_frame, curr_frame) = gameboy.event_frames().expect("event log active");
    let mut saw_exception = false;
    let mut saw_breakpoint = false;
    for frame in [prev_frame, curr_frame] {
        for event in &frame.events {
            if event.kind == EventKind::Exception {
                saw_exception = true;
            }
            if event.kind == EventKind::Breakpoint {
                saw_breakpoint = true;
            }
        }
    }
    assert!(saw_exception, "expected Exception event");
    assert!(saw_breakpoint, "expected Breakpoint event");
}

/// A complete logged DMG frame, after `setup` runs and the CPU spins.
fn logged_frame(setup: &[u8]) -> EventFrame {
    let mut program = setup.to_vec();
    program.extend_from_slice(&[0x18, 0xFE]); // jr -2
    let mut gameboy = GameBoy::new(Model::Dmg, exc_rom(&program)).unwrap();
    gameboy.run_frame();
    gameboy.run_frame();
    gameboy.set_event_logging(true);
    gameboy.run_frame();
    gameboy.run_frame();
    let (prev_frame, _) = gameboy.event_frames().expect("event log active");
    prev_frame.clone()
}

/// Recorded Mode 0 dot of line 10 in a complete DMG frame.
fn line10_mode0_dot(setup: &[u8]) -> u16 {
    logged_frame(setup).mode0_start[10]
}

/// LCD off, clear OAM, one 8x8 object on line 10 at OAM X `x`, LCD on with
/// objects enabled.
fn one_object_on_line10(oam_x: u8) -> Vec<u8> {
    vec![
        0xAF, 0xE0, 0x40, // xor a ; ldh (LCDC), a
        0x21, 0x00, 0xFE, // ld hl, 0xFE00
        0x06, 0xA0, // ld b, 160
        0x22, 0x05, 0x20, 0xFC, // clear: ld (hl+), a ; dec b ; jr nz, clear
        0x21, 0x00, 0xFE, // ld hl, 0xFE00
        0x36, 0x1A, 0x23, // ld (hl), 26 ; inc hl  (Y 26 = line 10)
        0x36, oam_x, // ld (hl), oam_x
        0x3E, 0x93, 0xE0, 0x40, // ld a, 0x93 ; ldh (LCDC), a
    ]
}

#[test]
fn event_log_mode0_start_is_where_ff41_first_reads_mode_0() {
    // Each line records the dot a CPU read of FF41 first sees mode 0, so its
    // delay over a bare line is the Mode 3 penalty Pan Docs ("Mode 3 length")
    // counts: SCX % 8 dots, and per object 6 dots plus the wait for the BG
    // tile under its leftmost pixel (that tile's pixels to its right, minus 2),
    // or 11 dots at OAM X 0.
    let bare = line10_mode0_dot(&[]);
    let scx4 = line10_mode0_dot(&[0x3E, 0x04, 0xE0, 0x43]); // ld a, 4 ; ldh (SCX), a
    assert_eq!(scx4 - bare, 4, "SCX 4");
    for (oam_x, penalty) in [(8u8, 11u16), (9, 10), (15, 6), (0, 11)] {
        let delay = line10_mode0_dot(&one_object_on_line10(oam_x)) - bare;
        assert_eq!(delay, penalty, "object at OAM X {oam_x}");
    }
}

#[test]
fn event_log_records_the_dot_each_pixel_ships() {
    // On each Mode 3 dot the PPU either outputs a pixel or stalls (Pan Docs
    // "STAT", Terminology), so a bare line ships one pixel per dot. SCX % 8
    // pauses rendering at the start of Mode 3, delaying every pixel; an
    // object's penalty is paid when the fetcher reaches it, delaying only the
    // pixels from its column on (Pan Docs "Mode 3 length").
    let bare = logged_frame(&[]).pixel_dots[10];
    for column in 0..160 {
        assert_eq!(bare[column], bare[0] + column as u16, "bare pixel {column}");
    }
    let scx4 = logged_frame(&[0x3E, 0x04, 0xE0, 0x43]).pixel_dots[10];
    for column in 0..160 {
        assert_eq!(scx4[column] - bare[column], 4, "SCX 4 pixel {column}");
    }
    // OAM X 40 puts the object on screen column 32, a tile boundary: 11 dots.
    let object = logged_frame(&one_object_on_line10(40)).pixel_dots[10];
    for column in 0..160 {
        let delay = if column < 32 { 0 } else { 11 };
        assert_eq!(
            object[column] - bare[column],
            delay,
            "object pixel {column}"
        );
    }
}
