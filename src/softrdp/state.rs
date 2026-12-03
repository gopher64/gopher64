//! RDP register and TMEM state, and its savestate format.
//!
//! Registers are kept as the raw command words, the way the RDP latches them, and decoded when
//! a primitive is drawn. That keeps save/load a flat list of integers.

/// Partial command carried between two `process_commands` calls (a triangle can straddle DPC_END).
/// The longest command is 22 doublewords, i.e. 44 words.
pub const MAX_PARTIAL_WORDS: usize = 44;

pub const TMEM_SIZE: usize = 4096;

#[derive(Clone)]
pub struct State {
    /// Texture memory, bytes in N64 order (a 64-bit TMEM word is 8 consecutive bytes).
    pub tmem: Box<[u8; TMEM_SIZE]>,
    /// SET_TILE words, indexed by tile number.
    pub tiles: [[u32; 2]; 8],
    /// SET_TILE_SIZE words, indexed by tile number.
    pub tile_sizes: [[u32; 2]; 8],
    pub other_modes: [u32; 2],
    pub combine: [u32; 2],
    pub fill_color: u32,
    pub fog_color: u32,
    pub blend_color: u32,
    pub prim_color: u32,
    pub env_color: u32,
    pub prim_depth: u32,
    pub key_gb: u32,
    pub key_r: u32,
    pub convert: u32,
    pub scissor: [u32; 2],
    pub color_image: [u32; 2],
    pub z_image: u32,
    pub texture_image: [u32; 2],
    /// CPU cycle at which the RDP finishes its queued work (`rdp_device.busy_until`).
    pub busy_until: u64,
    /// Words of the command that did not fit before DPC_END.
    pub partial: [u32; MAX_PARTIAL_WORDS],
    pub partial_len: usize,
    /// When set, drawing commands run (so timing and state stay right) but write no pixels.
    /// Not part of the saved state.
    pub skip_draw: bool,
}

impl Default for State {
    fn default() -> Self {
        Self {
            tmem: Box::new([0; TMEM_SIZE]),
            tiles: [[0; 2]; 8],
            tile_sizes: [[0; 2]; 8],
            other_modes: [0; 2],
            combine: [0; 2],
            fill_color: 0,
            fog_color: 0,
            blend_color: 0,
            prim_color: 0,
            env_color: 0,
            prim_depth: 0,
            key_gb: 0,
            key_r: 0,
            convert: 0,
            scissor: [0; 2],
            color_image: [0; 2],
            z_image: 0,
            texture_image: [0; 2],
            busy_until: 0,
            partial: [0; MAX_PARTIAL_WORDS],
            partial_len: 0,
            skip_draw: false,
        }
    }
}

/// Number of `u32` values between TMEM and `busy_until`, in `State::save`'s order: tiles,
/// tile sizes, other modes, combine, five colours, four misc registers, scissor, colour image,
/// Z image, texture image, the partial length and the partial command.
const WORDS_BEFORE_BUSY: usize = 2 * 8 * 2 + 2 + 2 + 5 + 4 + 2 + 2 + 1 + 2 + 1 + MAX_PARTIAL_WORDS;
/// Size of the serialised state: TMEM, the `u32` registers, then `busy_until` as a `u64`.
pub const STATE_SIZE: usize = TMEM_SIZE + WORDS_BEFORE_BUSY * 4 + 8;

impl State {
    /// Writes the state in the fixed layout `STATE_SIZE`. `out` must be at least that long.
    pub fn save(&self, out: &mut [u8]) {
        out[..TMEM_SIZE].copy_from_slice(&self.tmem[..]);
        let mut w = Writer {
            out: &mut out[TMEM_SIZE..],
            pos: 0,
        };
        for t in &self.tiles {
            w.put_all(t);
        }
        for t in &self.tile_sizes {
            w.put_all(t);
        }
        w.put_all(&self.other_modes);
        w.put_all(&self.combine);
        w.put_all(&[
            self.fill_color,
            self.fog_color,
            self.blend_color,
            self.prim_color,
            self.env_color,
        ]);
        w.put_all(&[self.prim_depth, self.key_gb, self.key_r, self.convert]);
        w.put_all(&self.scissor);
        w.put_all(&self.color_image);
        w.put_all(&[self.z_image]);
        w.put_all(&self.texture_image);
        w.put_all(&[self.partial_len as u32]);
        w.put_all(&self.partial);
        let busy_at = TMEM_SIZE + WORDS_BEFORE_BUSY * 4;
        out[busy_at..busy_at + 8].copy_from_slice(&self.busy_until.to_le_bytes());
    }

