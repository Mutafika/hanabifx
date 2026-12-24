//! シャボン玉: 続けて吹き出され、 膨らみながら揺れ、 風に流されて昇り、 膜が薄くなって
//! 割れる。
//!
//! ここが持つのは 1 個ごとの動きだけ。 膜の色・映り込み・割れ方・飛沫は murakumo の
//! `SoapPass` が描く。 座標は花火と同じ論理 px (左上原点、 y は下向き、 z は手前が正)。

use murakumo::SoapBubble;

use crate::config::{FxPalette, FxParams};
use crate::look::{paced, zoom, OPACITY_UNIT};
use crate::math::{ToWorld, Vec3, Zoom};
use crate::palette::{linear, pick_color};
use crate::rng::Rng;

/// 同時に浮かべる数。 超えたら古い方から消す。
const MAX_BUBBLES: usize = 240;
/// 半径 (px)。 小さい玉が多く、 大きい玉はたまに混ざる (`乱数 ^ SMALL_BIAS`)。
const RADIUS_PX: (f32, f32) = (8.0, 46.0);
const SMALL_BIAS: f32 = 2.0;
/// 1 回ぶんを吹き終えるまで (秒)。 最初の 1 個はすぐ出る。
const BLOW_S: f32 = 0.40;
/// 膨らみきるまで (秒) と、 出てきた時の大きさ (膨らみきった時を 1 として)。
const GROW_S: f32 = 0.22;
const NEWBORN: f32 = 0.3;

/// `params.speed` に掛けて、 吹き出す勢いにする倍率。 空気の抵抗ですぐ止まるので大きめ。
const PUFF: f32 = 2.6;
const PUFF_JITTER: (f32, f32) = (0.35, 1.15);
/// 空気抵抗 (1/s)。 半径 `DRAG_RADIUS_PX` の玉での値で、 小さい玉ほど早く止まる。
const DRAG: f32 = 2.2;
const DRAG_RADIUS_PX: f32 = 24.0;
/// 空気抵抗の倍率の範囲。
const DRAG_SCALE: (f32, f32) = (0.7, 2.0);
/// `params.gravity` (負なら上向き) に掛けて、 漂う速さ (px/s) にする時間。
const DRIFT_S: f32 = 0.6;
const DRIFT_JITTER: (f32, f32) = (0.6, 1.35);
/// 風で左右と奥行きに揺れる速さ (px/s) と、 その周期の速さ (rad/s)。
const SWAY_PX_S: f32 = 24.0;
const SWAY_RATE: (f32, f32) = (1.1, 2.4);
/// 出てくる所の奥行きの幅 (px)。
const DEPTH_PX: f32 = 50.0;

const LIFE_JITTER: (f32, f32) = (0.6, 1.2);
/// 膜の厚さ (nm): 吹いた直後 → 割れる直前。 水が落ちて薄くなり、 上から色が消えていく。
const THICKNESS_NM: (f32, f32) = (980.0, 330.0);
const THICKNESS_JITTER: (f32, f32) = (0.8, 1.2);
/// 形の揺れ (半径に対する比): 吹いた直後の大きさ、 収まる速さ (1/s)、 漂う間に残る分。
const WOBBLE: f32 = 0.11;
const WOBBLE_CALM: f32 = 1.9;
const WOBBLE_IDLE: f32 = 0.010;
/// 既定以外のパレットの色を、 どれだけ膜に乗せるか。
const TINT: f32 = 0.65;

struct Bubble {
    pos: Vec3,
    vel: Vec3,
    /// 風が無い時に落ち着く速さ (px/s、 下向きが正)。
    drift: f32,
    drag: f32,
    /// 風の揺れの (速さ, ずれ)。
    sway: (f32, f32),
    radius_px: f32,
    /// 出てきてからの時間。 負ならまだ吹かれていない。
    age: f32,
    /// 時間の進む倍率。
    pace: f32,
    /// 割れるまでの長さ。
    life: f32,
    thickness: f32,
    tint: Vec3,
    opacity: f32,
    zoom: Zoom,
    seed: u32,
}

impl Bubble {
    fn popped_s(&self) -> f32 {
        self.age - self.life
    }

    fn gone(&self) -> bool {
        self.popped_s() >= SoapBubble::GONE_S
    }

