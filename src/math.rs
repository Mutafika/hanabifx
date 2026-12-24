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

/// 床を見下ろす角度: 床の奥行きが、 画面の縦にどれだけ写るか。
pub const TILT: f32 = 0.34;

/// 床の上の (右、 上、 手前) を、 画面の位置にする。
pub fn on_floor(foot: (f32, f32), [right, up, near]: Vec3) -> Vec3 {
    [foot.0 + right, foot.1 - up + near * TILT, near * (1.0 - TILT)]
}

/// 出した所と、 そこを動かさずに全体を大きくする倍率 (設定の Size)。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Zoom {
    pub around: (f32, f32),
    pub size: f32,
}

impl Zoom {
    /// 設定ファイルに 0 や負の値が書かれていても、 描ける大きさにする。
    const SMALLEST: f32 = 0.05;

    pub fn new(around: (f32, f32), size: f32) -> Self {
        Self { around, size: size.max(Self::SMALLEST) }
    }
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

    /// `zoom.around` が同じ所に写ったまま、 位置も長さも `zoom.size` 倍になる換算。
    pub fn zoomed(&self, Zoom { around, size }: Zoom) -> Self {
        let shift = |around: f32, center: f32| around - (around - center) / size;
        Self { center: (shift(around.0, self.center.0), shift(around.1, self.center.1)), per_px: self.per_px * size }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn 出した所は動かず_そこからの距離だけが伸びる() {
        let to = ToWorld { center: (640.0, 400.0), per_px: 0.1 };
        let big = to.zoomed(Zoom::new((100.0, 700.0), 2.0));
        let near = |a: Vec3, b: Vec3| assert!(length(sub(a, b)) < 1e-3, "{a:?} {b:?}");
        near(big.point([100.0, 700.0, 0.0]), to.point([100.0, 700.0, 0.0]));
        near(big.point([130.0, 690.0, 5.0]), to.point([160.0, 680.0, 10.0]));
        near(big.vector([1.0, 2.0, 3.0]), to.vector([2.0, 4.0, 6.0]));
        assert!(to.zoomed(Zoom::new((0.0, 0.0), 0.0)).center.0.is_finite(), "0 でも壊れない");
    }
}
