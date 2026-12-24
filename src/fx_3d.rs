//! 3D fx burst state. Spawned by the global input-tap, advanced each
//! tick, drawn through sabitori's `render_extra_scene` hook on the fx
//! extra window using murakumo materials over a seimei renderer.
//! Ported from matcha-shell (`fx_3d.rs`) when fx moved out to hanabifx.
//!
//! Each event class (mouse / right / double / keyboard) spawns
//! `params.count` 3D particles flying out of the cursor in a spread
//! cone — same physics shape as the 2D particle pool but each
//! particle is a small icosphere drawn with a murakumo material
//! (lightning / fire / neon / …). The result reads as a hit flash
//! with proper depth and shading.

use crate::config::{FxPalette, FxParams};
use crate::bubble::BubbleState;
use crate::explosion::ExplosionState;
use crate::hanabi::HanabiState;
use crate::look::{zoom, Look};
use crate::material::FxMaterial;
use crate::palette::pick_color;
use crate::figure;
use crate::math::{smoothstep, Zoom};
use crate::rng::Rng;
use crate::shape::Shape;
use crate::splash::SplashState;
use crate::thunder::ThunderState;
use sabitori::Color;

pub struct Fx3DBurst {
    pub pos: (f32, f32), // logical px, top-left origin (same as 2D)
    pub vx: f32,
    pub vy: f32,
    /// World-units depth offset from the scene plane (z=0). Bursts
    /// scatter in z too so they don't all sit on a single flat plane
    /// — without this the parallax cue is gone and the spheres look
    /// like 2D textures.
    pub z: f32,
    /// Z-velocity in world units / second. Lets bursts fly toward or
    /// away from the camera, reinforcing depth.
    pub vz: f32,
    pub age: f32,
    pub lifetime: f32,
    pub gravity: f32,
    /// Index into murakumo's `MATERIAL_NAMES`.
    pub material_index: usize,
    /// この 1 個だけのシェーダのパラメータ (上げた時の色相)。 `None` なら
    /// マテリアル共通の値。
    pub shader_params: Option<[f32; murakumo::PARAMS_PER_MATERIAL]>,
    /// World-units sphere radius. Each material assumes a unit sphere
    /// internally, but the model matrix scales it to this. The render
    /// pass keeps scale ≈ 1 so the procedural shaders' hardcoded
    /// `sphere_radius = 1` ray-marching stays valid.
    pub radius: f32,
    /// 出した所と大きさ。 描く時に、 位置と半径の両方へ掛ける。
    pub zoom: Zoom,
    /// 模様を貼る形と、 はじめの向き。
    pub shape: Shape,
    pub rest: glam::Quat,
    /// その場で大きくなって立つ物か (`false` なら飛んでいる間ほぼ同じ大きさ)。
    pub rooted: bool,
    /// Rotation axis (unit vector) for spinning the sphere about its
    /// own centre. Each burst gets a random axis at spawn so the
    /// procedural texture sweeps differently per particle — that
    /// rotation is what sells "this is a 3D ball, not a sticker".
    pub rot_axis: [f32; 3],
    /// Rotation speed in radians per second.
    pub rot_speed: f32,
    /// 炎や煙の模様の種。 同時に出た粒が同じ形で揃わないように 1 個ごとに変える。
    pub pattern_seed: f32,
    /// Alpha multiplier captured at spawn time from `params.opacity_3d`.
    /// Render multiplies this into the per-instance alpha so users can
    /// dial up translucent materials (Bubble / Cloud / Hologram) until
    /// they read clearly against the desktop.
    pub opacity: f32,
    pub color: Color,
}

