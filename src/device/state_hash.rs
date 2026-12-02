//! Diagnostic: a hash of the emulated CPU state, printed every few video frames.
//!
//! With a fixed RNG seed the emulation is deterministic, so two builds that print different
//! hashes for the same ROM disagree about what the CPU did. It is how the big-endian Wii U build
//! is checked against the little-endian desktop build. Enabled by the `state-hash` feature.

use crate::device;

const FNV_OFFSET: u64 = 0xcbf2_9ce4_8422_2325;
const FNV_PRIME: u64 = 0x0000_0100_0000_01b3;

fn mix(hash: u64, value: u64) -> u64 {
    value
        .to_le_bytes()
        .iter()
        .fold(hash, |h, b| (h ^ u64::from(*b)).wrapping_mul(FNV_PRIME))
}

/// FNV-1a over the general purpose registers, PC, HI/LO and the COP0 counter.
pub fn cpu_hash(device: &device::Device) -> u64 {
    let cpu = &device.cpu;
    let mut hash = FNV_OFFSET;
    for reg in cpu.gpr {
        hash = mix(hash, reg);
    }
    hash = mix(hash, cpu.pc);
    hash = mix(hash, cpu.hi);
    hash = mix(hash, cpu.lo);
    mix(hash, cpu.cop0.regs[device::cop0::COP0_COUNT_REG])
}

/// FNV-1a over the RSP memory (DMEM and IMEM) and its status registers. This covers what the
/// RSP microcode produced, including the output of the vector unit.
pub fn rsp_hash(device: &device::Device) -> u64 {
    let hash = device.rsp.mem.iter().fold(FNV_OFFSET, |h, b| {
        (h ^ u64::from(*b)).wrapping_mul(FNV_PRIME)
    });
    device
        .rsp
        .regs
        .iter()
        .fold(hash, |h, r| mix(h, u64::from(*r)))
}

/// Prints the hashes every tenth video frame.
pub fn report(device: &device::Device, frame: u64) {
    if frame.is_multiple_of(10) {
        println!(
            "state-hash frame={frame} cpu={:016x} rsp={:016x}",
            cpu_hash(device),
            rsp_hash(device)
        );
    }
}
