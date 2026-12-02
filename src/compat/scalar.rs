// Portable scalar stand-in for the SSE2/SSSE3/SSE4.1 subset used by the RSP vector unit.
//
// It is used on targets that have neither SSE nor NEON (PowerPC "Espresso" in the Wii U).
// The register is a plain `u128` value. Lane 0 is the least significant lane, exactly as on x86,
// so the code written against the x86 intrinsics (and the `u128` <-> `__m128i` conversions done
// when loading, storing and saving state) behaves the same on little and big endian hosts.
//
// This file is `include!`d next to the code that uses it, so it must not use `use` items that
// could clash with the surrounding module.

#[derive(Copy, Clone, Default, PartialEq, Eq)]
#[repr(transparent)]
#[allow(non_camel_case_types, dead_code)]
pub struct __m128i(pub u128);

#[inline(always)]
fn lanes8(a: __m128i) -> [u8; 16] {
    a.0.to_le_bytes()
}

#[inline(always)]
fn from_lanes8(l: [u8; 16]) -> __m128i {
    __m128i(u128::from_le_bytes(l))
}

#[inline(always)]
fn lanes16(a: __m128i) -> [u16; 8] {
    core::array::from_fn(|i| (a.0 >> (16 * i)) as u16)
}

#[inline(always)]
fn from_lanes16(l: [u16; 8]) -> __m128i {
    let mut v = 0u128;
    for (i, x) in l.iter().enumerate() {
        v |= (*x as u128) << (16 * i);
    }
    __m128i(v)
}

#[inline(always)]
fn map16(a: __m128i, f: impl Fn(u16) -> u16) -> __m128i {
    let l = lanes16(a);
    from_lanes16(core::array::from_fn(|i| f(l[i])))
}

#[inline(always)]
fn zip16(a: __m128i, b: __m128i, f: impl Fn(u16, u16) -> u16) -> __m128i {
    let (la, lb) = (lanes16(a), lanes16(b));
    from_lanes16(core::array::from_fn(|i| f(la[i], lb[i])))
}

#[inline(always)]
fn mask16(cond: bool) -> u16 {
    if cond { 0xFFFF } else { 0 }
}

#[inline(always)]
pub unsafe fn _mm_setzero_si128() -> __m128i {
    __m128i(0)
}

#[inline(always)]
#[allow(clippy::too_many_arguments)]
pub unsafe fn _mm_set_epi8(
    e15: i8,
    e14: i8,
    e13: i8,
    e12: i8,
    e11: i8,
    e10: i8,
    e9: i8,
    e8: i8,
    e7: i8,
    e6: i8,
    e5: i8,
    e4: i8,
    e3: i8,
    e2: i8,
    e1: i8,
    e0: i8,
) -> __m128i {
    from_lanes8([
        e0 as u8, e1 as u8, e2 as u8, e3 as u8, e4 as u8, e5 as u8, e6 as u8, e7 as u8, e8 as u8,
        e9 as u8, e10 as u8, e11 as u8, e12 as u8, e13 as u8, e14 as u8, e15 as u8,
    ])
}

#[inline(always)]
#[allow(clippy::too_many_arguments)]
pub unsafe fn _mm_set_epi16(
    e7: i16,
    e6: i16,
    e5: i16,
    e4: i16,
    e3: i16,
    e2: i16,
    e1: i16,
    e0: i16,
) -> __m128i {
    from_lanes16([
        e0 as u16, e1 as u16, e2 as u16, e3 as u16, e4 as u16, e5 as u16, e6 as u16, e7 as u16,
    ])
}

#[inline(always)]
pub unsafe fn _mm_set1_epi8(a: i8) -> __m128i {
    from_lanes8([a as u8; 16])
}

#[inline(always)]
pub unsafe fn _mm_set1_epi16(a: i16) -> __m128i {
    from_lanes16([a as u16; 8])
}

#[inline(always)]
pub unsafe fn _mm_set1_epi32(a: i32) -> __m128i {
    let w = a as u32 as u128;
    __m128i(w | (w << 32) | (w << 64) | (w << 96))
}

#[inline(always)]
pub unsafe fn _mm_movemask_epi8(a: __m128i) -> i32 {
    let l = lanes8(a);
    let mut m = 0i32;
    for (i, b) in l.iter().enumerate() {
        m |= ((*b >> 7) as i32) << i;
    }
    m
}

