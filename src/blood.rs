//! 血しぶき: 押した所から四方へ飛び散って画面に張り付き、 重い所から垂れる。
//! 張り付かなかった粒は、 そのまま弧を描いて落ちる。
//!
//! 近い粒どうしがつながって 1 つの染みに見えるのは murakumo の `LiquidPass` がやる。
//! ここは染みの形と垂れ方を決める。 座標は論理 px。

use std::f32::consts::{FRAC_PI_2, TAU};

use murakumo::Drop;

use crate::config::FxParams;
use crate::look::{zoom, OPACITY_UNIT};
use crate::math::{add, scale, smoothstep, ToWorld, Vec3, Zoom};
use crate::palette::{hsv, ink, linear};
use crate::rng::Rng;

/// 同時に描く数。 超えたら古い方から消す。
const MAX_SPLATS: usize = 10;
/// `speed` (px/s) に掛けて、 筋の届く長さ (px) にする時間。
const REACH_S: f32 = 0.34;
/// 張り付くまでの長さ (秒) と、 薄れ始める所 (寿命に対する比)。
const HIT_S: f32 = 0.10;
const FADE_FROM: f32 = 0.68;
/// 血の色の濃さ。 色相は設定の Hue。
const SATURATION: f32 = 0.985;
const VALUE: f32 = 0.50;
/// パレットの色を使う時の暗さ。
const INK_SHADE: f32 = 0.55;

/// 真ん中の染み: 粒の数と、 散らばり・大きさ (届く長さを 1 として)。
const CORE_BLOBS: usize = 18;
const CORE_AWAY: f32 = 0.27;
const CORE_SIZE: (f32, f32) = (0.045, 0.135);
/// 外へ伸びる筋: `count` 1 つあたりの数、 太さ (px)、 先の玉の太さ (px)、 途中で千切れる割合。
const RAYS_PER_COUNT: f32 = 1.5;
const RAYS: (usize, usize) = (8, 44);
const RAY_PX: (f32, f32) = (0.9, 3.0);
const BULB: (f32, f32) = (1.1, 1.8);
const TORN_SHARE: f32 = 0.45;
/// 筋より外へ飛んだ細かい粒。
const FLECKS_PER_COUNT: f32 = 4.0;
const MAX_FLECKS: usize = 160;
const FLECK_PX: (f32, f32) = (0.6, 3.0);
/// 垂れる筋: 数、 太さ (px)、 垂れる長さ (`gravity` に掛ける)、 勢いの抜け方 (1/s)、 垂れ始め (秒)。
const DRIPS: (usize, usize) = (3, 5);
/// 垂れ始める横の位置。 近い物から順に使う。
const DRIP_SIDES: [f32; DRIPS.1] = [0.4, -1.3, 1.9, -0.4, -2.2];
const DRIP_PX: (f32, f32) = (1.5, 2.9);
const DRIP_LENGTH: (f32, f32) = (0.035, 0.15);
const DRIP_EASE: f32 = 1.5;
const DRIP_FROM_S: (f32, f32) = (0.10, 0.34);
/// 張り付かずに飛ぶ粒: `count` 1 つあたりの数、 勢い (`speed` に掛ける)、 ぶれの長さ (秒)。
const FLYING_PER_COUNT: f32 = 1.6;
const MAX_FLYING: usize = 70;
const FLYING_SPEED: (f32, f32) = (0.5, 1.7);
const FLYING_PX: (f32, f32) = (0.9, 3.2);
const FLYING_S: f32 = 1.2;
const SMEAR_S: f32 = 0.018;

/// 画面に張り付く粒 1 つ。 位置は押した所から (px、 y は下向き)。
struct Blot {
    at: [f32; 2],
    smear: [f32; 2],
    radius_px: f32,
    delay: f32,
}

struct Drip {
    from: [f32; 2],
    length_px: f32,
    width_px: f32,
    start: f32,
}

struct Flying {
    vel: Vec3,
    radius_px: f32,
}

struct Splat {
    center: (f32, f32),
    blots: Vec<Blot>,
    drips: Vec<Drip>,
    flying: Vec<Flying>,
    gravity: f32,
    tint: Vec3,
    opacity: f32,
    zoom: Zoom,
    age: f32,
    life: f32,
}

