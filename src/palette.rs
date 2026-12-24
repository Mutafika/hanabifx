//! パレットから粒子 1 個の色を選ぶ。 2D 粒子 / 3D マテリアル / 花火で共通。

use crate::config::FxPalette;
use crate::math::{scale, Vec3};
use crate::rng::Rng;
use sabitori::Color;

/// `i` = 粒子の番号、 `t` = 全体の中の位置 (0..=1、 Rainbow の色相)、
/// `seed` = 発ごとに変わる乱数。
pub fn pick_color(palette: FxPalette, i: usize, t: f32, seed: u32) -> Color {
    match palette {
        FxPalette::Default => {
            let idx = (i + (seed >> 24) as usize) % 5;
            match idx {
                0 => Color::new(1.00, 0.45, 0.55, 1.0),
                1 => Color::new(0.40, 0.90, 0.55, 1.0),
                2 => Color::new(0.45, 0.65, 1.00, 1.0),
                3 => Color::new(1.00, 0.75, 0.30, 1.0),
                _ => Color::new(0.85, 0.60, 1.00, 1.0),
            }
        }
        FxPalette::Mono => Color::new(1.0, 1.0, 1.0, 1.0),
        FxPalette::Pastel => match i % 5 {
            0 => Color::new(0.98, 0.78, 0.86, 1.0),
            1 => Color::new(0.82, 0.94, 0.88, 1.0),
            2 => Color::new(0.85, 0.88, 0.97, 1.0),
            3 => Color::new(0.98, 0.92, 0.78, 1.0),
            _ => Color::new(0.90, 0.84, 0.96, 1.0),
        },
        FxPalette::Neon => match i % 5 {
            0 => Color::new(1.0, 0.10, 0.55, 1.0),
            1 => Color::new(0.10, 1.0, 0.60, 1.0),
            2 => Color::new(0.20, 0.60, 1.0, 1.0),
            3 => Color::new(1.0, 0.85, 0.05, 1.0),
            _ => Color::new(0.75, 0.20, 1.0, 1.0),
        },
        FxPalette::Rainbow => hsv_to_rgb(t, 0.85, 1.0, 1.0),
    }
}

/// 画面用の色 (sRGB) を、 光の足し算や掛け算ができる linear に直す。
pub fn linear(c: Color) -> Vec3 {
    [c.r, c.g, c.b].map(|v| v.powf(2.2))
}

/// 淡い色を、 光る物らしい濃さにする。 灰色は灰色のまま。
pub fn vivid(c: Vec3) -> Vec3 {
    const SATURATION: f32 = 1.7;
    let gray = (c[0] + c[1] + c[2]) / 3.0;
    let boosted = c.map(|v| (gray + (v - gray) * SATURATION).max(0.0));
    scale(boosted, 1.0 / boosted.iter().copied().fold(1e-3, f32::max))
}

/// 光や煙や液体に付ける色 (linear)。 既定のパレットなら `None` (その物の元の色を使う)。
pub fn ink(palette: FxPalette, r: &mut Rng) -> Option<Vec3> {
    (palette != FxPalette::Default).then(|| vivid(linear(pick_color(palette, r.next() as usize % 5, r.unit(), 0))))
}

/// 色相 (0..=1)・彩度・明度から。
pub fn hsv(h: f32, s: f32, v: f32) -> Color {
    hsv_to_rgb(h, s, v, 1.0)
}

fn hsv_to_rgb(h: f32, s: f32, v: f32, a: f32) -> Color {
    let h6 = (h.fract() * 6.0 + 6.0) % 6.0;
    let c = v * s;
    let x = c * (1.0 - (h6 % 2.0 - 1.0).abs());
    let m = v - c;
    let (r, g, b) = match h6 as u32 {
        0 => (c, x, 0.0),
        1 => (x, c, 0.0),
        2 => (0.0, c, x),
        3 => (0.0, x, c),
        4 => (x, 0.0, c),
        _ => (c, 0.0, x),
    };
    Color::new(r + m, g + m, b + m, a)
}