impl Fx3DBurst {
    /// Plateau-then-fade alpha curve. Stays fully opaque for the
    /// first 80% of the lifetime, then linear fades in the last 20%.
    /// Decoupled from a linear age fade so that under heavy lag, any
    /// frame that *does* render during the visible window shows the
    /// burst at full intensity — perceived brightness doesn't
    /// degrade just because dt was unlucky.
    pub fn alpha(&self) -> f32 {
        let t = (self.age / self.lifetime).clamp(0.0, 1.0);
        if t < 0.80 {
            1.0
        } else {
            ((1.0 - t) / 0.20).max(0.0)
        }
    }
    /// Geometric scale envelope. The mesh scale stays close to 1.0
    /// for most of the lifetime — the shader's procedural materials
    /// already handle the visual expansion / fade internally via
    /// the per-instance time clock. So our envelope just trims the
    /// hard edges: ease-in for 10% (no instant pop-in), hold, then
    /// ease-out for the last 25%.
    pub fn scale_curve(&self) -> f32 {
        let t = (self.age / self.lifetime).clamp(0.0, 1.0);
        if self.rooted {
            // 勢いよく出て少し行き過ぎ、 最後は薄れながら縮む。
            let u = (self.age / GROW_S).clamp(0.0, 1.0) - 1.0;
            let grown = 1.0 + OVERSHOOT * u * u * u + (OVERSHOOT - 1.0) * u * u;
            return grown * (1.0 - 0.15 * smoothstep(0.80, 1.0, t));
        }
        if t < 0.10 {
            (t / 0.10).powf(0.6)
        } else if t > 0.75 {
            ((1.0 - t) / 0.25).max(0.0)
        } else {
            1.0
        }
    }
    pub fn alive(&self) -> bool {
        self.age < self.lifetime
    }
    pub fn tick(&mut self, dt: f32) {
        self.pos.0 += self.vx * dt;
        self.pos.1 += self.vy * dt;
        self.z += self.vz * dt;
        self.vy += self.gravity * dt;
        self.age += dt;
    }
    /// 今のシェーダのパラメータ。 Dissolve だけは、 燃え広がりを寿命に合わせて進める。
    pub fn params_now(&self) -> Option<[f32; murakumo::PARAMS_PER_MATERIAL]> {
        let mut params = self.shader_params?;
        if self.material_index == DISSOLVE {
            params[DISSOLVE_THRESHOLD] = 0.18 + 0.62 * (self.age / self.lifetime);
            params[DISSOLVE_AUTO] = 0.0;
        }
        Some(params)
    }
    /// Current rotation angle for this burst, in radians. Render
    /// builds the model matrix as `T * R(rot_axis, angle()) * S`.
    pub fn angle(&self) -> f32 {
        self.age * self.rot_speed
    }
}

#[derive(Default)]
pub struct Fx3DState {
    pub bursts: Vec<Fx3DBurst>,
    // ここから下は、 マテリアルの球ではなく専用の描き方をする物。
    pub hanabi: HanabiState,
    pub thunder: ThunderState,
    pub explosions: ExplosionState,
    pub bubbles: BubbleState,
    pub splashes: SplashState,
    rng: Rng,
}

