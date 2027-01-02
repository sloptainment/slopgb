// SPDX-License-Identifier: MIT
// Copyright (C) 2026 Richard Moch

//! `gb:press` / `gb:release` / `gb:tap` / `gb:wait_frames` /
//! `gb:wait_ppu_dots` / `gb:wait_cpu_cycles`, and the clock and position
//! reads `gb:ppu_dots` / `gb:cpu_cycles` / `gb:ly` / `gb:ppu_dot_offset` /
//! `gb:mode_left`.

use std::cell::RefCell;
use std::rc::Rc;

use slopgb_core::{Button, CYCLES_PER_FRAME};
use slopscript::{Interp, Value};

use super::{Machine, consts};

pub(super) fn register(interp: &mut Interp<'_>, mc: &Rc<RefCell<Machine>>) {
    let m = Rc::clone(mc);
    interp.register_builtin("gb:press", move |args| press(&m, args));
    let m = Rc::clone(mc);
    interp.register_builtin("gb:release", move |args| release(&m, args));
    let m = Rc::clone(mc);
    interp.register_builtin("gb:tap", move |args| tap(&m, args));
    let m = Rc::clone(mc);
    interp.register_builtin("gb:wait_frames", move |args| wait_frames(&m, args));
    let m = Rc::clone(mc);
    interp.register_builtin("gb:wait_ppu_dots", move |args| wait_ppu_dots(&m, args));
    let m = Rc::clone(mc);
    interp.register_builtin("gb:wait_cpu_cycles", move |args| wait_cpu_cycles(&m, args));
    let m = Rc::clone(mc);
    interp.register_builtin("gb:ppu_dots", move |args| ppu_dots(&m, args));
    let m = Rc::clone(mc);
    interp.register_builtin("gb:cpu_cycles", move |args| cpu_cycles(&m, args));
    let m = Rc::clone(mc);
    interp.register_builtin("gb:ly", move |args| ly(&m, args));
    let m = Rc::clone(mc);
    interp.register_builtin("gb:ppu_dot_offset", move |args| ppu_dot_offset(&m, args));
    let m = Rc::clone(mc);
    interp.register_builtin("gb:mode_left", move |args| mode_left(&m, args));
}

fn expect_button(args: &[Value]) -> Result<Button, String> {
    match args {
        [b] => consts::decode_button(b),
        _ => Err(format!("expects (BTN), got {} argument(s)", args.len())),
    }
}

fn expect_nonneg(args: &[Value]) -> Result<i64, String> {
    match args {
        [Value::Int(n)] if *n >= 0 => Ok(*n),
        [Value::Int(n)] => Err(format!("expects a non-negative count, got {n}")),
        _ => Err("expects (n)".to_string()),
    }
}

fn press(mc: &Rc<RefCell<Machine>>, args: &[Value]) -> Result<Value, String> {
    let b = expect_button(args)?;
    mc.borrow_mut().session.gb.press(b);
    Ok(Value::Nil)
}

fn release(mc: &Rc<RefCell<Machine>>, args: &[Value]) -> Result<Value, String> {
    let b = expect_button(args)?;
    mc.borrow_mut().session.gb.release(b);
    Ok(Value::Nil)
}

/// Press, run `n` frames, release. The script supplies its own release gap
/// afterwards (`docs/headless-plan.md`'s worked example does).
fn tap(mc: &Rc<RefCell<Machine>>, args: &[Value]) -> Result<Value, String> {
    let (b, n) = match args {
        [btn, Value::Int(n)] if *n >= 0 => (consts::decode_button(btn)?, *n),
        [_, Value::Int(n)] => return Err(format!("frame count must be non-negative, got {n}")),
        _ => return Err("expects (BTN, n)".to_string()),
    };
    let mut m = mc.borrow_mut();
    m.session.gb.press(b);
    for _ in 0..n {
        m.session.gb.run_frame();
    }
    m.session.gb.release(b);
    Ok(Value::Nil)
}

fn wait_frames(mc: &Rc<RefCell<Machine>>, args: &[Value]) -> Result<Value, String> {
    let n = expect_nonneg(args)?;
    let mut m = mc.borrow_mut();
    for _ in 0..n {
        m.session.gb.run_frame();
    }
    Ok(Value::Nil)
}

/// Run whole-frame slices (or less, for the final one) until at least `n`
/// PPU dots (`GameBoy::cycles`) have elapsed. `GameBoy::run_slice` always
/// advances at least one CPU step (>= 2 dots), so this terminates but may
/// overshoot `n` by a few dots. Consequence worth knowing (per the plan): a `gb:wait_frames`
/// right after this starts mid-frame, so frame boundaries are no longer
/// multiples of `CYCLES_PER_FRAME` once the two are mixed — fully
/// deterministic either way.
fn wait_ppu_dots(mc: &Rc<RefCell<Machine>>, args: &[Value]) -> Result<Value, String> {
    let n = expect_nonneg(args)?;
    let mut m = mc.borrow_mut();
    let target = m.session.gb.cycles().saturating_add(n as u64);
    while m.session.gb.cycles() < target {
        let remaining = target - m.session.gb.cycles();
        let slice = remaining.min(u64::from(CYCLES_PER_FRAME)) as u32;
        m.session.gb.run_slice(slice);
    }
    Ok(Value::Nil)
}

