//! Konumsal, deterministik RNG. Global `rand` / `thread_rng` yok.

/// `hash(seed, x, y, frame) → u64`.
///
/// KARAR: dış crate yok (`sand_core` bağımlılıksız kalsın). Splitmix64
/// finalizer ve wyhash-tarzı çarpanlarla karıştırma. Çapraz yön, renk
/// varyasyonu ve ileride aşınma dahil tüm rastgelelik buradan geçer.
#[inline]
pub fn positional_rand(seed: u64, x: i32, y: i32, frame: u32) -> u64 {
    let mut z = seed
        ^ (x as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15)
        ^ (y as u64)
            .rotate_left(32)
            .wrapping_mul(0xC2B2_AE3D_27D4_EB4F)
        ^ u64::from(frame).wrapping_mul(0x1656_67B1_9E37_79C0);
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

#[cfg(test)]
mod tests {
    use super::positional_rand;

    #[test]
    fn deterministic() {
        assert_eq!(positional_rand(7, 3, -1, 99), positional_rand(7, 3, -1, 99));
    }

    #[test]
    fn mixes_each_axis() {
        let a = positional_rand(1, 0, 0, 0);
        assert_ne!(a, positional_rand(2, 0, 0, 0));
        assert_ne!(a, positional_rand(1, 1, 0, 0));
        assert_ne!(a, positional_rand(1, 0, 1, 0));
        assert_ne!(a, positional_rand(1, 0, 0, 1));
    }
}