impl Splat {
    fn collect(&self, to: &ToWorld, out: &mut Vec<Drop>) {
        let to = to.zoomed(self.zoom);
        let left = 1.0 - smoothstep(FADE_FROM, 1.0, self.age / self.life);
        let mut push = |[x, y]: [f32; 2], smear: [f32; 2], radius_px: f32| {
            out.push(Drop {
                center: to.point([self.center.0 + x, self.center.1 + y, 0.0]),
                radius: radius_px * to.per_px,
                smear: to.vector([smear[0], smear[1], 0.0]),
                tint: self.tint,
                opacity: self.opacity * left,
            });
        };
        for b in self.blots.iter().filter(|b| self.age > b.delay) {
            // 一気に広がって、 ぴたりと止まる。
            let hit = 1.0 - (1.0 - ((self.age - b.delay) / HIT_S).min(1.0)).powi(3);
            push(b.at.map(|v| v * hit), b.smear.map(|v| v * hit), b.radius_px * hit.sqrt());
        }
        for d in self.drips.iter().filter(|d| self.age > d.start) {
            let down = d.length_px * (1.0 - (-DRIP_EASE * (self.age - d.start)).exp());
            let [x, y] = d.from;
            push([x, y + down * 0.5], [0.0, down], d.width_px);
            // 先に溜まった玉。
            push([x, y + down], [0.0, d.width_px], d.width_px * 1.55);
        }
        let flown = 1.0 - smoothstep(0.6, 1.0, self.age / FLYING_S);
        for f in self.flying.iter().filter(|_| flown > 0.0) {
            let vel = add(f.vel, [0.0, self.gravity * self.age, 0.0]);
            let at = add(scale(f.vel, self.age), [0.0, 0.5 * self.gravity * self.age * self.age, 0.0]);
            push([at[0], at[1]], [vel[0] * SMEAR_S, vel[1] * SMEAR_S], f.radius_px * flown.sqrt());
        }
    }
}

#[derive(Default)]
pub struct BloodState {
    splats: Vec<Splat>,
    rng: Rng,
}

impl BloodState {
    /// `(x, y)` で飛び散らせる。 `speed` は届く長さ、 `spread` は飛び散る範囲 (上を中心に)、
    /// `count` は筋と粒の数、 `gravity` は垂れる長さと落ちる速さ、 `lifetime` は消えるまで。
    pub fn launch(&mut self, x: f32, y: f32, params: &FxParams) {
        let r = &mut self.rng;
        let reach = params.speed * REACH_S;
        let half = (params.spread.clamp(0.0, 360.0) * 0.5).to_radians();
        let count = params.count.max(1) as f32;
        let tint = match ink(params.palette, r) {
            None => linear(hsv(params.hue_3d.rem_euclid(1.0), SATURATION, VALUE)),
            Some(ink) => scale(ink, INK_SHADE),
        };
        let toward = |r: &mut Rng, turn: f32| {
            let (sin, cos) = (turn - FRAC_PI_2 + r.range(-0.05, 0.05)).sin_cos();
            [cos, sin]
        };

        let mut blots: Vec<Blot> = (0..CORE_BLOBS)
            .map(|_| {
                let (sin, cos) = r.range(0.0, TAU).sin_cos();
                let away = reach * CORE_AWAY * r.unit();
                Blot { at: [cos * away, sin * away], smear: [0.0; 2], radius_px: reach * r.range(CORE_SIZE.0, CORE_SIZE.1), delay: 0.0 }
            })
            .collect();
        let rays = ((count * RAYS_PER_COUNT) as usize).clamp(RAYS.0, RAYS.1);
        for i in 0..rays {
            let turn = ((i as f32 + r.range(0.1, 0.9)) / rays as f32 * 2.0 - 1.0) * half;
            let [dx, dy] = toward(r, turn);
            let u = r.unit();
            let tip = reach * (0.30 + 0.70 * u * u * u);
            let width = r.range(RAY_PX.0, RAY_PX.1);
            // 千切れた筋は、 途中が空いて外の半分だけが残る。
            let root = if r.unit() < TORN_SHARE { tip * r.range(0.55, 0.85) } else { reach * CORE_AWAY * 0.6 };
            let (mid, len) = ((root + tip) * 0.5, tip - root);
            let delay = 0.02 * u;
            blots.push(Blot { at: [dx * mid, dy * mid], smear: [dx * len, dy * len], radius_px: width, delay });
            let bulb = width * r.range(BULB.0, BULB.1);
            blots.push(Blot { at: [dx * tip, dy * tip], smear: [dx * bulb, dy * bulb], radius_px: bulb, delay });
        }
        for _ in 0..((count * FLECKS_PER_COUNT) as usize).min(MAX_FLECKS) {
            let turn = r.range(-half, half);
            let [dx, dy] = toward(r, turn);
            let away = reach * r.range(0.35, 1.35);
            let radius_px = FLECK_PX.0 + (FLECK_PX.1 - FLECK_PX.0) * r.unit().powi(3);
            let long = radius_px * r.range(0.2, 2.2);
            blots.push(Blot { at: [dx * away, dy * away], smear: [dx * long, dy * long], radius_px, delay: r.range(0.0, 0.04) });
        }

        let drips = (0..DRIPS.0 + r.next() as usize % (DRIPS.1 - DRIPS.0 + 1))
            .enumerate()
            .map(|(i, _)| Drip {
                // 左右に散らして、 束に見えないようにする。
                from: [reach * (0.13 * DRIP_SIDES[i] + r.range(-0.04, 0.04)), reach * r.range(0.02, 0.16)],
                length_px: params.gravity.max(0.0) * r.range(DRIP_LENGTH.0, DRIP_LENGTH.1),
                width_px: r.range(DRIP_PX.0, DRIP_PX.1),
                start: r.range(DRIP_FROM_S.0, DRIP_FROM_S.1),
            })
            .collect();
        let flying = (0..((count * FLYING_PER_COUNT) as usize).min(MAX_FLYING))
            .map(|_| {
                let turn = r.range(-half, half);
                let [dx, dy] = toward(r, turn);
                let speed = params.speed * r.range(FLYING_SPEED.0, FLYING_SPEED.1);
                Flying { vel: [dx * speed, dy * speed, 0.0], radius_px: r.range(FLYING_PX.0, FLYING_PX.1) }
            })
            .collect();

        self.splats.push(Splat {
            center: (x, y),
            blots,
            drips,
            flying,
            gravity: params.gravity,
            tint,
            opacity: (params.opacity_3d / OPACITY_UNIT).clamp(0.0, 1.0),
            zoom: zoom((x, y), params),
            age: 0.0,
            life: params.lifetime,
        });
        let over = self.splats.len().saturating_sub(MAX_SPLATS);
        self.splats.drain(..over);
    }

