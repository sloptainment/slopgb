# VRAM viewer + I/O map + introspection

## VRAM viewer

Interactive (tab/checkbox/radio clicks + hover details) and **resizes with the
window**: each tab's grid renders at the largest integer scale that fits
(`vram::fit_scale`), keeping a 1px tile border at any scale; the grid + frame are
**bounded to the actual map extent** (`vram_render::vram_geom`, so the BG map doesn't
bleed grid lines into empty space — QA finding). Hit-tests (`vram_render`'s
`tile_details`/`oam_details`/`bgmap_details_two`) take `scale`; `vram::oam_cell` =
`10*scale`. The layout/render/hit-test helpers named below all live in the private
`windows/vram_render.rs`; the reusable primitives (`fit_scale`, `oam_cell*`,
`flip_tile`, `render_tiles`, the palette/viewport helpers) are `pub` in
`windows/vram.rs`. Tile-number detail lines show decimal
+ hex, bgb-style (`vram_render::dec_hex`: `Tile No. 10 ($0A)`, `383 ($17F)` — widens
past two hex digits for the 0-383 range); addresses/attributes stay hex, small
enums (palette 0-7, flips) stay decimal. Options → Debug **"8-bit tile hex"**
(`Settings.tile_hex_8bit` → `VramState.tile_hex_8bit` via `set_tile_hex_8bit`,
mirroring the `DisasmFmt` push on Apply + window-open) masks the hex to the low
byte like some GB tools, so tile 383 reads `$7F` instead of `$17F`; off by
default.

### CGB-attribute-aware

- Per-tile/per-sprite VRAM bank (attr bit 3 over the two-bank `gb.vram()` slice).
- 8×16 OAM (LCDC bit 2: two stacked tiles `tile&!1`/`tile|1`, order swapped on
  Y-flip; tall-aware `vram::oam_cell_h` pitch).
- CGB OBJ/BG palette (attr bits 0-2) vs DMG (OBP bit 4 / BGP); X/Y flip
  (`vram::flip_tile`).