impl Fx3DState {
    /// Spawn `params.count` 3D particles from `(x, y)` using the same
    /// motion model as the 2D pool (direction up, spread cone, speed +
    /// gravity), then tag each with `params.material` for the shader.
    /// World radius shrinks vs the 2D pixel-radius so the unit-sphere
    /// procedural materials stay readable (`params.radius` in 2D is
    /// pixels; here we convert to world units with `WORLD_PX_PER_UNIT`
    /// = 30 so a 6-px slider value renders as a 0.2-unit sphere ≈
    /// 6 px on screen).
    pub fn burst(&mut self, x: f32, y: f32, params: &FxParams) {
        // 専用の描き方をする物は、 球を撒く下の共通ループを通らない。
        let material_index = match params.material {
            FxMaterial::Hanabi => return self.hanabi.launch(x, y, params),
            FxMaterial::BUBBLE => return self.bubbles.launch(x, y, params),
            FxMaterial::WATER => return self.splashes.launch(x, y, params),
            FxMaterial::LIGHTNING | FxMaterial::Spark => return self.thunder.launch(x, y, params),
            FxMaterial::Boom | FxMaterial::EXPLOSION => return self.explosions.launch(x, y, params),
            FxMaterial::Murakumo(k) => k,
        };
        let count = (params.count.max(1) as usize).min(PER_BURST_CAP_3D);
        if let Some(made) = figure::cast(material_index, (x, y), params, count, &mut self.rng) {
            self.bursts.extend(made);
            return self.enforce_caps();
        }
        let shader_params = params.material.shader_params(params.hue_3d);
        // murakumo's procedural shaders assume the world sphere has
        // radius ~1.0 (the ray-marcher hardcodes `sphere_radius =
        // 1`). Forcing world radius = 1 keeps materials looking right
        // — `params.radius` is 2D only; in 3D `params.size_3d` scales
        // the whole burst when it is drawn.
        const WORLD_RADIUS: f32 = 1.0;
        let direction = std::f32::consts::FRAC_PI_2;
        let spread_rad = params.spread.to_radians();

        for i in 0..count {
            let t = if count > 1 {
                i as f32 / (count - 1) as f32
            } else {
                0.5
            };
            let jitter = self.rng.unit() - 0.5;
            let angle_offset = (t - 0.5) * spread_rad + jitter * 0.25;
            let angle = direction + angle_offset;
            let speed = params.speed * (0.75 + self.rng.unit() * 0.5);
            // Slight jitter only — held near WORLD_RADIUS so the
            // procedural shaders' unit-sphere assumption holds.
            let radius = WORLD_RADIUS * (0.85 + self.rng.unit() * 0.3);
            let color = match params.palette {
                FxPalette::Default => Color::new(1.0, 1.0, 1.0, 1.0),
                palette => pick_color(palette, i, t, self.rng.next()),
            };
            // Depth offset + z-velocity so bursts spread in 3 axes,
            // not just on the screen plane. Z range is small (~±0.6
            // world units, ~18 px on a 30 px/unit overlay) so the
            // burst still reads as "at the cursor" but parallax / FOV
            // foreshortening kicks in and the spheres clearly aren't
            // coplanar.
            let z = (self.rng.unit() - 0.5) * 1.2;
            let vz = (self.rng.unit() - 0.5) * 4.0;
            // Random unit vector for rotation axis. Box-Muller-ish
            // via two uniform samples on a sphere — good enough for
            // a per-particle visual axis, no need to be precise.
            let ax = self.rng.unit() * 2.0 - 1.0;
            let ay = self.rng.unit() * 2.0 - 1.0;
            let az = self.rng.unit() * 2.0 - 1.0;
            let len = (ax * ax + ay * ay + az * az).sqrt().max(1e-4);
            let rot_axis = [ax / len, ay / len, az / len];
            // 2–6 full turns/sec — visibly spinning but not nauseating.
            // Sign flips so half spin one way, half the other.
            let dir_sign = if self.rng.next() & 1 == 0 { 1.0 } else { -1.0 };
            let rot_speed = dir_sign
                * (std::f32::consts::TAU * (2.0 + self.rng.unit() * 4.0));
            self.bursts.push(Fx3DBurst {
                pos: (x, y),
                vx: angle.cos() * speed,
                vy: -angle.sin() * speed,
                z,
                vz,
                age: 0.0,
                lifetime: params.lifetime,
                gravity: params.gravity,
                material_index,
                shader_params,
                radius,
                zoom: zoom((x, y), params),
                shape: Shape::Ball,
                rest: glam::Quat::IDENTITY,
                rooted: false,
                rot_axis,
                rot_speed,
                pattern_seed: self.rng.range(0.0, PATTERN_SEED_MAX),
                opacity: params.opacity_3d,
                color,
            });
        }
        self.enforce_caps();
    }

    /// 古い方から消して、 同時に出る数を抑える。 体積の球は 1 個が重いので別に数える。
    fn enforce_caps(&mut self) {
        for (balls, cap) in [(true, BALL_CAP), (false, FIGURE_CAP)] {
            let mut over = self.bursts.iter().filter(|b| (b.shape == Shape::Ball) == balls).count().saturating_sub(cap);
            self.bursts.retain(|b| {
                let drop = over > 0 && (b.shape == Shape::Ball) == balls;
                over -= usize::from(drop);
                !drop
            });
        }
    }

    pub fn tick(&mut self, dt: f32) {
        for b in &mut self.bursts {
            b.tick(dt);
        }
        self.bursts.retain(|b| b.alive());
        self.hanabi.tick(dt);
        self.thunder.tick(dt);
        self.explosions.tick(dt);
        self.bubbles.tick(dt);
        self.splashes.tick(dt);
    }

    pub fn is_empty(&self) -> bool {
        self.bursts.is_empty() && !self.shines() && self.bubbles.is_empty() && self.splashes.is_empty()
    }

    /// 光を貯めて現像する物 (花火・稲妻・爆発) が出ているか。
    pub fn shines(&self) -> bool {
        !(self.hanabi.is_empty() && self.thunder.is_empty() && self.explosions.is_empty())
    }

