//! Software RDP and VI scanout, in pure Rust.
//!
//! The Wii U has no Vulkan, so the `parallel-rdp` renderer used on desktop cannot run there.
//! This module is its stand-in: it executes the RDP command list straight into RDRAM and turns
//! the VI framebuffer into an RGBA image. It has no OS dependencies, so it is developed and
//! tested on the host and runs unchanged on the console.
//!
//! The API mirrors `parallel-rdp/interface.hpp` (`rdp_process_commands`, `rdp_set_vi_register`,
//! `rdp_render_frame`, ...), which is what the core drives through `ui::video`.
//!
//! Layout: `mem` (RDRAM/DMEM byte order), `state` (registers, TMEM, savestate), `cmd` (command
//! list and busy-time model), `texture` (TMEM loads), `raster` (drawing), `vi` (scanout).
#![allow(dead_code)]

mod cmd;
mod mem;
mod pixel;
mod raster;
mod sample;
mod state;
mod texture;
mod vi;

#[cfg(test)]
mod tests;

use mem::{Dmem, Rdram};
use state::{STATE_SIZE, State};

/// Pointers into the emulated machine, set up once by the core (same fields as `GFX_INFO`).
#[derive(Clone, Copy)]
pub struct GfxInfo {
    /// Start of RDRAM (4 or 8 MiB, a power of two). See `mem` for the byte order.
    pub rdram: *mut u8,
    pub rdram_size: u32,
    /// RSP DMEM (4 KiB), source of the command list when `DPC_STATUS_XBUS_DMEM_DMA` is set.
    pub dmem: *mut u8,
    pub dpc_current: *mut u32,
    pub dpc_start: *mut u32,
    pub dpc_end: *mut u32,
    pub dpc_status: *mut u32,
    pub pal: bool,
}

// The pointers belong to the emulation thread that owns the device.
unsafe impl Send for GfxInfo {}

/// A finished VI image. `pixels` holds `0xRRGGBBAA` values (R in the top byte), row by row.
#[derive(Clone, Default)]
pub struct Frame {
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<u32>,
}

const DPC_STATUS_XBUS_DMEM_DMA: u32 = 1;
const VI_REGS: usize = 14;

pub struct SoftRdp {
    info: GfxInfo,
    vi: [u32; VI_REGS],
    frame: Frame,
    state: State,
    /// Scratch for the command words of one `process_commands` call.
    words: Vec<u32>,
}

impl SoftRdp {
    pub fn new(info: GfxInfo) -> Self {
        Self {
            info,
            vi: [0; VI_REGS],
            frame: Frame::default(),
            state: State::default(),
            words: Vec::new(),
        }
    }

    /// Rebinds the machine pointers (after a savestate load the device may have moved).
    pub fn set_gfx_info(&mut self, info: GfxInfo) {
        self.info = info;
    }

    /// Mirrors a write to a VI register (`reg` is the register index, 0 = VI_STATUS).
    pub fn set_vi_register(&mut self, reg: u32, value: u32) {
        if let Some(r) = self.vi.get_mut(reg as usize) {
            *r = value;
        }
    }

    /// Executes the command list in `DPC_CURRENT..DPC_END` and advances `DPC_CURRENT` to
    /// `DPC_END`. Returns the number of CPU cycles until the DP interrupt must fire, or 0 when
    /// the list did not end in a full sync.
    ///
    /// `now` is the CPU `COUNT` at submission, for the busy-time model.
    pub fn process_commands(&mut self, now: u64) -> u64 {
        let info = self.info;
        // SAFETY: the pointers come from `GfxInfo`, valid for the lifetime of the device, and
        // RDRAM and DMEM are not touched by anything else while the list runs.
        unsafe {
            let current = *info.dpc_current;
            let end = *info.dpc_end;
            let status = *info.dpc_status;
            let rdram = std::slice::from_raw_parts_mut(info.rdram, info.rdram_size as usize);
            let mut ram = Rdram::new(rdram);
            let dmem_bytes = std::slice::from_raw_parts(info.dmem, 0x1000);
            let dmem = Dmem::new(dmem_bytes);
            let dmem = (status & DPC_STATUS_XBUS_DMEM_DMA != 0).then_some(&dmem);

            let Some(outcome) = cmd::process(
                &mut self.state,
                &mut ram,
                dmem,
                current,
                end,
                now,
                &mut self.words,
            ) else {
                return 0;
            };
            *info.dpc_current = end;
            if outcome.incomplete {
                *info.dpc_start = end;
            }
            outcome.interrupt
        }
    }

    /// Keeps the "busy until" deadline relative to `COUNT` when the CPU rewrites it.
    pub fn translate_busy_until(&mut self, old_count: u64, new_count: u64) {
        let remaining = self.state.busy_until.saturating_sub(old_count);
        self.state.busy_until = new_count + remaining;
    }

    /// Scans the VI framebuffer out into [`SoftRdp::frame`] using the registers set so far.
    pub fn render_frame(&mut self) {
        let info = self.info;
        // SAFETY: as in `process_commands`; the framebuffer is only read here.
        let rdram = unsafe { std::slice::from_raw_parts_mut(info.rdram, info.rdram_size as usize) };
        let ram = Rdram::new(rdram);
        vi::render(&self.vi, &ram, info.pal, &mut self.frame);
    }

    /// Turns drawing off or on. While off, commands still run and take their time, but no pixel
    /// is written, which saves most of the work of a frame that will not be shown.
    pub fn set_skip_draw(&mut self, skip: bool) {
        self.state.skip_draw = skip;
    }

    /// The image produced by the last [`SoftRdp::render_frame`].
    pub fn frame(&self) -> &Frame {
        &self.frame
    }

    /// Size of the state written by [`SoftRdp::save_state`].
    pub fn state_size(&self) -> usize {
        STATE_SIZE + VI_REGS * 4
    }

    pub fn save_state(&self, out: &mut [u8]) {
        self.state.save(&mut out[..STATE_SIZE]);
        for (i, value) in self.vi.iter().enumerate() {
            let at = STATE_SIZE + 4 * i;
            out[at..at + 4].copy_from_slice(&value.to_le_bytes());
        }
    }

    /// Restores a state written by `save_state`. A short buffer is ignored.
    pub fn load_state(&mut self, input: &[u8]) {
        if input.len() < self.state_size() || !self.state.load(input) {
            return;
        }
        for (i, value) in self.vi.iter_mut().enumerate() {
            let at = STATE_SIZE + 4 * i;
            *value = u32::from_le_bytes([input[at], input[at + 1], input[at + 2], input[at + 3]]);
        }
    }
}