    /// Reads a state written by `save`. Returns false (and leaves `self` alone) on a short buffer.
    pub fn load(&mut self, input: &[u8]) -> bool {
        if input.len() < STATE_SIZE {
            return false;
        }
        self.tmem.copy_from_slice(&input[..TMEM_SIZE]);
        let mut r = Reader {
            input: &input[TMEM_SIZE..],
            pos: 0,
        };
        for t in &mut self.tiles {
            r.get_all(t);
        }
        for t in &mut self.tile_sizes {
            r.get_all(t);
        }
        r.get_all(&mut self.other_modes);
        r.get_all(&mut self.combine);
        let mut colors = [0u32; 5];
        r.get_all(&mut colors);
        [
            self.fill_color,
            self.fog_color,
            self.blend_color,
            self.prim_color,
            self.env_color,
        ] = colors;
        let mut misc = [0u32; 4];
        r.get_all(&mut misc);
        [self.prim_depth, self.key_gb, self.key_r, self.convert] = misc;
        r.get_all(&mut self.scissor);
        r.get_all(&mut self.color_image);
        let mut z = [0u32; 1];
        r.get_all(&mut z);
        self.z_image = z[0];
        r.get_all(&mut self.texture_image);
        let mut len = [0u32; 1];
        r.get_all(&mut len);
        self.partial_len = (len[0] as usize).min(MAX_PARTIAL_WORDS);
        r.get_all(&mut self.partial);
        let busy_at = TMEM_SIZE + WORDS_BEFORE_BUSY * 4;
        let mut busy = [0u8; 8];
        busy.copy_from_slice(&input[busy_at..busy_at + 8]);
        self.busy_until = u64::from_le_bytes(busy);
        true
    }
}

struct Writer<'a> {
    out: &'a mut [u8],
    pos: usize,
}

impl Writer<'_> {
    fn put_all(&mut self, values: &[u32]) {
        for v in values {
            self.out[self.pos..self.pos + 4].copy_from_slice(&v.to_le_bytes());
            self.pos += 4;
        }
    }
}

struct Reader<'a> {
    input: &'a [u8],
    pos: usize,
}

impl Reader<'_> {
    fn get_all(&mut self, values: &mut [u32]) {
        for v in values {
            let mut b = [0u8; 4];
            b.copy_from_slice(&self.input[self.pos..self.pos + 4]);
            *v = u32::from_le_bytes(b);
            self.pos += 4;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn save_then_load_round_trips() {
        let mut a = State::default();
        a.tmem[100] = 0xAB;
        a.tiles[3] = [0x1234, 0x5678];
        a.tile_sizes[7] = [9, 10];
        a.other_modes = [1, 2];
        a.combine = [3, 4];
        a.fill_color = 0xDEAD_BEEF;
        a.env_color = 0x0102_0304;
        a.prim_depth = 77;
        a.scissor = [5, 6];
        a.color_image = [7, 8];
        a.z_image = 0x42;
        a.texture_image = [11, 12];
        a.busy_until = 0x1_0000_0001;
        a.partial[0] = 0xCAFE;
        a.partial_len = 2;
        let mut buf = vec![0u8; STATE_SIZE];
        a.save(&mut buf);
        let mut b = State::default();
        assert!(b.load(&buf));
        assert_eq!(b.tmem[100], 0xAB);
        assert_eq!(b.tiles[3], [0x1234, 0x5678]);
        assert_eq!(b.tile_sizes[7], [9, 10]);
        assert_eq!(b.fill_color, 0xDEAD_BEEF);
        assert_eq!(b.env_color, 0x0102_0304);
        assert_eq!(b.prim_depth, 77);
        assert_eq!(b.z_image, 0x42);
        assert_eq!(b.texture_image, [11, 12]);
        assert_eq!(b.busy_until, 0x1_0000_0001);
        assert_eq!(b.partial[0], 0xCAFE);
        assert_eq!(b.partial_len, 2);
    }

    #[test]
    fn short_buffer_is_rejected() {
        let mut s = State::default();
        assert!(!s.load(&[0u8; 16]));
    }
}
