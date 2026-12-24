//! 炎とオーラ: 押した所で火が燃え上がる。 押した所を囲む輪から気が立ち上る。
//!
//! 揺れて千切れる炎そのものは murakumo の `FlamePass`、 舞い上がる火の粉は `EmberPass` が
//! 描く。 ここは燃え上がり方・消え方と、 火の粉の動きを決める。 周りは光らせない。
//! 座標は論理 px。

use std::f32::consts::TAU;

use murakumo::{Emitter, Flame};

use crate::config::FxParams;
use crate::look::{zoom, Look};
use crate::material::FxMaterial;
use crate::math::{mix, scale, smoothstep, ToWorld, Vec3, Zoom, TILT};
use crate::palette::{hsv, ink, linear};
use crate::rng::Rng;

/// 同時に描く数。 超えたら古い方から消す。
const MAX_BLAZES: usize = 8;

/// 炎とオーラの違い。
struct Recipe {
    /// `speed` (px/s) に掛けて、 高さ (px) にする時間。
    height_s: f32,
    /// 根元の半径 (高さを 1 として)。
    radius: f32,
    hollow: f32,
    /// 束ねる炎: 横のずれ (半径を 1 として)、 高さ、 太さ。
    tongues: &'static [(f32, f32, f32)],
    /// 芯と縁の、 色相のずれと彩度。
    colors: [(f32, f32); 2],
    /// 押した所から根元までの下がり (高さを 1 として)。
    drop: f32,
    /// 1 秒に昇る速さ (murakumo の `rise`)。
    rise: f32,
    /// 燃え上がる長さ (秒) と、 消え始める所 (寿命に対する比)。
    grow_s: f32,
    wear_from: f32,
    /// 火の粉の数 (`count` 1 つあたり) と、 昇る勢い (`speed` に掛ける)。
    sparks: f32,
    kick: (f32, f32),
}

const FIRE: Recipe = Recipe {
    height_s: 0.66,
    radius: 0.24,
    hollow: 0.0,
    tongues: &[(-0.62, 0.62, 0.55), (0.66, 0.54, 0.52), (-0.24, 0.84, 0.62), (0.30, 0.74, 0.60), (0.02, 1.0, 0.72)],
    // 芯ほど黄色く明るい。
    colors: [(0.045, 0.66), (-0.050, 0.98)],
    drop: 0.0,
    rise: 3.4,
    grow_s: 0.20,
    wear_from: 0.55,
    sparks: 1.6,
    kick: (0.35, 1.0),
};
const AURA: Recipe = Recipe {
    height_s: 0.80,
    radius: 0.25,
    hollow: 1.0,
    tongues: &[(0.0, 1.0, 1.0)],
    colors: [(-0.02, 0.48), (0.01, 0.95)],
    drop: 0.26,
    rise: 2.6,
    grow_s: 0.26,
    wear_from: 0.60,
    sparks: 1.8,
    kick: (0.25, 0.7),
};

/// `spread` を狭めた時の、 一番細い割合。
const NARROWEST: f32 = 0.45;
/// パレットの色で燃やす時に、 芯を白へ寄せる割合。
const CORE_WHITE: f32 = 0.45;
/// 火の粉: 燃える長さ (秒)、 空気抵抗 (1/s)、 太さ (px)、 明るさ。
const SPARK_S: (f32, f32) = (0.35, 0.95);
const SPARK_DRAG: f32 = 1.3;
const SPARK_PX: (f32, f32) = (0.7, 1.5);
const SPARK_LIGHT: (f32, f32) = (1.5, 5.0);
const SPARK_STREAK_S: f32 = 0.035;
const MAX_SPARKS: usize = 90;
const SEED_MAX: f32 = 60.0;

struct Spark {
    /// 根元の真ん中からの位置 (px)。
    from: Vec3,
    vel: Vec3,
    delay: f32,
    burn_s: f32,
    width_px: f32,
    light: f32,
    seed: u32,
}

struct Blaze {
    recipe: &'static Recipe,
    base: Vec3,
    height_px: f32,
    radius_px: f32,
    /// 芯と縁の色。
    colors: [Vec3; 2],
    sparks: Vec<Spark>,
    gravity: f32,
    look: Look,
    zoom: Zoom,
    seed: f32,
    age: f32,
    life: f32,
}

impl Blaze {
    fn alive(&self) -> bool {
        self.age < self.sparks.iter().map(|s| s.delay + s.burn_s).fold(self.life, f32::max)
    }

