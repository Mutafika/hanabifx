//! 動きと色の計算で使う小さな道具。

pub type Vec3 = [f32; 3];

pub fn add(a: Vec3, b: Vec3) -> Vec3 {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}

pub fn sub(a: Vec3, b: Vec3) -> Vec3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

pub fn scale(v: Vec3, k: f32) -> Vec3 {
    v.map(|c| c * k)
}

pub fn mix(a: Vec3, b: Vec3, t: f32) -> Vec3 {
    add(scale(a, 1.0 - t), scale(b, t))
}

pub fn length(v: Vec3) -> f32 {
    v.iter().map(|c| c * c).sum::<f32>().sqrt()
}

pub fn smoothstep(lo: f32, hi: f32, x: f32) -> f32 {
    let t = ((x - lo) / (hi - lo)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// 2 つの数から決まる 0..1 の乱数 (同じ組なら毎回同じ)。
pub fn hash(a: u32, b: u32) -> f32 {
    let mut h = a.wrapping_mul(0x9E37_79B1) ^ b.wrapping_mul(0x85EB_CA77);
    h = (h ^ (h >> 15)).wrapping_mul(0x2C1B_3C6D);
    h = (h ^ (h >> 12)).wrapping_mul(0x297A_2D39);
    ((h ^ (h >> 15)) >> 8) as f32 / (1 << 24) as f32
}

/// 論理 px (左上原点、 y は下向き、 z は手前が正) から world への換算。
#[derive(Clone, Copy)]
pub struct ToWorld {
    /// world の原点に来る点 (画面の中央)。
    pub center: (f32, f32),
    pub per_px: f32,
}

impl ToWorld {
    pub fn point(&self, [x, y, z]: Vec3) -> Vec3 {
        self.vector([x - self.center.0, y - self.center.1, z])
    }

    /// 向きと長さだけの量。 world は y が上向き。
    pub fn vector(&self, [x, y, z]: Vec3) -> Vec3 {
        scale([x, -y, z], self.per_px)
    }
}
