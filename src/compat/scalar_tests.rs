// Tests for compat/scalar.rs. Both files are include!d into one module (see device.rs), so these
// run on any host, not only on the targets that actually use the scalar fallback.

fn reg(lanes: [u16; 8]) -> __m128i {
    from_lanes16(lanes)
}

fn out(a: __m128i) -> [u16; 8] {
    lanes16(a)
}

#[test]
fn lane_zero_is_least_significant() {
    let a = reg([1, 2, 3, 4, 5, 6, 7, 8]);
    assert_eq!(a.0 & 0xFFFF, 1);
    assert_eq!(a.0 >> 112, 8);
    assert_eq!(unsafe { _mm_extract_epi16(a, 7) }, 8);
}

#[test]
fn insert_extract_roundtrip_keeps_other_lanes() {
    let a = reg([1, 2, 3, 4, 5, 6, 7, 8]);
    unsafe {
        assert_eq!(out(_mm_insert_epi16(a, 0xBEEF, 3)), [1, 2, 3, 0xBEEF, 5, 6, 7, 8]);
        let b = _mm_insert_epi32(a, 0x1234_5678, 1);
        assert_eq!(out(b), [1, 2, 0x5678, 0x1234, 5, 6, 7, 8]);
        assert_eq!(_mm_extract_epi32(b, 1), 0x1234_5678);
        // inserting into the upper 64 bits must not clear the lower 64 bits
        let c = _mm_insert_epi64(a, -1, 1);
        assert_eq!(out(c), [1, 2, 3, 4, 0xFFFF, 0xFFFF, 0xFFFF, 0xFFFF]);
        let d = _mm_insert_epi64(a, 0x0102_0304_0506_0708, 0);
        assert_eq!(out(d), [0x0708, 0x0506, 0x0304, 0x0102, 5, 6, 7, 8]);
        assert_eq!(_mm_extract_epi64(d, 0), 0x0102_0304_0506_0708);
    }
}

#[test]
fn saturating_and_wrapping_arithmetic() {
    let a = reg([0x7FFF, 0x8000, 0xFFFF, 1, 0, 0, 0, 0]);
    let b = reg([1, 0xFFFF, 1, 0xFFFF, 0, 0, 0, 0]);
    unsafe {
        assert_eq!(out(_mm_adds_epi16(a, b))[..2], [0x7FFF, 0x8000]);
        assert_eq!(out(_mm_adds_epu16(a, b))[..4], [0x8000, 0xFFFF, 0xFFFF, 0xFFFF]);
        assert_eq!(out(_mm_subs_epu16(b, a))[..4], [0, 0x7FFF, 0, 0xFFFE]);
        assert_eq!(out(_mm_add_epi16(a, b))[..3], [0x8000, 0x7FFF, 0]);
        assert_eq!(out(_mm_subs_epi16(reg([0x8000; 8]), reg([1; 8]))), [0x8000; 8]);
    }
}

#[test]
fn multiplies() {
    let a = reg([0xFFFF, 0x8000, 3, 0, 0, 0, 0, 0]);
    let b = reg([0xFFFF, 0x8000, 4, 0, 0, 0, 0, 0]);
    unsafe {
        assert_eq!(out(_mm_mullo_epi16(a, b))[..3], [1, 0, 12]);
        // signed: (-1 * -1) >> 16 = 0, (-32768 * -32768) >> 16 = 0x4000
        assert_eq!(out(_mm_mulhi_epi16(a, b))[..3], [0, 0x4000, 0]);
        // unsigned: 0xFFFF * 0xFFFF >> 16 = 0xFFFE
        assert_eq!(out(_mm_mulhi_epu16(a, b))[..3], [0xFFFE, 0x4000, 0]);
    }
}

#[test]
fn shifts_compares_and_minmax() {
    let a = reg([0x8001, 0x0002, 0xFFFF, 0, 0, 0, 0, 0]);
    unsafe {
        assert_eq!(out(_mm_srli_epi16(a, 1))[..3], [0x4000, 1, 0x7FFF]);
        assert_eq!(out(_mm_srai_epi16(a, 1))[..3], [0xC000, 1, 0xFFFF]);
        assert_eq!(out(_mm_srai_epi16(a, 99))[..3], [0xFFFF, 0, 0xFFFF]);
        assert_eq!(out(_mm_slli_epi16(a, 1))[..3], [2, 4, 0xFFFE]);
        assert_eq!(out(_mm_slli_epi16(a, 16)), [0; 8]);
        let z = _mm_setzero_si128();
        assert_eq!(out(_mm_cmpgt_epi16(a, z))[..3], [0, 0xFFFF, 0]);
        assert_eq!(out(_mm_cmplt_epi16(a, z))[..3], [0xFFFF, 0, 0xFFFF]);
        assert_eq!(out(_mm_cmpeq_epi16(a, a)), [0xFFFF; 8]);
        assert_eq!(out(_mm_min_epi16(a, z))[..3], [0x8001, 0, 0xFFFF]);
        assert_eq!(out(_mm_max_epi16(a, z))[..3], [0, 2, 0]);
    }
}

#[test]
fn pack_unpack_blend_shuffle_movemask() {
    unsafe {
        let a = reg([1, 2, 3, 4, 5, 6, 7, 8]);
        let b = reg([11, 12, 13, 14, 15, 16, 17, 18]);
        assert_eq!(out(_mm_unpacklo_epi16(a, b)), [1, 11, 2, 12, 3, 13, 4, 14]);
        assert_eq!(out(_mm_unpackhi_epi16(a, b)), [5, 15, 6, 16, 7, 17, 8, 18]);

        // packs_epi32: low half from a, high half from b, saturated to i16
        let wa = _mm_set1_epi32(100_000);
        let wb = _mm_set1_epi32(-100_000);
        let packed = [0x7FFF, 0x7FFF, 0x7FFF, 0x7FFF, 0x8000, 0x8000, 0x8000, 0x8000];
        assert_eq!(out(_mm_packs_epi32(wa, wb)), packed);

        // blendv picks b where the mask byte has its top bit set
        let mask = from_lanes8([0x80, 0, 0x80, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0xFF]);
        let blended = lanes8(_mm_blendv_epi8(_mm_set1_epi8(1), _mm_set1_epi8(2), mask));
        assert_eq!((blended[0], blended[1], blended[2], blended[15]), (2, 1, 2, 2));

        // shuffle: index 0x80 zeroes, otherwise low nibble selects a source byte
        let src = from_lanes8(core::array::from_fn(|i| i as u8 + 10));
        let idx = from_lanes8([15, 0x80, 3, 3, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
        assert_eq!(lanes8(_mm_shuffle_epi8(src, idx))[..4], [25, 0, 13, 13]);

        // movemask collects each byte's top bit into bit i
        assert_eq!(_mm_movemask_epi8(mask), 0b1000_0000_0000_0101);
        assert_eq!(_mm_movemask_epi8(_mm_set1_epi8(-1)), 0xFFFF);

        // set_epi8 puts its last argument in lane 0, like x86
        let s = _mm_set_epi8(15, 14, 13, 12, 11, 10, 9, 8, 7, 6, 5, 4, 3, 2, 1, 0);
        assert_eq!(lanes8(s), core::array::from_fn::<u8, 16, _>(|i| i as u8));
        assert_eq!(out(_mm_set_epi16(7, 6, 5, 4, 3, 2, 1, 0)), [0, 1, 2, 3, 4, 5, 6, 7]);
    }
}