    fn flame(&self, i: usize, to: &ToWorld) -> Flame {
        let (aside, tall, wide) = self.recipe.tongues[i];
        let u = self.age / self.life;
        // 短い舌ほど少し遅れて上がり、 先に消える。
        let rise = (self.age / self.recipe.grow_s - 0.5 * (1.0 - tall)).clamp(0.0, 1.0);
        let [x, y, z] = self.base;
        Flame {
            // 端の舌ほど奥にあるように、 根元を少し上げる。
            base: to.point([x + aside * self.radius_px, y - TILT * aside * aside * self.radius_px, z]),
            height: self.height_px * tall * to.per_px,
            radius: self.radius_px * wide * to.per_px,
            hollow: self.recipe.hollow,
            grown: 0.12 + 0.88 * (1.0 - (1.0 - rise).powi(2)),
            worn: smoothstep(self.recipe.wear_from - 0.12 * (1.0 - tall), 1.0, u),
            // 高さが違っても、 昇る速さは同じに見せる。
            rise: self.recipe.rise * self.age / tall,
            seed: self.seed + 7.3 * i as f32,
            gain: self.look.gain,
            hot: self.colors[0],
            cool: self.colors[1],
        }
    }

    fn spark(&self, s: &Spark, to: &ToWorld) -> Emitter {
        let age = self.age - s.delay;
        let left = (1.0 - age / s.burn_s).clamp(0.0, 1.0);
        Emitter {
            origin: to.point([self.base[0] + s.from[0], self.base[1] + s.from[1], s.from[2]]),
            drag: SPARK_DRAG,
            velocity: to.vector(s.vel),
            gravity: to.vector([0.0, self.gravity, 0.0]),
            age,
            burn_s: s.burn_s,
            head_color: scale(mix(self.colors[1], self.colors[0], left), s.light * self.look.gain * left.sqrt()),
            head_width: s.width_px * to.per_px,
            core: 1.0,
            streak_s: SPARK_STREAK_S,
            blur_s: SPARK_STREAK_S * 0.4,
            seed: s.seed,
            ..Emitter::default()
        }
    }

    fn collect(&self, to: &ToWorld, flames: &mut Vec<Flame>, emitters: &mut Vec<Emitter>) {
        let to = &to.zoomed(self.zoom);
        if self.age < self.life {
            flames.extend((0..self.recipe.tongues.len()).map(|i| self.flame(i, to)));
        }
        emitters.extend(self.sparks.iter().filter(|s| self.age >= s.delay).map(|s| self.spark(s, to)).filter(|e| !e.is_out()));
    }
}

#[derive(Default)]
pub struct BlazeState {
    blazes: Vec<Blaze>,
    rng: Rng,
}

impl BlazeState {
    /// `(x, y)` で燃え上がらせる。 `speed` は高さ、 `spread` は太さ、 `count` は火の粉の数、
    /// `gravity` は火の粉の落ち方 (負なら舞い上がる)、 `lifetime` は消えるまでの長さ。
    pub fn launch(&mut self, x: f32, y: f32, params: &FxParams) {
        let recipe = if params.material == FxMaterial::AURA { &AURA } else { &FIRE };
        let r = &mut self.rng;
        let height_px = params.speed * recipe.height_s;
        let radius_px = height_px * recipe.radius * (params.spread / 360.0).clamp(NARROWEST, 1.0);
        let colors = match ink(params.palette, r) {
            None => recipe
                .colors
                .map(|(shift, saturation)| linear(hsv((params.hue_3d + shift).rem_euclid(1.0), saturation, 1.0))),
            Some(ink) => [mix(ink, [1.0; 3], CORE_WHITE), ink],
        };
        let count = ((params.count.max(1) as f32 * recipe.sparks) as usize).min(MAX_SPARKS);
        let sparks = (0..count)
            .map(|_| {
                let (sin, cos) = r.range(0.0, TAU).sin_cos();
                // 筒なら輪の上から、 炎なら中のどこかから。
                let away = radius_px * if recipe.hollow > 0.5 { r.range(0.9, 1.25) } else { 0.8 * r.unit().sqrt() };
                Spark {
                    from: [cos * away, sin * away * TILT - r.range(0.0, 0.25) * height_px, sin * away],
                    vel: [cos * r.range(0.0, 40.0), -params.speed * r.range(recipe.kick.0, recipe.kick.1), sin * 30.0],
                    delay: r.range(0.0, recipe.wear_from * params.lifetime),
                    burn_s: r.range(SPARK_S.0, SPARK_S.1),
                    width_px: r.range(SPARK_PX.0, SPARK_PX.1),
                    light: r.range(SPARK_LIGHT.0, SPARK_LIGHT.1),
                    seed: r.next(),
                }
            })
            .collect();
        self.blazes.push(Blaze {
            recipe,
            base: [x, y + recipe.drop * height_px, 0.0],
            height_px,
            radius_px,
            colors,
            sparks,
            gravity: params.gravity,
            look: Look { glow: 0.0, ..Look::of(params) },
            zoom: zoom((x, y), params),
            seed: r.range(0.0, SEED_MAX),
            age: 0.0,
            life: params.lifetime,
        });
        let over = self.blazes.len().saturating_sub(MAX_BLAZES);
        self.blazes.drain(..over);
    }

