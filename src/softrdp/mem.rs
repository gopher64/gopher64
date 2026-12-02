//! Byte layout of the emulated memories, in one place.
//!
//! RDRAM is stored so that the N64 word at address `A` is `u32::from_ne_bytes(mem[A..A + 4])`
//! (see `device::rdram::read_mem_fast`). DMEM is plain big-endian bytes (see the RSP code).
//! Everything else in this module reads RDRAM through the word, so halfwords and bytes come out
//! right on both little- and big-endian hosts.

/// Writable RDRAM, addressed with N64 physical addresses (masked to the RDRAM size).
pub struct Rdram<'a> {
    mem: &'a mut [u8],
}

impl<'a> Rdram<'a> {
    /// `mem.len()` must be a power of two (4 or 8 MiB on the N64).
    pub fn new(mem: &'a mut [u8]) -> Self {
        debug_assert!(mem.len().is_power_of_two());
        Self { mem }
    }

    #[inline(always)]
    fn index(&self, addr: u32) -> usize {
        addr as usize & (self.mem.len() - 1)
    }

    #[inline(always)]
    pub fn word(&self, addr: u32) -> u32 {
        let i = self.index(addr & !3);
        u32::from_ne_bytes([
            self.mem[i],
            self.mem[i + 1],
            self.mem[i + 2],
            self.mem[i + 3],
        ])
    }

    #[inline(always)]
    pub fn set_word(&mut self, addr: u32, value: u32) {
        let i = self.index(addr & !3);
        self.mem[i..i + 4].copy_from_slice(&value.to_ne_bytes());
    }

    /// Halfword at an even address.
    #[inline(always)]
    pub fn half(&self, addr: u32) -> u16 {
        let shift = 16 - 16 * ((addr >> 1) & 1);
        (self.word(addr) >> shift) as u16
    }

    #[inline(always)]
    pub fn set_half(&mut self, addr: u32, value: u16) {
        let shift = 16 - 16 * ((addr >> 1) & 1);
        let mask = !(0xFFFFu32 << shift);
        let w = (self.word(addr) & mask) | (u32::from(value) << shift);
        self.set_word(addr, w);
    }

    #[inline(always)]
    pub fn byte(&self, addr: u32) -> u8 {
        (self.word(addr) >> (24 - 8 * (addr & 3))) as u8
    }

    #[inline(always)]
    pub fn set_byte(&mut self, addr: u32, value: u8) {
        let shift = 24 - 8 * (addr & 3);
        let mask = !(0xFFu32 << shift);
        let w = (self.word(addr) & mask) | (u32::from(value) << shift);
        self.set_word(addr, w);
    }
}

/// Read-only RSP data memory (big-endian bytes).
pub struct Dmem<'a> {
    mem: &'a [u8],
}

impl<'a> Dmem<'a> {
    pub fn new(mem: &'a [u8]) -> Self {
        Self { mem }
    }

    /// Word at `addr` (already masked to 0xFF8 by the caller for XBUS fetches).
    #[inline(always)]
    pub fn word(&self, addr: u32) -> u32 {
        let i = (addr as usize) & 0xFFC;
        u32::from_be_bytes([
            self.mem[i],
            self.mem[i + 1],
            self.mem[i + 2],
            self.mem[i + 3],
        ])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Same write path as the core: a word stored with `to_ne_bytes`.
    #[test]
    fn sub_word_access_follows_the_n64_big_endian_order() {
        let mut mem = vec![0u8; 0x1000];
        let mut ram = Rdram::new(&mut mem);
        ram.set_word(0, 0x1122_3344);
        assert_eq!(ram.word(0), 0x1122_3344);
        assert_eq!(ram.byte(0), 0x11);
        assert_eq!(ram.byte(3), 0x44);
        assert_eq!(ram.half(0), 0x1122);
        assert_eq!(ram.half(2), 0x3344);
        ram.set_half(2, 0xABCD);
        assert_eq!(ram.word(0), 0x1122_ABCD);
        ram.set_byte(1, 0x55);
        assert_eq!(ram.word(0), 0x1155_ABCD);
        // Addresses wrap at the RDRAM size.
        assert_eq!(ram.word(0x1000), ram.word(0));
    }

    #[test]
    fn dmem_is_big_endian() {
        let mut mem = vec![0u8; 0x1000];
        mem[0x10..0x14].copy_from_slice(&[0xDE, 0xAD, 0xBE, 0xEF]);
        assert_eq!(Dmem::new(&mem).word(0x10), 0xDEAD_BEEF);
    }
}
