//! 光る見た目 (花火・稲妻・爆発) の、 光の見せ方。
//!
//! 現像は画面全体で 1 枚まとめて行うので、 設定の違う物が同時に光っている間は均す。

use murakumo::Emitter;

use crate::config::FxParams;
use crate::math::{scale, Zoom};

/// `opacity_3d` の既定 (1.8) で明るさがちょうど 1 になる割り算。
pub const OPACITY_UNIT: f32 = 1.8;

/// 早回しの倍率を決める時の、 `lifetime` の下限 (秒)。
const SHORTEST_S: f32 = 0.05;

/// 出した時の設定を、 それが消えるまで持っていく。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Look {
    /// 明るさの倍率。
    pub gain: f32,
    /// 光の周りのにじみ (1 = 花火の既定)。
    pub glow: f32,
    /// 強い光が白く飛ぶ度合い (0..=1)。
    pub white: f32,
}

/// `at` に出す物の大きさ。 [`Look`] と同じく、 消えるまで持っていく。
pub fn zoom(at: (f32, f32), params: &FxParams) -> Zoom {
    Zoom::new(at, params.size_3d)
}

/// 設定の `lifetime` が、 見た目を作り込んだ長さより短ければ、 動き全体を早回しして収める
/// (形も大きさも変わらず、 速さだけが上がる)。 返すのは、 作り込んだ長さに直した設定と、
/// 時間の進む倍率。 長い方へは延ばさず、 余韻だけが伸びる。
pub fn paced(params: &FxParams) -> (FxParams, f32) {
    let lifetime = params.lifetime.max(params.material.full_s());
    (FxParams { lifetime, ..*params }, lifetime / params.lifetime.max(SHORTEST_S))
}

impl Look {
    pub fn of(params: &FxParams) -> Self {
        Self { gain: params.opacity_3d / OPACITY_UNIT, glow: params.glow_3d, white: params.white_3d }
    }

    /// 数で均した見せ方 (何も無ければ `None`)。
    pub fn mean(looks: impl Iterator<Item = Look>) -> Option<Look> {
        let (sum, n) = looks.fold(([0.0; 3], 0), |([a, b, c], n), l| ([a + l.gain, b + l.glow, c + l.white], n + 1));
        let [gain, glow, white] = sum.map(|v| v / n.max(1) as f32);
        (n > 0).then_some(Look { gain, glow, white })
    }
}

/// 1 つの大きな光を作る、 大きさと明るさの倍率。 1 枚だけだと縁のある円盤に見えるので、
/// 小さく強い物を重ねて、 中心ほど強く、 外へ長く薄れる形にする。
const HALO: [(f32, f32); 4] = [(1.0, 0.05), (0.55, 0.16), (0.28, 0.6), (0.13, 2.2)];

/// `light` を、 縁の見えない大きな光にする。
pub fn halo(light: Emitter) -> impl Iterator<Item = Emitter> {
    HALO.into_iter().map(move |(size, gain)| Emitter {
        head_width: light.head_width * size,
        head_color: scale(light.head_color, gain),
        ..light
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn 大きな光は中心へ行くほど強い() {
        let parts: Vec<_> = halo(Emitter { head_width: 2.0, head_color: [1.0; 3], ..Default::default() }).collect();
        assert_eq!(parts[0].head_width, 2.0, "一番外側が、 頼まれた大きさ");
        assert!(parts.windows(2).all(|p| p[1].head_width < p[0].head_width && p[1].head_color[0] > p[0].head_color[0]));
    }
}