/// Step instructions until at least `n` CPU cycles (`GameBoy::cpu_cycles`)
/// have elapsed; overshoots by less than the last instruction.
fn wait_cpu_cycles(mc: &Rc<RefCell<Machine>>, args: &[Value]) -> Result<Value, String> {
    let n = expect_nonneg(args)?;
    let mut m = mc.borrow_mut();
    let target = m.session.gb.cpu_cycles().saturating_add(n as u64);
    while m.session.gb.cpu_cycles() < target {
        m.session.gb.step();
    }
    Ok(Value::Nil)
}

fn expect_no_args(args: &[Value]) -> Result<(), String> {
    if args.is_empty() {
        Ok(())
    } else {
        Err(format!("expects (), got {} argument(s)", args.len()))
    }
}

fn count_value(count: u64) -> Result<Value, String> {
    match i64::try_from(count) {
        Ok(value) => Ok(Value::Int(value)),
        Err(_) => Err(format!("count {count} overflows an Int")),
    }
}

/// PPU dots elapsed (`GameBoy::cycles`: 4 per M-cycle, 2 in double speed).
fn ppu_dots(mc: &Rc<RefCell<Machine>>, args: &[Value]) -> Result<Value, String> {
    expect_no_args(args)?;
    count_value(mc.borrow().session.gb.cycles())
}

/// CPU cycles elapsed (`GameBoy::cpu_cycles`: 4 per M-cycle at either speed).
fn cpu_cycles(mc: &Rc<RefCell<Machine>>, args: &[Value]) -> Result<Value, String> {
    expect_no_args(args)?;
    count_value(mc.borrow().session.gb.cpu_cycles())
}

/// The PPU's own line (`GameBoy::ppu_scan_pos`), which pairs with
/// `gb:ppu_dot_offset`. FF44 reads differ from it: LY changes two dots before
/// the line's dot 0, reads 0 from line 153's dot 4, and reads 0 with the LCD
/// off (`Ppu::derived_ly`).
fn ly(mc: &Rc<RefCell<Machine>>, args: &[Value]) -> Result<Value, String> {
    expect_no_args(args)?;
    let (line, _) = mc.borrow().session.gb.ppu_scan_pos();
    Ok(Value::Int(i64::from(line)))
}

/// The PPU's dot within its line, `0..456` (`GameBoy::ppu_scan_pos`).
fn ppu_dot_offset(mc: &Rc<RefCell<Machine>>, args: &[Value]) -> Result<Value, String> {
    expect_no_args(args)?;
    let (_, dot) = mc.borrow().session.gb.ppu_scan_pos();
    Ok(Value::Int(i64::from(dot)))
}

/// FF41, the register `gb:mode_left` traces.
const STAT: u16 = 0xFF41;
/// Bytes per `GameBoy::set_mcycle_trace` record with one traced address: the
/// FF41 byte, then the M-cycle's CPU access (kind, address low, high, value).
const STAT_TRACE_RECORD: usize = 5;

/// CPU cycles until the first M-cycle whose FF41 read sees a different mode:
/// a read `n` M-cycles from now sees the new mode once `4 * n >= mode_left`.
/// Runs a clone of the machine ahead under the per-M-cycle trace
/// (`GameBoy::set_mcycle_trace`, the CPU's own FF41 read after each
/// M-cycle), so the count takes in whatever the game does meanwhile (objects,
/// SCX, register writes) and the real machine never moves. An error if the
/// mode holds for a whole frame of dots (LCD off).
fn mode_left(mc: &Rc<RefCell<Machine>>, args: &[Value]) -> Result<Value, String> {
    expect_no_args(args)?;
    let mut ahead = mc.borrow().session.gb.clone();
    let mode_now = ahead.debug_read(STAT) & 0x03;
    let start_dots = ahead.cycles();
    ahead.set_mcycle_trace(Some(vec![STAT]));
    let mut mcycles: u64 = 0;
    while ahead.cycles() - start_dots < u64::from(CYCLES_PER_FRAME) {
        ahead.step();
        for record in ahead.take_mcycle_trace().chunks_exact(STAT_TRACE_RECORD) {
            mcycles += 1;
            if record[0] & 0x03 != mode_now {
                return count_value(mcycles * 4);
            }
        }
    }
    Err(format!(
        "FF41's mode {mode_now} did not change within a frame (is the LCD off?)"
    ))
}
