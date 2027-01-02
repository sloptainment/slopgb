// SPDX-License-Identifier: MIT
// Copyright (C) 2026 Richard Moch

//! Opt-in per-frame hardware event log for the Event Viewer window.
//!
//! Gated behind `Option<EventLog>` on [`Interconnect`]: `None` by default, so
//! every hook early-outs in one branch and the golden/test path stays
//! byte-identical. Excluded from save states (live UI diagnostic only).

use super::*;
use crate::SCREEN_PIXELS;

/// Safety cap on events stored in a single frame if the LCD stays disabled
/// across many frames without wrapping LY. Normal single/double-speed frames
/// execute at most 35,112 M-cycles, so this never truncates an active frame.
// ponytail: fixed cap prevents unbounded growth while LCD is off; rotate on cycle count if LCD-off inspection is ever needed.
const MAX_EVENTS_PER_FRAME: usize = 65_536;

/// Hardware event categories selectable in the Event Viewer settings tree.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum EventKind {
    // PPU registers
    Lcdc = 0,
    Stat = 1,
    Scx = 2,
    Scy = 3,
    Ly = 4,
    Lyc = 5,
    Dma = 6,
    Bgp = 7,
    Obp0 = 8,
    Obp1 = 9,
    Wx = 10,
    Wy = 11,
    Bcps = 12,
    Bcpd = 13,
    Ocps = 14,
    Ocpd = 15,
    Hdma1 = 16,
    Hdma2 = 17,
    Hdma3 = 18,
    Hdma4 = 19,
    Hdma5 = 20,
    Vbk = 21,
    // APU registers
    ApuChannel1 = 22,
    ApuChannel2 = 23,
    ApuChannel3 = 24,
    ApuChannel4 = 25,
    ApuControl = 26,
    ApuWave = 27,
    // Memory regions
    Wram = 28,
    Hram = 29,
    Sram = 30,
    Vram = 31,
    Oam = 32,
    // CPU events
    Halt = 33,
    VblankIrq = 34,
    StatIrq = 35,
    TimerIrq = 36,
    SerialIrq = 37,
    JoypadIrq = 38,
    // Debug events
    Breakpoint = 39,
    Exception = 40,
}

impl EventKind {
    /// All 41 event kinds in Settings tree order.
    pub const ALL: [EventKind; 41] = [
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
        EventKind::ApuChannel1,
        EventKind::ApuChannel2,
        EventKind::ApuChannel3,
        EventKind::ApuChannel4,
        EventKind::ApuControl,
        EventKind::ApuWave,
        EventKind::Wram,
        EventKind::Hram,
        EventKind::Sram,
        EventKind::Vram,
        EventKind::Oam,
        EventKind::Halt,
        EventKind::VblankIrq,
        EventKind::StatIrq,
        EventKind::TimerIrq,
        EventKind::SerialIrq,
        EventKind::JoypadIrq,
        EventKind::Breakpoint,
        EventKind::Exception,
    ];

    /// Bit flag for this kind inside a `u64` filter mask.
    #[must_use]
    pub const fn bit(self) -> u64 {
        1u64 << (self as u8)
    }