- **Tiles: both VRAM banks side by side on CGB** — bank 0 (left) + bank 1 (right),
  each a 16×24 grid fitted to half the content width via `vram_render::tiles_two_col`
  (shared by render + hover so they can't drift); each grid gets its own overlay/frame,
  and the hover maps to the correct bank + prints the real `bank:addr`
  (`tile_details_two`). DMG stays single-grid (bank 0). (The old bank-0/1 checkbox is
  gone — both banks always show.)
- **Tiles "show paletted"**: a raw tile carries no palette, so the checkbox *guesses*
  one per tile from where it is used (`debug::tile_palette_guess`): scan both BG tilemaps
  (BG palette + CGB attr bank), then OAM sprites (OBJ palette) for tiles no BG cell
  referenced — BG wins ties. Off → the neutral grey ramp. `render_tiles` takes a
  per-tile `palette(tile)` closure resolving the guess to `bg_palettes`/`obj_palettes`
  RGB (unreferenced tiles stay grey). The hover panel also shows the guess as a
  `guessed palette BG n`/`OBJ n` line (`guessed_palette_line`), blank when the tile is
  referenced nowhere — shown regardless of the checkbox (the guess is computed once via
  `tile_guess` and shared by the colouring + the detail line).
- **BG map: BG + window tilemaps side by side** (like the CGB two-bank Tiles view) —
  BG tilemap left (LCDC bit 3), window tilemap right (bit 6), each fitted to half the
  content via `vram_render::bgmap_two_col` (shared by render + hover). The left grid gets
  the **SCX/SCY viewport box** (wraps the 256×256 map, `vram::bgmap_viewport_segments`,
  ≤4 segments), the right the **WX/WY window box** (`vram::window_region_rect`), both
  gated by `scxy`. Hover maps to the grid under the cursor and prints `BG`/`Window` +
  the map address (`vram_render::bgmap_details_two`). Bases from `vram_render::bgmap_bases`
  (`Auto` = each grid's LCDC bit; the `Map` radio forces both to 9800/9C00). The old
  BG⇄window toggle checkbox is **gone** (both always show).

### Palettes tab

CGB palette RAM on CGB/AGB, but the **DMG BGP/OBP0/OBP1 shade mappings** on a DMG
machine (`vram::dmg_palette_rows`/`render_palettes_dmg`, so `rBGP`/`rOBP` are
inspectable).

## Read-only introspection (`&self`, golden-safe)

Lives in `slopgb_core::debug` (std-only, side-effect-free) plus a few `&self`
accessors on `GameBoy`:

- `wave_ram()` — the raw FF30-FF3F bytes (`Apu::wave_ram`→`Wave::ram`), so the I/O
  viewer's `wave (FF3x)` row is stable (the gated read path returns 0xFF / a volatile
  sample byte while ch3 plays).
- `rom_bank()`/`ram_bank()` (`Cartridge::cur_rom_bank`/`cur_ram_bank`) — a distinct
  ROM/RAM cartridge-bank indicator in the debugger regs pane's `ima` line + the I/O
  map, vs the VRAM/WRAM banks `VBK`/`SVBK`. `cur_rom_bank` reuses `read_rom`'s
  `rom_bank_for` so the two can't diverge; `cur_ram_bank` is `None` with no RAM chip →
  shown `--`.

## Event viewer

Cycle helper and per-frame hardware event overlay (`ToolWindow::EventViewer`, plus its
separate `ToolWindow::EventViewerSettings` window opened from the top-bar `Settings`
button). Opened via Debugger → Window → `Event viewer`, game right-click → Other →
`Event viewer`, or `SLOPGB_OPEN_TOOLS=events`.

- **Core log (golden-safe)**: `Interconnect::event_log` (`Option<EventLog>` in
  `slopgb-core/src/interconnect/events.rs`), enabled via `GameBoy::set_event_logging`
  only while the Event Viewer window is open (and disabled on close), so golden/test
  runs stay byte-identical (`event_logging_does_not_perturb_emulation`). Captures
  double-buffered `Prev` (last completed `LY 0..153` frame + screen snapshot) and `Curr`
  (in-progress frame) events across all 41 Emulicious-style categories (PPU registers,
  APU channels/control/wave, WRAM/HRAM/SRAM/VRAM/OAM, HALT + 5 IRQs, Breakpoint,
  Exception) plus each visible scanline's Mode 0 dot (`EventFrame::mode0_start`): the
  dot FF41 (`Ppu::derived_stat`) first reads mode 0 after mode 3, so its delay over
  the bare-line `BASE_MODE0_START_DOT` (253) is the line's Mode 3 penalty as Pan Docs
  "Mode 3 length" counts it (SCX % 8, window, 6-11 dots per object;
  `event_log_mode0_start_is_where_ff41_first_reads_mode_0`). `MODE3_START_DOT` (81)
  is FF41's mode-3 dot, 172 dots before the base (`mode_boundaries_match_the_core_ff41_dots`).
  It also records the dot each screen pixel shipped (`EventFrame::pixel_dots`, from
  `Ppu::pixels_shipped`): one per dot on a bare line from `BASE_PIXEL0_DOT` (97), SCX
  delaying every pixel and an object only the pixels from its column on
  (`event_log_records_the_dot_each_pixel_ships`).
- **Canvas + cycle helper (`windows/events.rs`, `windows/events/render.rs`, the
  dot ⇄ canvas mapping in `windows/events/geometry.rs`)**:
  integer-scaled `160×144` screen flanked by proportional Mode 2 (left), Mode 0 HBlank
  (right), and Mode 1 VBlank (bottom) strips. Each visible scanline shifts its Mode 0
  green starting column individually according to its recorded `mode0_start`, filling
  the Mode 3 penalty gap in black. Settings' `Mode 3 delays` chooses where that black
  is drawn (`mode3_delays_checkbox_chooses_where_the_delay_is_drawn`): checked (the
  default), inside the screen row where each stall happened, every pixel shifted right
  by the stall before it (`pixel_dots`) so the row runs into the overhang and the
  screen distorts; unchecked, as one block at the start of the HBlank strip with the
  screen undistorted. The event dots and the hover callout follow whichever is drawn:
  checked, a pixel's ship dot lands on that pixel and a stall dot in the black gap
  before the next one, and hovering reads the pixel's column and ship dot back
  (`delayed_rows_map_dots_and_the_cursor_through_the_drawn_pixels`). Hovering draws a callout showing `LY`, relative
  `dot` (negative from Mode 3 start in Mode 2, `0..159` screen offset in Mode 3,
  positive from Mode 3 start in Mode 0, offset from Mode 1 start in VBlank), `mode`,
  and `Next` (dots remaining until the next mode).
- **Table + Settings (`windows/events/settings.rs`)**: scrollable `LY | DOT | Event |
  Old | New | PC | Details` table with `.sym`-resolved `PC`, abbreviated `Details`,
  draggable scrollbar, and bidirectional hover highlighting (overlapping events at the
  same `(LY, DOT)` all highlight together; clicking a dot scrolls to its first row).
  The separate Settings window holds `Frame: Prev / Curr`, `Show Reads`, `Mode 3
  delays`, and the collapsible `Events to show` tree.