    /// 今光っている物の、 光の見せ方 (何も無ければ `None`)。
    pub fn look(&self) -> Option<Look> {
        Look::mean(self.hanabi.looks().chain(self.thunder.looks()).chain(self.explosions.looks()))
    }

    pub fn clear(&mut self) {
        self.bursts.clear();
        self.hanabi.clear();
        self.thunder.clear();
        self.explosions.clear();
        self.bubbles.clear();
        self.splashes.clear();
    }
}

/// 1 burst あたりの 3D particle 上限。murakumo の procedural shader
/// は ray-march が重くて 1 球あたり O(steps × pixels) かかるので、
/// M2 Max で 60fps を保つ実測上限。settings_ui の Count スライダー
/// 表示でも参照する。
pub const PER_BURST_CAP_3D: usize = 8;

/// 同時に出ている数の上限: 体積の球 (M2 Max で 60fps を保てる数) と、 形のある物。
const BALL_CAP: usize = 32;
const FIGURE_CAP: usize = 160;

/// Dissolve の番号と、 どこまで燃えたか・自動で往復するかのパラメータ番号。
const DISSOLVE: usize = 13;
const DISSOLVE_THRESHOLD: usize = 0;
const DISSOLVE_AUTO: usize = 4;

/// 画面の換算: world の 1 = この論理 px。
pub const WORLD_PX_PER_UNIT: f32 = 30.0;

/// その場に立つ物が育ち切る長さ (秒) と、 行き過ぎる度合い。
const GROW_S: f32 = 0.24;
const OVERSHOOT: f32 = 2.2;

/// 模様の種の幅。 模様 1 つの大きさ (1 前後) より十分広ければよい。
const PATTERN_SEED_MAX: f32 = 100.0;

#[cfg(test)]
mod tests {
    use super::*;

    /// 球で描く見た目の代表 (Fire)。
    const FIRE: FxMaterial = FxMaterial::Murakumo(5);

    fn params(material: FxMaterial, count: u32, lifetime: f32) -> FxParams {
        FxParams { material, count, lifetime, ..FxParams::default() }
    }

    #[test]
    fn burst_は_per_burst_上限で切られる() {
        let mut s = Fx3DState::default();
        s.burst(0.0, 0.0, &params(FIRE, 50, 1.0));
        assert_eq!(s.bursts.len(), PER_BURST_CAP_3D);
    }

    #[test]
    fn 模様の種は一個ごとに違い_出ている間は変わらない() {
        let mut s = Fx3DState::default();
        s.burst(0.0, 0.0, &params(FIRE, 8, 1.0));
        let seeds = |s: &Fx3DState| s.bursts.iter().map(|b| b.pattern_seed).collect::<Vec<_>>();
        let before = seeds(&s);
        let mut sorted = before.clone();
        sorted.sort_by(f32::total_cmp);
        sorted.dedup();
        assert_eq!(sorted.len(), before.len(), "{before:?}");
        s.tick(0.1);
        assert_eq!(seeds(&s), before);
    }

    #[test]
    fn 寿命が切れたら消える() {
        let mut s = Fx3DState::default();
        s.burst(0.0, 0.0, &params(FIRE, 4, 0.5));
        s.tick(1.0);
        assert!(s.bursts.is_empty());
    }

    #[test]
    fn 同時に描く数は全体上限で頭打ち() {
        let mut s = Fx3DState::default();
        for _ in 0..20 {
            s.burst(0.0, 0.0, &params(FIRE, 8, 5.0));
        }
        assert_eq!(s.bursts.len(), 32);
    }

    #[test]
    fn 専用の描き方をする物は球を使わず_clear_で消える() {
        for material in [
            FxMaterial::Hanabi,
            FxMaterial::BUBBLE,
            FxMaterial::WATER,
            FxMaterial::LIGHTNING,
            FxMaterial::Spark,
            FxMaterial::EXPLOSION,
            FxMaterial::Boom,
        ] {
            let mut s = Fx3DState::default();
            s.burst(500.0, 800.0, &params(material, 8, 1.0));
            assert!(s.bursts.is_empty() && !s.is_empty(), "{material:?}");
            s.clear();
            assert!(s.is_empty(), "{material:?}");
        }
    }
}