    pub fn tick(&mut self, dt: f32) {
        self.splats.retain_mut(|s| {
            s.age += dt;
            s.age < s.life
        });
    }

    pub fn is_empty(&self) -> bool {
        self.splats.is_empty()
    }

    pub fn clear(&mut self) {
        self.splats.clear();
    }

    pub fn collect(&self, to: &ToWorld, out: &mut Vec<Drop>) {
        for s in &self.splats {
            s.collect(to, out);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::FxPalette;
    use crate::math::length;
    use crate::material::FxMaterial;
    use crate::math::sub;

    const TO: ToWorld = ToWorld { center: (0.0, 0.0), per_px: 1.0 };
    const AT: Vec3 = [300.0, -300.0, 0.0];

    fn params() -> FxParams {
        let mut p = FxParams { material: FxMaterial::BLOOD, count: 12, spread: 360.0, ..FxParams::default() };
        FxMaterial::BLOOD.apply_motion(&mut p);
        p
    }

    fn after(p: &FxParams, seconds: f32) -> Vec<Drop> {
        let mut s = BloodState::default();
        s.launch(300.0, 300.0, p);
        s.tick(seconds);
        let mut out = Vec::new();
        s.collect(&TO, &mut out);
        out
    }

    /// 張り付いた物だけの、 押した所からの広がり。
    fn stuck(p: &FxParams, seconds: f32) -> f32 {
        let mut s = BloodState::default();
        s.launch(300.0, 300.0, p);
        s.splats[0].flying.clear();
        s.splats[0].drips.clear();
        s.tick(seconds);
        let mut out = Vec::new();
        s.collect(&TO, &mut out);
        out.iter().map(|d| length(sub(d.center, AT))).fold(0.0, f32::max)
    }

    #[test]
    fn 一気に広がって張り付き_その後は動かない() {
        let p = params();
        let (early, hit, later) = (stuck(&p, 0.02), stuck(&p, 0.2), stuck(&p, 0.8));
        assert!(early < hit * 0.8 && hit > 80.0, "{early} → {hit}");
        assert_eq!(hit, later);
    }

    #[test]
    fn 重い所から下へ垂れる() {
        let p = params();
        let mut s = BloodState::default();
        s.launch(300.0, 300.0, &p);
        s.splats[0].flying.clear();
        s.splats[0].blots.clear();
        let mut low = |dt: f32| {
            s.tick(dt);
            let mut out = Vec::new();
            s.collect(&TO, &mut out);
            out.iter().map(|d| AT[1] - d.center[1]).fold(0.0, f32::max)
        };
        let (a, b) = (low(0.4), low(0.6));
        assert!(b > a + 10.0, "{a} → {b}");
    }

    #[test]
    fn 設定が効く() {
        let p = params();
        assert!(stuck(&FxParams { speed: p.speed * 2.0, ..p }, 0.3) > stuck(&p, 0.3) * 1.7);
        assert!(after(&FxParams { count: 24, ..p }, 0.3).len() > after(&FxParams { count: 6, ..p }, 0.3).len() * 2);
        let up = after(&FxParams { spread: 60.0, gravity: 0.0, ..p }, 0.2);
        let far = up.iter().map(|d| sub(d.center, AT)).filter(|v| length(*v) > 60.0);
        assert!(far.into_iter().all(|v| v[1] > v[0].abs()), "上へだけ飛ぶ");
        assert!(after(&p, 0.1)[0].tint[0] > after(&p, 0.1)[0].tint[2] * 5.0, "既定は赤");
        assert_ne!(after(&FxParams { palette: FxPalette::Neon, ..p }, 0.1)[0].tint, after(&p, 0.1)[0].tint);
    }

    #[test]
    fn 薄れて消え_連打しても上限で止まる() {
        let p = params();
        let late = after(&p, p.lifetime * 0.97);
        assert!(late.iter().all(|d| d.opacity < 0.1));
        let mut s = BloodState::default();
        for _ in 0..40 {
            s.launch(100.0, 300.0, &p);
        }
        assert_eq!(s.splats.len(), MAX_SPLATS);
        s.tick(p.lifetime);
        assert!(s.is_empty());
    }
}