    /// Short display label used in the Event column and Settings tree.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            EventKind::Lcdc => "LCDC",
            EventKind::Stat => "STAT",
            EventKind::Scx => "SCX",
            EventKind::Scy => "SCY",
            EventKind::Ly => "LY",
            EventKind::Lyc => "LYC",
            EventKind::Dma => "DMA",
            EventKind::Bgp => "BGP",
            EventKind::Obp0 => "OBP0",
            EventKind::Obp1 => "OBP1",
            EventKind::Wx => "WX",
            EventKind::Wy => "WY",
            EventKind::Bcps => "BCPS",
            EventKind::Bcpd => "BCPD",
            EventKind::Ocps => "OCPS",
            EventKind::Ocpd => "OCPD",
            EventKind::Hdma1 => "HDMA1",
            EventKind::Hdma2 => "HDMA2",
            EventKind::Hdma3 => "HDMA3",
            EventKind::Hdma4 => "HDMA4",
            EventKind::Hdma5 => "HDMA5",
            EventKind::Vbk => "VBK",
            EventKind::ApuChannel1 => "Channel 1",
            EventKind::ApuChannel2 => "Channel 2",
            EventKind::ApuChannel3 => "Channel 3",
            EventKind::ApuChannel4 => "Channel 4",
            EventKind::ApuControl => "APU Control",
            EventKind::ApuWave => "WAVE",
            EventKind::Wram => "WRAM",
            EventKind::Hram => "HRAM",
            EventKind::Sram => "SRAM",
            EventKind::Vram => "VRAM",
            EventKind::Oam => "OAM",
            EventKind::Halt => "HALT",
            EventKind::VblankIrq => "VBLANK_IRQ",
            EventKind::StatIrq => "STAT_IRQ",
            EventKind::TimerIrq => "TIMER_IRQ",
            EventKind::SerialIrq => "SERIAL_IRQ",
            EventKind::JoypadIrq => "JOYPAD_IRQ",
            EventKind::Breakpoint => "Breakpoint",
            EventKind::Exception => "Exception",
        }
    }

    /// Classify a CPU bus address into an [`EventKind`], if tracked.
    #[must_use]
    pub const fn for_address(addr: u16) -> Option<EventKind> {
        match addr {
            0x8000..=0x9FFF => Some(EventKind::Vram),
            0xA000..=0xBFFF => Some(EventKind::Sram),
            0xC000..=0xFDFF => Some(EventKind::Wram),
            0xFE00..=0xFE9F => Some(EventKind::Oam),
            0xFF10..=0xFF14 => Some(EventKind::ApuChannel1),
            0xFF15..=0xFF19 => Some(EventKind::ApuChannel2),
            0xFF1A..=0xFF1E => Some(EventKind::ApuChannel3),
            0xFF1F..=0xFF23 => Some(EventKind::ApuChannel4),
            0xFF24..=0xFF26 => Some(EventKind::ApuControl),
            0xFF30..=0xFF3F => Some(EventKind::ApuWave),
            0xFF40 => Some(EventKind::Lcdc),
            0xFF41 => Some(EventKind::Stat),
            0xFF42 => Some(EventKind::Scy),
            0xFF43 => Some(EventKind::Scx),
            0xFF44 => Some(EventKind::Ly),
            0xFF45 => Some(EventKind::Lyc),
            0xFF46 => Some(EventKind::Dma),
            0xFF47 => Some(EventKind::Bgp),
            0xFF48 => Some(EventKind::Obp0),
            0xFF49 => Some(EventKind::Obp1),
            0xFF4A => Some(EventKind::Wy),
            0xFF4B => Some(EventKind::Wx),
            0xFF4F => Some(EventKind::Vbk),
            0xFF51 => Some(EventKind::Hdma1),
            0xFF52 => Some(EventKind::Hdma2),
            0xFF53 => Some(EventKind::Hdma3),
            0xFF54 => Some(EventKind::Hdma4),
            0xFF55 => Some(EventKind::Hdma5),
            0xFF68 => Some(EventKind::Bcps),
            0xFF69 => Some(EventKind::Bcpd),
            0xFF6A => Some(EventKind::Ocps),
            0xFF6B => Some(EventKind::Ocpd),
            0xFF80..=0xFFFE => Some(EventKind::Hram),
            _ => None,
        }
    }
}

/// Whether an event came from a bus read, bus write, or CPU/debug signal.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EventAccess {
    Read,
    Write,
    Signal,
}

/// Extra structured metadata attached to events that need abbreviated details.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EventDetail {
    None,
    Dma {
        source: u16,
        dest: u16,
    },
    Hdma {
        source: u16,
        dest: u16,
        bytes: u16,
        hblank: bool,
    },
    Exception {
        addr: u16,
    },
}

/// One logged hardware event anchored to its PPU `(line, dot)` and CPU `pc`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HardwareEvent {
    pub line: u8,
    pub dot: u16,
    pub mode: u8,
    pub kind: EventKind,
    pub access: EventAccess,
    pub addr: u16,
    pub old_value: Option<u8>,
    pub new_value: Option<u8>,
    pub pc: u16,
    pub pc_bank: u16,
    pub detail: EventDetail,
}

/// All events, per-scanline Mode 0 start dots, and screen pixels for one frame.
#[derive(Clone, Debug)]
pub struct EventFrame {
    pub events: Vec<HardwareEvent>,
    /// Scanline dot where a CPU read of FF41 first sees Mode 0 after Mode 3
    /// (`0` if unseen).
    pub mode0_start: [u16; 144],
    /// Scanline dot each pixel (`[line][column]`) shipped to the LCD in
    /// Mode 3 (`0` if unseen). Stalls leave gaps between consecutive dots.
    pub pixel_dots: Box<[[u16; 160]; 144]>,
    /// Completed framebuffer snapshot (160x144 XRGB8888) for this frame.
    pub screen: Box<[u32; SCREEN_PIXELS]>,
    /// Whether `screen` holds a captured frame rather than the initial blank fill.
    pub has_screen: bool,
}

impl EventFrame {
    #[must_use]
    pub fn empty() -> Self {
        Self {
            events: Vec::new(),
            mode0_start: [0; 144],
            pixel_dots: Box::new([[0; 160]; 144]),
            screen: vec![0x00FF_FFFF; SCREEN_PIXELS]
                .into_boxed_slice()
                .try_into()
                .unwrap_or_else(|_| unreachable!()),
            has_screen: false,
        }
    }