    fn tick(&mut self, dt: f32) {
        let dt = dt * self.pace;
        let before = self.age;
        self.age += dt;
        // 出てくる前と、 割れた後は動かない。
        let moving = self.age.min(self.life) - before.max(0.0);
        if moving <= 0.0 {
            return;
        }
        let wind = |shift: f32| SWAY_PX_S * (self.age * self.sway.0 + self.sway.1 + shift).sin();
        let target = [wind(0.0), self.drift, wind(2.0)];
        // 抵抗で風の速さに近づく。 dt が大きくても行き過ぎない式。
        let keep = (-self.drag * moving).exp();
        for ((p, v), to) in self.pos.iter_mut().zip(&mut self.vel).zip(target) {
            *v = to + (*v - to) * keep;
            *p += *v * moving;
        }
    }

    fn soap(&self, to: &ToWorld) -> SoapBubble {
        let to = to.zoomed(self.zoom);
        let grown = (self.age / GROW_S).clamp(0.0, 1.0);
        let grown = NEWBORN + (1.0 - NEWBORN) * (1.0 - (1.0 - grown).powi(3));
        let worn = (self.age / self.life).clamp(0.0, 1.0);
        SoapBubble {
            center: to.point(self.pos),
            radius: self.radius_px * grown * to.per_px,
            tint: self.tint,
            opacity: self.opacity,
            age: self.age,
            popped_s: self.popped_s(),
            thickness: self.thickness * (THICKNESS_NM.0 + (THICKNESS_NM.1 - THICKNESS_NM.0) * worn),
            wobble: WOBBLE * (-self.age * WOBBLE_CALM).exp() + WOBBLE_IDLE,
            seed: self.seed,
            ..SoapBubble::default()
        }
    }
}

#[derive(Default)]
pub struct BubbleState {
    bubbles: Vec<Bubble>,
    rng: Rng,
}

impl BubbleState {
    /// `(x, y)` から `params.count` 個を続けて吹く。
    pub fn launch(&mut self, x: f32, y: f32, params: &FxParams) {
        let (params, pace) = &paced(params);
        let count = params.count.max(1) as usize;
        for i in 0..count {
            let r = &mut self.rng;
            let radius_px = RADIUS_PX.0 + (RADIUS_PX.1 - RADIUS_PX.0) * r.unit().powf(SMALL_BIAS);
            let angle = (r.unit() - 0.5) * params.spread.to_radians();
            let speed = params.speed * PUFF * r.range(PUFF_JITTER.0, PUFF_JITTER.1);
            let drag = DRAG * (DRAG_RADIUS_PX / radius_px).clamp(DRAG_SCALE.0, DRAG_SCALE.1);
            self.bubbles.push(Bubble {
                pos: [x, y, r.range(-0.5, 0.5) * DEPTH_PX],
                vel: [angle.sin() * speed, -angle.cos() * speed, r.range(-0.4, 0.4) * speed],
                drift: params.gravity * DRIFT_S * r.range(DRIFT_JITTER.0, DRIFT_JITTER.1),
                drag,
                sway: (r.range(SWAY_RATE.0, SWAY_RATE.1), r.range(0.0, std::f32::consts::TAU)),
                radius_px,
                age: -BLOW_S * i as f32 / count as f32,
                pace: *pace,
                life: params.lifetime * r.range(LIFE_JITTER.0, LIFE_JITTER.1),
                thickness: r.range(THICKNESS_JITTER.0, THICKNESS_JITTER.1),
                tint: tint(params.palette, i, count, r),
                opacity: params.opacity_3d / OPACITY_UNIT,
                zoom: zoom((x, y), params),
                seed: r.next(),
            });
        }
        let over = self.bubbles.len().saturating_sub(MAX_BUBBLES);
        self.bubbles.drain(..over);
    }

    pub fn tick(&mut self, dt: f32) {
        self.bubbles.retain_mut(|b| {
            b.tick(dt);
            !b.gone()
        });
    }

    pub fn is_empty(&self) -> bool {
        self.bubbles.is_empty()
    }

    pub fn clear(&mut self) {
        self.bubbles.clear();
    }

    /// 今見えている玉を `out` に積む。
    pub fn collect(&self, to: &ToWorld, out: &mut Vec<SoapBubble>) {
        out.extend(self.bubbles.iter().filter(|b| b.age >= 0.0).map(|b| b.soap(to)));
    }
}