#[inline(always)]
pub unsafe fn _mm_shuffle_epi8(a: __m128i, b: __m128i) -> __m128i {
    let (la, lb) = (lanes8(a), lanes8(b));
    from_lanes8(core::array::from_fn(|i| {
        if lb[i] & 0x80 != 0 {
            0
        } else {
            la[(lb[i] & 0x0F) as usize]
        }
    }))
}

#[inline(always)]
pub unsafe fn _mm_packs_epi16(a: __m128i, b: __m128i) -> __m128i {
    let (la, lb) = (lanes16(a), lanes16(b));
    let sat = |x: u16| (x as i16).clamp(-128, 127) as i8 as u8;
    from_lanes8(core::array::from_fn(|i| {
        if i < 8 { sat(la[i]) } else { sat(lb[i - 8]) }
    }))
}

#[inline(always)]
pub unsafe fn _mm_packs_epi32(a: __m128i, b: __m128i) -> __m128i {
    let word = |v: u128, i: usize| (v >> (32 * i)) as u32 as i32;
    let sat = |x: i32| x.clamp(-32768, 32767) as i16 as u16;
    from_lanes16(core::array::from_fn(|i| {
        if i < 4 {
            sat(word(a.0, i))
        } else {
            sat(word(b.0, i - 4))
        }
    }))
}

#[inline(always)]
pub unsafe fn _mm_cmpeq_epi8(a: __m128i, b: __m128i) -> __m128i {
    let (la, lb) = (lanes8(a), lanes8(b));
    from_lanes8(core::array::from_fn(|i| if la[i] == lb[i] { 0xFF } else { 0 }))
}

#[inline(always)]
pub unsafe fn _mm_cmpeq_epi16(a: __m128i, b: __m128i) -> __m128i {
    zip16(a, b, |x, y| mask16(x == y))
}

#[inline(always)]
pub unsafe fn _mm_cmpgt_epi16(a: __m128i, b: __m128i) -> __m128i {
    zip16(a, b, |x, y| mask16((x as i16) > (y as i16)))
}

#[inline(always)]
pub unsafe fn _mm_cmplt_epi16(a: __m128i, b: __m128i) -> __m128i {
    zip16(a, b, |x, y| mask16((x as i16) < (y as i16)))
}

#[inline(always)]
pub unsafe fn _mm_and_si128(a: __m128i, b: __m128i) -> __m128i {
    __m128i(a.0 & b.0)
}

#[inline(always)]
pub unsafe fn _mm_andnot_si128(a: __m128i, b: __m128i) -> __m128i {
    __m128i(!a.0 & b.0)
}

#[inline(always)]
pub unsafe fn _mm_or_si128(a: __m128i, b: __m128i) -> __m128i {
    __m128i(a.0 | b.0)
}

#[inline(always)]
pub unsafe fn _mm_xor_si128(a: __m128i, b: __m128i) -> __m128i {
    __m128i(a.0 ^ b.0)
}

#[inline(always)]
pub unsafe fn _mm_add_epi16(a: __m128i, b: __m128i) -> __m128i {
    zip16(a, b, |x, y| x.wrapping_add(y))
}

#[inline(always)]
pub unsafe fn _mm_sub_epi16(a: __m128i, b: __m128i) -> __m128i {
    zip16(a, b, |x, y| x.wrapping_sub(y))
}

#[inline(always)]
pub unsafe fn _mm_adds_epi16(a: __m128i, b: __m128i) -> __m128i {
    zip16(a, b, |x, y| (x as i16).saturating_add(y as i16) as u16)
}

#[inline(always)]
pub unsafe fn _mm_subs_epi16(a: __m128i, b: __m128i) -> __m128i {
    zip16(a, b, |x, y| (x as i16).saturating_sub(y as i16) as u16)
}

#[inline(always)]
pub unsafe fn _mm_adds_epu16(a: __m128i, b: __m128i) -> __m128i {
    zip16(a, b, |x, y| x.saturating_add(y))
}

#[inline(always)]
pub unsafe fn _mm_subs_epu16(a: __m128i, b: __m128i) -> __m128i {
    zip16(a, b, |x, y| x.saturating_sub(y))
}

#[inline(always)]
pub unsafe fn _mm_mullo_epi16(a: __m128i, b: __m128i) -> __m128i {
    zip16(a, b, |x, y| x.wrapping_mul(y))
}

