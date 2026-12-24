//! 粒子のばらつき用の小さな擬似乱数 (LCG)。 見た目を散らすだけなので
//! `rand` クレートは足さない。

#[derive(Default)]
pub struct Rng {
    seed: u32,
}

impl Rng {
    /// 同じ組なら毎回同じ並びになる乱数。
    pub fn seeded(a: u32, b: u32) -> Self {
        let mut rng = Self { seed: a ^ b.wrapping_mul(0x9E37_79B1) };
        rng.next();
        rng
    }

    pub fn next(&mut self) -> u32 {
        self.seed = self.seed.wrapping_mul(1664525).wrapping_add(1013904223);
        self.seed
    }

    /// 0.0..=1.0
    pub fn unit(&mut self) -> f32 {
        ((self.next() >> 8) & 0xFFFF) as f32 / 65535.0
    }

    /// `lo..=hi`
    pub fn range(&mut self, lo: f32, hi: f32) -> f32 {
        lo + (hi - lo) * self.unit()
    }
}
