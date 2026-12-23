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

use crate::config::FxParams;
use crate::bubble::BubbleState;
use crate::hanabi::HanabiState;
use crate::material::FxMaterial;
use crate::palette::pick_color;
use crate::rng::Rng;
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
    /// Current rotation angle for this burst, in radians. Render
    /// builds the model matrix as `T * R(rot_axis, angle()) * S`.
    pub fn angle(&self) -> f32 {
        self.age * self.rot_speed
    }
}

#[derive(Default)]
pub struct Fx3DState {
    pub bursts: Vec<Fx3DBurst>,
    /// 花火はマテリアルの球ではなく火花の帯で描くので、 別に持つ。
    pub hanabi: HanabiState,
    /// シャボン玉も専用の描き方なので、 別に持つ。
    pub bubbles: BubbleState,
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
        // 花火・シャボン玉・Boom は、 球を撒く下の共通ループを通らない (それぞれ
        // 粒ごとに見た目 / 動き / 寿命が違う)。
        let material_index = match params.material {
            FxMaterial::Hanabi => return self.hanabi.launch(x, y, params),
            FxMaterial::BUBBLE => return self.bubbles.launch(x, y, params),
            FxMaterial::Boom => return self.burst_boom(x, y, params),
            FxMaterial::Murakumo(k) => k,
        };
        let shader_params = params.material.shader_params(params.hue_3d);
        // murakumo's procedural shaders assume the world sphere has
        // radius ~1.0 (the ray-marcher hardcodes `sphere_radius =
        // 1`). Forcing world radius = 1 keeps materials looking right
        // — `params.radius` is ignored in 3D mode (the slider in the
        // settings UI is informational only).
        const WORLD_RADIUS: f32 = 1.0;
        // Hard cap on total live bursts. murakumo materials ray-march
        // 40 steps per fragment + per-fragment arc math, so each
        // sphere costs O(steps × pixels). 32 concurrent + 2 per-burst
        // is the ceiling that still hits 60fps on M2 Max.
        const BURST_CAP: usize = 32;
        // Per-burst particle cap. 2D's `count` slider can go to 50
        // (great for tiny dots) but 3D materials are ~100× heavier
        // per particle. M2 Max でも 8 個並列なら 60fps を維持できる
        // (Lightning など重い material でも safe な上限) ので、3D
        // セクションでも Count スライダーを露出する代わりに
        // ここで天井を切っている。
        const PER_BURST_CAP: usize = PER_BURST_CAP_3D;

        let direction = std::f32::consts::FRAC_PI_2;
        let spread_rad = params.spread.to_radians();
        let count = (params.count.max(1) as usize).min(PER_BURST_CAP);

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
            let color = pick_color(params.palette, i, t, self.rng.next());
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
                rot_axis,
                rot_speed,
                pattern_seed: self.rng.range(0.0, PATTERN_SEED_MAX),
                opacity: params.opacity_3d,
                color,
            });
        }
        if self.bursts.len() > BURST_CAP {
            let drop_n = self.bursts.len() - BURST_CAP;
            self.bursts.drain(0..drop_n);
        }
    }

    /// Composite "Boom" spawner. A bomb going off in place: three
    /// concentric sub-bursts at the cursor with **no radial motion**.
    /// Earlier versions sprayed Fire particles outward, but that read
    /// as "debris flying" rather than "a bomb went off here". Real
    /// explosions are localized — the visual punch comes from the
    /// flash → fireball → smoke plume sequence at one point, not
    /// from particles travelling.
    ///
    /// The only non-static motion is the smoke drifting upward, which
    /// is the realistic aftermath of an in-place detonation.
    ///
    /// Colours are hardcoded; multiplicative tint in the shader
    /// preserves them directly. Palette is ignored on purpose — Boom
    /// has its own visual identity (white flash + orange fireball +
    /// gray smoke) and palette-tinting these into, say, blue produces
    /// muddy magenta that doesn't read as explosive.
    fn burst_boom(&mut self, x: f32, y: f32, params: &FxParams) {
        // No retain / cancel. Earlier the "grows with rapid hits"
        // problem came from Explosion(18)'s 1.33s `phase` cycle —
        // each burst rendered the shader at a different `expand`
        // value (0.15 → 0.95 over the cycle), so consecutive hits
        // visibly drew bigger spheres until the cycle wrapped. We
        // sidestep that entirely by using Fire(5), whose silhouette
        // is a fixed cone shape — only the internal noise pattern
        // animates over time, never the overall size. So parallel
        // hits (mouse + key) can coexist without one cancelling
        // the other, and each is the same size regardless of cadence.
        let life_scale = (params.lifetime / 0.8).clamp(0.2, 3.0);

        // (material, vx, vy, gravity, radius, lifetime_s, z, color_rgb).
        // Single Explosion(18) sphere. The shader now reads
        // material.x as a per-instance time when material.w < -0.5
        // (set in fx_3d_render.rs), so each burst gets its own phase
        // clock starting at 0 — consecutive Booms grow identically
        // from a small core to a chaotic fireball within their
        // 0.30s lifetime, instead of catching arbitrary points of
        // a global cycle.
        const PARTS: &[(usize, f32, f32, f32, f32, f32, f32, [f32; 3])] = &[
            (18, 0.0, 0.0, 0.0, 1.00, 0.30, 0.0, [1.00, 0.95, 0.78]),
        ];
        const BURST_CAP: usize = 32;
        for (mat, vx, vy, gravity, radius, life, z, rgb) in PARTS.iter().copied() {
            let ax = self.rng.unit() * 2.0 - 1.0;
            let ay = self.rng.unit() * 2.0 - 1.0;
            let az = self.rng.unit() * 2.0 - 1.0;
            let len = (ax * ax + ay * ay + az * az).sqrt().max(1e-4);
            let rot_axis = [ax / len, ay / len, az / len];
            let dir_sign = if self.rng.next() & 1 == 0 { 1.0 } else { -1.0 };
            let rot_speed = dir_sign
                * (std::f32::consts::TAU * (1.5 + self.rng.unit() * 3.0));
            let vz = (self.rng.unit() - 0.5) * 1.5;
            self.bursts.push(Fx3DBurst {
                pos: (x, y),
                vx,
                vy,
                z,
                vz,
                age: 0.0,
                lifetime: life * life_scale,
                gravity,
                material_index: mat,
                shader_params: None,
                radius,
                rot_axis,
                rot_speed,
                pattern_seed: self.rng.range(0.0, PATTERN_SEED_MAX),
                opacity: params.opacity_3d,
                color: Color::new(rgb[0], rgb[1], rgb[2], 1.0),
            });
        }
        if self.bursts.len() > BURST_CAP {
            let drop_n = self.bursts.len() - BURST_CAP;
            self.bursts.drain(0..drop_n);
        }
    }

    pub fn tick(&mut self, dt: f32) {
        for b in &mut self.bursts {
            b.tick(dt);
        }
        self.bursts.retain(|b| b.alive());
        self.hanabi.tick(dt);
        self.bubbles.tick(dt);
    }

    pub fn is_empty(&self) -> bool {
        self.bursts.is_empty() && self.hanabi.is_empty() && self.bubbles.is_empty()
    }

    pub fn clear(&mut self) {
        self.bursts.clear();
        self.hanabi.clear();
        self.bubbles.clear();
    }
}