    fn reset(&mut self) {
        self.events.clear();
        self.mode0_start.fill(0);
        for line in self.pixel_dots.iter_mut() {
            line.fill(0);
        }
        self.has_screen = false;
    }
}

/// Double-buffered (`prev` / `curr`) frame event log owned by [`Interconnect`].
#[derive(Clone, Debug)]
pub struct EventLog {
    pub prev: EventFrame,
    pub curr: EventFrame,
    last_pc: u16,
    last_pc_bank: u16,
    last_line: u8,
    last_stat_mode: u8,
    last_pixels_shipped: u8,
}

impl EventLog {
    #[must_use]
    pub fn new(initial_line: u8) -> Self {
        Self {
            prev: EventFrame::empty(),
            curr: EventFrame::empty(),
            last_pc: 0,
            last_pc_bank: 0,
            last_line: initial_line,
            last_stat_mode: 0,
            last_pixels_shipped: 0,
        }
    }
}

/// Stamp `dot` on the pixels shipped since the last dot (a window start that
/// skips pixels ships several at once). The count restarts at each Mode 3.
fn record_shipped_pixels(log: &mut EventLog, line: u8, dot: u16, shipped: u8) {
    if shipped < log.last_pixels_shipped {
        log.last_pixels_shipped = 0;
    }
    if line < 144 {
        let row = &mut log.curr.pixel_dots[usize::from(line)];
        for column in log.last_pixels_shipped..shipped.min(160) {
            row[usize::from(column)] = dot;
        }
    }
    log.last_pixels_shipped = shipped;
}

impl Interconnect {
    /// Enable or disable per-frame event logging. Off (`None`) by default so
    /// golden/test paths stay byte-identical.
    pub fn set_event_logging(&mut self, enabled: bool) {
        if enabled {
            if self.event_log.is_none() {
                let (line, _) = self.ppu.scan_pos();
                self.event_log = Some(EventLog::new(line));
            }
        } else {
            self.event_log = None;
        }
    }

    /// Whether per-frame event logging is currently enabled.
    #[must_use]
    pub fn event_logging(&self) -> bool {
        self.event_log.is_some()
    }

    /// Read-only `(prev, curr)` event frames, or `None` when logging is off.
    #[must_use]
    pub fn event_frames(&self) -> Option<(&EventFrame, &EventFrame)> {
        if let Some(log) = &self.event_log {
            Some((&log.prev, &log.curr))
        } else {
            None
        }
    }

    /// Resolve the live memory bank for `addr` so recorded `PC` locations can
    /// match banked `.sym` symbols.
    fn event_bank_for(&self, addr: u16) -> u16 {
        match addr {
            0x4000..=0x7FFF => self.cart.rom_bank_at(addr) as u16,
            0x8000..=0x9FFF => self.ppu.vram_bank() as u16,
            0xA000..=0xBFFF => self.cart.ram_bank_at(addr).unwrap_or(0) as u16,
            0xD000..=0xDFFF => self.wram_bank() as u16,
            _ => 0,
        }
    }

    /// Record the executing instruction's PC and bank when logging is active.
    pub(super) fn event_log_pc(&mut self, pc: u16) {
        if self.event_log.is_none() {
            return;
        }
        let pc_bank = self.event_bank_for(pc);
        if let Some(log) = &mut self.event_log {
            log.last_pc = pc;
            log.last_pc_bank = pc_bank;
        }
    }

    /// Observe one completed PPU dot for frame rollover and per-line Mode 0
    /// transition capture. No-op when logging is off.
    ///
    /// The Mode 0 dot is where FF41 (`Ppu::derived_stat`, the CPU's read)
    /// turns from mode 3 to 0, so a line's delay over a bare line is its
    /// Mode 3 penalty as Pan Docs "Mode 3 length" counts it (pinned by
    /// `event_log_mode0_start_is_where_ff41_first_reads_mode_0`).
    pub(super) fn event_log_ppu_dot(&mut self) {
        if self.event_log.is_none() {
            return;
        }
        let (line, dot) = self.ppu.scan_pos();
        let stat_mode = self.ppu.derived_stat() & 0x03;
        let shipped = self.ppu.pixels_shipped();
        let mut rolled = false;
        if let Some(log) = &mut self.event_log {
            if line == 0 && log.last_line != 0 {
                rolled = true;
            }
            log.last_line = line;
        }
        if rolled {
            let completed_frame = *self.ppu.frame();
            if let Some(log) = &mut self.event_log {
                log.curr.screen.copy_from_slice(&completed_frame);
                log.curr.has_screen = true;
                std::mem::swap(&mut log.prev, &mut log.curr);
                log.curr.reset();
            }
        }
        if let Some(log) = &mut self.event_log {
            let left_mode3 = log.last_stat_mode == 3 && stat_mode == 0;
            log.last_stat_mode = stat_mode;
            if left_mode3 && line < 144 {
                let line_index = usize::from(line);
                if log.curr.mode0_start[line_index] == 0 {
                    log.curr.mode0_start[line_index] = dot;
                }
            }
            record_shipped_pixels(log, line, dot, shipped);
        }
    }