#[inline(always)]
pub unsafe fn _mm_mulhi_epi16(a: __m128i, b: __m128i) -> __m128i {
    zip16(a, b, |x, y| (((x as i16 as i32) * (y as i16 as i32)) >> 16) as u16)
}

#[inline(always)]
pub unsafe fn _mm_mulhi_epu16(a: __m128i, b: __m128i) -> __m128i {
    zip16(a, b, |x, y| (((x as u32) * (y as u32)) >> 16) as u16)
}

#[inline(always)]
pub unsafe fn _mm_min_epi16(a: __m128i, b: __m128i) -> __m128i {
    zip16(a, b, |x, y| (x as i16).min(y as i16) as u16)
}

#[inline(always)]
pub unsafe fn _mm_max_epi16(a: __m128i, b: __m128i) -> __m128i {
    zip16(a, b, |x, y| (x as i16).max(y as i16) as u16)
}

#[inline(always)]
pub unsafe fn _mm_slli_epi16(a: __m128i, imm: i32) -> __m128i {
    if !(0..16).contains(&imm) {
        return __m128i(0);
    }
    map16(a, |x| x << imm)
}

#[inline(always)]
pub unsafe fn _mm_srli_epi16(a: __m128i, imm: i32) -> __m128i {
    if !(0..16).contains(&imm) {
        return __m128i(0);
    }
    map16(a, |x| x >> imm)
}

#[inline(always)]
pub unsafe fn _mm_srai_epi16(a: __m128i, imm: i32) -> __m128i {
    let s = if (0..16).contains(&imm) { imm } else { 15 };
    map16(a, |x| ((x as i16) >> s) as u16)
}

#[inline(always)]
pub unsafe fn _mm_unpacklo_epi16(a: __m128i, b: __m128i) -> __m128i {
    let (la, lb) = (lanes16(a), lanes16(b));
    from_lanes16(core::array::from_fn(|i| {
        if i % 2 == 0 { la[i / 2] } else { lb[i / 2] }
    }))
}

#[inline(always)]
pub unsafe fn _mm_unpackhi_epi16(a: __m128i, b: __m128i) -> __m128i {
    let (la, lb) = (lanes16(a), lanes16(b));
    from_lanes16(core::array::from_fn(|i| {
        if i % 2 == 0 {
            la[4 + i / 2]
        } else {
            lb[4 + i / 2]
        }
    }))
}

#[inline(always)]
pub unsafe fn _mm_blendv_epi8(a: __m128i, b: __m128i, mask: __m128i) -> __m128i {
    let (la, lb, lm) = (lanes8(a), lanes8(b), lanes8(mask));
    from_lanes8(core::array::from_fn(|i| {
        if lm[i] & 0x80 != 0 { lb[i] } else { la[i] }
    }))
}

#[inline(always)]
pub unsafe fn _mm_insert_epi16(a: __m128i, i: i32, imm: i32) -> __m128i {
    let shift = 16 * (imm & 7) as u32;
    __m128i((a.0 & !(0xFFFFu128 << shift)) | (((i as u16) as u128) << shift))
}

#[inline(always)]
pub unsafe fn _mm_extract_epi16(a: __m128i, imm: i32) -> i32 {
    ((a.0 >> (16 * (imm & 7) as u32)) as u16) as i32
}

#[inline(always)]
pub unsafe fn _mm_insert_epi32(a: __m128i, i: i32, imm: i32) -> __m128i {
    let shift = 32 * (imm & 3) as u32;
    __m128i((a.0 & !(0xFFFF_FFFFu128 << shift)) | (((i as u32) as u128) << shift))
}

#[inline(always)]
pub unsafe fn _mm_extract_epi32(a: __m128i, imm: i32) -> i32 {
    (a.0 >> (32 * (imm & 3) as u32)) as u32 as i32
}

#[inline(always)]
pub unsafe fn _mm_insert_epi64(a: __m128i, i: i64, imm: i32) -> __m128i {
    let shift = 64 * (imm & 1) as u32;
    __m128i((a.0 & !((u64::MAX as u128) << shift)) | (((i as u64) as u128) << shift))
}

#[inline(always)]
pub unsafe fn _mm_extract_epi64(a: __m128i, imm: i32) -> i64 {
    (a.0 >> (64 * (imm & 1) as u32)) as u64 as i64
}