/// 1 burst あたりの 3D particle 上限。murakumo の procedural shader
/// は ray-march が重くて 1 球あたり O(steps × pixels) かかるので、
/// M2 Max で 60fps を保つ実測上限。settings_ui の Count スライダー
/// 表示でも参照する。
pub const PER_BURST_CAP_3D: usize = 8;

/// 模様の種の幅。 模様 1 つの大きさ (1 前後) より十分広ければよい。
const PATTERN_SEED_MAX: f32 = 100.0;

#[cfg(test)]
mod tests {
    use super::*;

    fn params(material: FxMaterial, count: u32, lifetime: f32) -> FxParams {
        FxParams { material, count, lifetime, ..FxParams::default() }
    }

    #[test]
    fn burst_は_per_burst_上限で切られる() {
        let mut s = Fx3DState::default();
        s.burst(0.0, 0.0, &params(FxMaterial::LIGHTNING, 50, 1.0));
        assert_eq!(s.bursts.len(), PER_BURST_CAP_3D);
    }

    #[test]
    fn 模様の種は一個ごとに違い_出ている間は変わらない() {
        let mut s = Fx3DState::default();
        s.burst(0.0, 0.0, &params(FxMaterial::LIGHTNING, 8, 1.0));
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
    fn boom_は複合でも_1_発ぶんだけ積む() {
        let mut s = Fx3DState::default();
        s.burst(0.0, 0.0, &params(FxMaterial::Boom, 8, 0.8));
        assert_eq!(s.bursts.len(), 1);
        assert_eq!(murakumo::MATERIAL_NAMES[s.bursts[0].material_index], "Explosion");
    }

    #[test]
    fn 寿命が切れたら消える() {
        let mut s = Fx3DState::default();
        s.burst(0.0, 0.0, &params(FxMaterial::LIGHTNING, 4, 0.5));
        s.tick(1.0);
        assert!(s.bursts.is_empty());
    }

    #[test]
    fn 同時に描く数は全体上限で頭打ち() {
        let mut s = Fx3DState::default();
        for _ in 0..20 {
            s.burst(0.0, 0.0, &params(FxMaterial::LIGHTNING, 8, 5.0));
        }
        assert_eq!(s.bursts.len(), 32);
    }

    #[test]
    fn 花火とシャボン玉は球を使わず_clear_で消える() {
        for material in [FxMaterial::Hanabi, FxMaterial::BUBBLE] {
            let mut s = Fx3DState::default();
            s.burst(500.0, 800.0, &params(material, 8, 1.0));
            assert!(s.bursts.is_empty() && !s.is_empty(), "{material:?}");
            s.clear();
            assert!(s.is_empty(), "{material:?}");
        }
    }
}
