//! 3D fx burst state. Spawned by the global input-tap, advanced each
//! tick, drawn through sabitori's `render_extra_scene` hook on the fx
//! extra window using murakumo materials over a seimei renderer.
//! Ported from matcha-shell (`fx_3d.rs`) when fx moved out to hanabifx.
//!
//! Each event class (mouse / right / double / keyboard) shows
//! `params.material`: either shaped objects carrying a murakumo
//! material (`figure.rs`), or an effect with its own motion and pass.

use crate::blaze::BlazeState;
use crate::blood::BloodState;
use crate::bubble::BubbleState;
use crate::config::FxParams;
use crate::explosion::ExplosionState;
use crate::hanabi::HanabiState;
use crate::look::Look;
use crate::material::FxMaterial;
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
    /// 時間の進む倍率。
    pub pace: f32,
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
    /// Alpha multiplier captured at spawn time from `params.opacity_3d`.
    /// Render multiplies this into the per-instance alpha so users can
    /// dial up translucent materials (Bubble / Glass / Shield) until
    /// they read clearly against the desktop.
    pub opacity: f32,
    pub color: Color,
}

impl Fx3DBurst {
    /// Plateau-then-fade alpha curve. Flying pieces stay opaque for the
    /// first 80% of the lifetime; things that stand still flash and
    /// decay from early on, so a hit reads as a hit and not as an icon
    /// that sits there. Either way the first frames show the burst at
    /// full intensity even when dt was unlucky.
    pub fn alpha(&self) -> f32 {
        let t = (self.age / self.lifetime).clamp(0.0, 1.0);
        if self.rooted {
            1.0 - smoothstep(DECAY_FROM, 1.0, t)
        } else if t < 0.80 {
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
        let dt = dt * self.pace;
        self.pos.0 += self.vx * dt;
        self.pos.1 += self.vy * dt;
        self.z += self.vz * dt;
        self.vy += self.gravity * dt;
        self.age += dt;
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
    // ここから下は、 模様を貼った形ではなく専用の描き方をする物。
    pub bubbles: BubbleState,
    pub hanabi: HanabiState,
    pub thunder: ThunderState,
    pub explosions: ExplosionState,
    pub splashes: SplashState,
    pub blazes: BlazeState,
    pub bloods: BloodState,
    rng: Rng,
}

impl Fx3DState {
    /// `(x, y)` (論理 px) に `params.material` の見た目を 1 つ出す。
    pub fn burst(&mut self, x: f32, y: f32, params: &FxParams) {
        // 専用の描き方をする物は、 形を作る下の共通の手順を通らない。 ★ `OWN_DRAWN` と揃える。
        let material_index = match params.material {
            FxMaterial::Hanabi => return self.hanabi.launch(x, y, params),
            FxMaterial::BUBBLE => return self.bubbles.launch(x, y, params),
            FxMaterial::WATER => return self.splashes.launch(x, y, params),
            FxMaterial::LIGHTNING | FxMaterial::Spark => return self.thunder.launch(x, y, params),
            FxMaterial::FIRE | FxMaterial::AURA => return self.blazes.launch(x, y, params),
            FxMaterial::BLOOD => return self.bloods.launch(x, y, params),
            FxMaterial::Boom => return self.explosions.launch(x, y, params),
            FxMaterial::Murakumo(k) => k,
        };
        let count = (params.count.max(1) as usize).min(PER_BURST_CAP_3D);
        self.bursts.extend(figure::cast(material_index, (x, y), params, count, &mut self.rng).into_iter().flatten());
        // 古い方から消して、 同時に出る数を抑える。
        let over = self.bursts.len().saturating_sub(FIGURE_CAP);
        self.bursts.drain(..over);
    }

    pub fn tick(&mut self, dt: f32) {
        for b in &mut self.bursts {
            b.tick(dt);
        }
        self.bursts.retain(|b| b.alive());
        self.bubbles.tick(dt);
        self.hanabi.tick(dt);
        self.thunder.tick(dt);
        self.explosions.tick(dt);
        self.splashes.tick(dt);
        self.blazes.tick(dt);
        self.bloods.tick(dt);
    }

    pub fn is_empty(&self) -> bool {
        self.bursts.is_empty()
            && !self.shines()
            && self.bubbles.is_empty()
            && self.splashes.is_empty()
            && self.bloods.is_empty()
    }

    /// 光を貯めて現像する物 (花火・稲妻・爆発・炎) が出ているか。
    pub fn shines(&self) -> bool {
        !(self.hanabi.is_empty() && self.thunder.is_empty() && self.explosions.is_empty() && self.blazes.is_empty())
    }

    /// 今光っている物の、 光の見せ方 (何も無ければ `None`)。
    pub fn look(&self) -> Option<Look> {
        Look::mean(self.hanabi.looks().chain(self.thunder.looks()).chain(self.explosions.looks()).chain(self.blazes.looks()))
    }

    pub fn clear(&mut self) {
        self.bursts.clear();
        self.bubbles.clear();
        self.hanabi.clear();
        self.thunder.clear();
        self.explosions.clear();
        self.splashes.clear();
        self.blazes.clear();
        self.bloods.clear();
    }
}

/// 1 回に出す数を決める時の `count` の上限。
const PER_BURST_CAP_3D: usize = 8;
/// 同時に出ている、 形のある物の数の上限。
const FIGURE_CAP: usize = 160;

/// 模様を貼った形ではなく、 専用の描き方をするマテリアル。
#[cfg(test)]
pub const OWN_DRAWN: [FxMaterial; 6] = [
    FxMaterial::BUBBLE,
    FxMaterial::WATER,
    FxMaterial::FIRE,
    FxMaterial::LIGHTNING,
    FxMaterial::BLOOD,
    FxMaterial::AURA,
];

/// 画面の換算: world の 1 = この論理 px。
pub const WORLD_PX_PER_UNIT: f32 = 30.0;

/// その場に立つ物が育ち切る長さ (秒) と、 行き過ぎる度合い。
const GROW_S: f32 = 0.24;
const OVERSHOOT: f32 = 2.2;
/// その場に立つ物が薄れ始める所 (寿命に対する比)。
const DECAY_FROM: f32 = 0.35;

#[cfg(test)]
mod tests {
    use super::*;

    /// 形のある見た目の代表。
    const ICE: FxMaterial = FxMaterial::ICE;

    fn params(material: FxMaterial, count: u32, lifetime: f32) -> FxParams {
        FxParams { material, count, lifetime, ..FxParams::default() }
    }

    #[test]
    fn burst_は_count_の上限で切られる() {
        let made = |count| {
            let mut s = Fx3DState::default();
            s.burst(0.0, 0.0, &params(ICE, count, 1.0));
            s.bursts.len()
        };
        assert!(made(4) < made(8));
        assert_eq!(made(50), made(PER_BURST_CAP_3D as u32));
    }

    #[test]
    fn 寿命が切れたら消える() {
        let mut s = Fx3DState::default();
        s.burst(0.0, 0.0, &params(ICE, 4, 0.5));
        s.tick(1.0);
        assert!(s.bursts.is_empty());
    }

    /// 出してから、 余韻まで全部消えるまでの長さ (秒)。
    fn gone_after(p: &FxParams) -> f32 {
        const STEP_S: f32 = 1.0 / 240.0;
        let mut s = Fx3DState::default();
        s.burst(500.0, 800.0, p);
        (1..).find(|_| { s.tick(STEP_S); s.is_empty() }).unwrap_or(0) as f32 * STEP_S
    }

    #[test]
    fn 選んだ直後の設定では_次の一打の邪魔にならない短さで消える() {
        for material in FxMaterial::all() {
            let mut p = params(material, 12, 1.0);
            material.apply_motion(&mut p);
            // 花火だけは、 昇ってから開く分だけ長い。
            let limit = if material == FxMaterial::Hanabi { 0.9 } else { 0.62 };
            let took = gone_after(&p);
            assert!(took <= limit, "{}: {took:.2} 秒", material.label());
        }
    }

    #[test]
    fn 短くするとその分だけ早く消え_長くすると伸びる() {
        for material in FxMaterial::all() {
            let took = |lifetime| gone_after(&params(material, 12, lifetime));
            let full = material.full_s();
            let (short, natural, long) = (took(full * 0.25), took(full), took(full * 2.0));
            assert!((short / natural - 0.25).abs() < 0.05, "{}: {short:.2} / {natural:.2}", material.label());
            assert!(long > natural * 1.2 || material == FxMaterial::WATER, "{}: {long:.2} / {natural:.2}", material.label());
        }
    }

    #[test]
    fn 同時に描く数は全体上限で頭打ち() {
        let mut s = Fx3DState::default();
        for _ in 0..40 {
            s.burst(0.0, 0.0, &params(ICE, 8, 5.0));
        }
        assert_eq!(s.bursts.len(), FIGURE_CAP);
    }

    #[test]
    fn 専用の描き方をする物は形を使わず_clear_で消える() {
        for material in OWN_DRAWN.into_iter().chain([FxMaterial::Hanabi, FxMaterial::Spark, FxMaterial::Boom]) {
            let mut s = Fx3DState::default();
            s.burst(500.0, 800.0, &params(material, 8, 1.0));
            assert!(s.bursts.is_empty() && !s.is_empty(), "{material:?}");
            s.clear();
            assert!(s.is_empty(), "{material:?}");
        }
    }
}