/// 膜に乗せる色。 既定のパレットでは、 光の干渉の色をそのまま見せる。
fn tint(palette: FxPalette, i: usize, count: usize, rng: &mut Rng) -> Vec3 {
    if palette == FxPalette::Default {
        return [1.0; 3];
    }
    let color = linear(pick_color(palette, i, i as f32 / count as f32, rng.next()));
    color.map(|c| 1.0 + (c - 1.0) * TINT)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::material::FxMaterial;

    const DT: f32 = 1.0 / 60.0;
    const TO: ToWorld = ToWorld { center: (0.0, 0.0), per_px: 1.0 };

    fn params() -> FxParams {
        FxMaterial::BUBBLE.natural()
    }

    fn blown(p: &FxParams, seconds: f32) -> BubbleState {
        let mut s = BubbleState::default();
        s.launch(500.0, 500.0, p);
        for _ in 0..(seconds / DT).round() as usize {
            s.tick(DT);
        }
        s
    }

    fn seen(s: &BubbleState) -> Vec<SoapBubble> {
        let mut out = Vec::new();
        s.collect(&TO, &mut out);
        out
    }

    #[test]
    fn 最初の一個はすぐ出て_残りは続けて出る() {
        assert_eq!(seen(&blown(&params(), 0.0)).len(), 1);
        let half = seen(&blown(&params(), BLOW_S * 0.5)).len();
        assert!((5..=8).contains(&half), "{half}");
        assert_eq!(seen(&blown(&params(), BLOW_S)).len(), 12);
    }

    #[test]
    fn 大きさはばらばらで_小さい方が多い() {
        let s = blown(&FxParams { count: 200, ..params() }, 0.0);
        let mut r: Vec<f32> = s.bubbles.iter().map(|b| b.radius_px).collect();
        r.sort_by(f32::total_cmp);
        assert!(r[0] < 10.0 && r[199] > 40.0, "{} 〜 {}", r[0], r[199]);
        assert!(r[100] < (RADIUS_PX.0 + RADIUS_PX.1) / 2.0, "真ん中の大きさ {}", r[100]);
    }

    #[test]
    fn 勢いはすぐ止まり_その後はゆっくり昇る() {
        let p = FxParams { lifetime: 10.0, ..params() };
        let mean_y = |s: f32| {
            let b = blown(&p, s).bubbles;
            b.iter().map(|b| b.pos[1]).sum::<f32>() / b.len() as f32
        };
        let (a, b, c) = (mean_y(2.0), mean_y(3.0), mean_y(4.0));
        assert!((a - b) > 40.0 && (a - b) < 120.0, "1 秒に昇る高さ {}", a - b);
        assert!(((a - b) - (b - c)).abs() < 20.0, "加速し続けない");
        // 1 回で長く進めても、 行き過ぎて飛んでいかない。
        let mut lag = BubbleState::default();
        lag.launch(500.0, 500.0, &p);
        lag.tick(3.0);
        assert!(lag.bubbles.iter().all(|b| b.pos.iter().all(|v| v.is_finite() && v.abs() < 3000.0)));
    }

    #[test]
    fn 縮まずに割れて_飛沫まで消えたら無くなる() {
        let p = params();
        let s = blown(&p, p.lifetime);
        let (popped, whole): (Vec<_>, Vec<_>) = seen(&s).into_iter().partition(|b| b.popped_s >= 0.0);
        assert!(!popped.is_empty() && !whole.is_empty(), "割れる時刻はばらつく {} / {}", popped.len(), whole.len());
        for b in s.bubbles.iter().filter(|b| b.age > GROW_S) {
            assert!((b.soap(&TO).radius - b.radius_px).abs() < 1e-3, "割れる時も元の大きさ");
        }
        let end = p.lifetime * LIFE_JITTER.1 + SoapBubble::GONE_S + BLOW_S + DT;
        assert!(blown(&p, end).is_empty());
    }

    #[test]
    fn 膜は時間とともに薄くなる() {
        let p = FxParams { count: 1, ..params() };
        let thickness = |s: f32| seen(&blown(&p, s))[0].thickness;
        assert!(thickness(0.0) > thickness(0.6) && thickness(0.6) > thickness(1.1));
    }

    #[test]
    fn 既定のパレットは膜の色のまま_ほかは色が乗る() {
        let tints = |palette| seen(&blown(&FxParams { palette, ..params() }, BLOW_S)).iter().map(|b| b.tint).collect::<Vec<_>>();
        assert!(tints(FxPalette::Default).iter().all(|t| *t == [1.0; 3]));
        assert!(tints(FxPalette::Neon).iter().all(|t| *t != [1.0; 3] && t.iter().all(|c| (0.0..=1.0).contains(c))));
    }

    #[test]
    fn 上限を超えたら古い方から消える() {
        let mut s = BubbleState::default();
        for _ in 0..10 {
            s.launch(0.0, 0.0, &FxParams { count: 50, ..params() });
        }
        assert_eq!(s.bubbles.len(), MAX_BUBBLES);
    }
}