    /// Push one hardware event into the current frame if logging is active.
    fn push_event(
        &mut self,
        kind: EventKind,
        access: EventAccess,
        addr: u16,
        old_value: Option<u8>,
        new_value: Option<u8>,
        detail: EventDetail,
    ) {
        if self.event_log.is_none() {
            return;
        }
        let (line, dot) = self.ppu.scan_pos();
        let mode = self.ppu.derived_stat() & 0x03;
        if let Some(log) = &mut self.event_log {
            if log.curr.events.len() >= MAX_EVENTS_PER_FRAME {
                return;
            }
            let pc = log.last_pc;
            let pc_bank = log.last_pc_bank;
            log.curr.events.push(HardwareEvent {
                line,
                dot,
                mode,
                kind,
                access,
                addr,
                old_value,
                new_value,
                pc,
                pc_bank,
                detail,
            });
        }
    }

    /// Record a CPU bus read (skipped for gated HALT idle fetches).
    pub(super) fn event_log_read(&mut self, addr: u16, value: u8) {
        if self.event_log.is_none() || self.cpu_halted {
            return;
        }
        if let Some(kind) = EventKind::for_address(addr) {
            self.push_event(
                kind,
                EventAccess::Read,
                addr,
                Some(value),
                None,
                EventDetail::None,
            );
        }
    }

    /// Sample the pre-write byte for a tracked address when logging is active.
    pub(super) fn event_log_pre_write(&self, addr: u16) -> Option<u8> {
        self.event_log.as_ref()?;
        if EventKind::for_address(addr).is_some() {
            Some(self.debug_read(addr))
        } else {
            None
        }
    }

    /// Record a CPU bus write (with DMA / HDMA source-dest metadata when applicable).
    pub(super) fn event_log_write(&mut self, addr: u16, old_value: Option<u8>, new_value: u8) {
        if self.event_log.is_none() {
            return;
        }
        let Some(kind) = EventKind::for_address(addr) else {
            return;
        };
        let detail = match addr {
            0xFF46 => EventDetail::Dma {
                source: u16::from(new_value) << 8,
                dest: 0xFE00,
            },
            0xFF55 if self.cgb_mode => EventDetail::Hdma {
                source: self.vram_dma.src & 0xFFF0,
                dest: 0x8000 | (self.vram_dma.dst & 0x1FF0),
                bytes: (u16::from(new_value & 0x7F) + 1) * 16,
                hblank: new_value & 0x80 != 0,
            },
            _ => EventDetail::None,
        };
        self.push_event(
            kind,
            EventAccess::Write,
            addr,
            old_value,
            Some(new_value),
            detail,
        );
    }

    /// Record CPU HALT entry.
    pub(super) fn event_log_halt(&mut self) {
        if self.event_log.is_none() {
            return;
        }
        self.push_event(
            EventKind::Halt,
            EventAccess::Signal,
            0,
            None,
            None,
            EventDetail::None,
        );
    }

    /// Record an acknowledged hardware interrupt (bits 0..=4).
    pub(super) fn event_log_irq(&mut self, bit: u8) {
        if self.event_log.is_none() {
            return;
        }
        let kind = match bit {
            0 => EventKind::VblankIrq,
            1 => EventKind::StatIrq,
            2 => EventKind::TimerIrq,
            3 => EventKind::SerialIrq,
            4 => EventKind::JoypadIrq,
            _ => return,
        };
        let vector_addr = 0x0040u16 + u16::from(bit) * 8;
        self.push_event(
            kind,
            EventAccess::Signal,
            vector_addr,
            None,
            None,
            EventDetail::None,
        );
    }

    /// Record a debugger breakpoint / watchpoint / profiler-break hit.
    pub fn event_log_breakpoint(&mut self, addr: u16) {
        if self.event_log.is_none() {
            return;
        }
        self.push_event(
            EventKind::Breakpoint,
            EventAccess::Signal,
            addr,
            None,
            None,
            EventDetail::None,
        );
    }

    /// Record a debugger exception hit.
    pub(super) fn event_log_exception(&mut self, addr: u16) {
        if self.event_log.is_none() {
            return;
        }
        self.push_event(
            EventKind::Exception,
            EventAccess::Signal,
            addr,
            None,
            None,
            EventDetail::Exception { addr },
        );
    }
}