    pub fn tick(&mut self, dt: f32) {
        self.blazes.retain_mut(|b| {
            b.age += dt;
            b.alive()
        });
    }

    pub fn is_empty(&self) -> bool {
        self.blazes.is_empty()
    }

    pub fn clear(&mut self) {
        self.blazes.clear();
    }

    pub fn looks(&self) -> impl Iterator<Item = Look> {
        self.blazes.iter().map(|b| b.look)
    }

    pub fn collect(&self, to: &ToWorld, flames: &mut Vec<Flame>, emitters: &mut Vec<Emitter>) {
        for b in &self.blazes {
            b.collect(to, flames, emitters);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::FxPalette;

    const TO: ToWorld = ToWorld { center: (0.0, 0.0), per_px: 1.0 };

    fn params(material: FxMaterial) -> FxParams {
        let mut p = FxParams { material, count: 12, spread: 360.0, ..FxParams::default() };
        material.apply_motion(&mut p);
        p
    }

    fn after(p: &FxParams, seconds: f32) -> (Vec<Flame>, Vec<Emitter>, BlazeState) {
        let mut s = BlazeState::default();
        s.launch(300.0, 400.0, p);
        s.tick(seconds);
        let (mut flames, mut emitters) = (Vec::new(), Vec::new());
        s.collect(&TO, &mut flames, &mut emitters);
        (flames, emitters, s)
    }

    #[test]
    fn 燃え上がり_根元から消える() {
        for (material, recipe) in [(FxMaterial::FIRE, &FIRE), (FxMaterial::AURA, &AURA)] {
            let p = params(material);
            let at = |u: f32| after(&p, p.lifetime * u).0;
            let (start, full, late) = (at(0.01), at(0.4), at(0.95));
            for flames in [&start, &full, &late] {
                assert_eq!(flames.len(), recipe.tongues.len());
            }
            assert!(start.iter().all(|f| f.grown < 0.4) && full.iter().all(|f| f.grown == 1.0));
            assert!(full.iter().all(|f| f.worn == 0.0) && late.iter().all(|f| f.worn > 0.8));
            assert!(full.iter().zip(&start).all(|(f, s)| f.rise > s.rise + 1.0), "昇り続ける");
            assert!(after(&p, p.lifetime + SPARK_S.1 + 0.1).2.is_empty());
        }
    }

    /// 束ねた中で一番高い炎。
    fn tallest(p: &FxParams) -> Flame {
        after(p, 0.3).0.into_iter().max_by(|a, b| a.height.total_cmp(&b.height)).expect("炎がある")
    }

    #[test]
    fn 炎は押した所から_オーラは押した所を囲んで立つ() {
        let (fire, aura) = (tallest(&params(FxMaterial::FIRE)), tallest(&params(FxMaterial::AURA)));
        assert!((fire.base[1] + 400.0).abs() < 1.0 && fire.hollow == 0.0, "{:?}", fire.base);
        assert!(aura.base[1] < -400.0 && aura.base[1] + aura.height > -400.0 && aura.hollow == 1.0);
    }

    #[test]
    fn 設定が効く() {
        let made = |p: FxParams| tallest(&p);
        let base = params(FxMaterial::FIRE);
        assert!(made(FxParams { speed: base.speed * 2.0, ..base }).height > made(base).height * 1.9);
        assert!(made(FxParams { spread: 90.0, ..base }).radius < made(base).radius * 0.6);
        assert_ne!(made(FxParams { hue_3d: 0.6, ..base }).cool, made(base).cool);
        assert_ne!(made(FxParams { palette: FxPalette::Neon, ..base }).cool, made(base).cool);
        let sparks = |count| after(&FxParams { count, ..base }, 0.0).2.blazes[0].sparks.len();
        assert!(sparks(20) > sparks(5) * 3);
    }

    #[test]
    fn 周りは光らない() {
        let (.., s) = after(&FxParams { glow_3d: 3.0, ..params(FxMaterial::AURA) }, 0.2);
        assert!(s.looks().all(|l| l.glow == 0.0));
    }

    #[test]
    fn 連打しても数は上限で止まる() {
        let mut s = BlazeState::default();
        for _ in 0..40 {
            s.launch(100.0, 300.0, &params(FxMaterial::FIRE));
        }
        assert_eq!(s.blazes.len(), MAX_BLAZES);
    }
}
