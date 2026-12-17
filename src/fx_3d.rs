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
    /// Index into murakumo's `MATERIAL_NAMES` (0..27).
    pub material_index: usize,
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
    seed: u32,
}

/// Sentinel `material_index` for the hanabifx-side composite "Boom"
/// effect. Past the last real murakumo material (26 = Aura), so it
/// can sit alongside them in the settings picker without colliding.
/// When burst() sees this, it ignores the normal single-material path
/// and spawns a hand-tuned combo of Explosion + Fire + Lightning +
/// Smoke for a kaboom feel.
pub const COMBO_BOOM: usize = 27;

/// Material name displayed in the settings UI for `COMBO_BOOM`.
/// murakumo's `MATERIAL_NAMES` array only covers 0..27, so callers
/// rendering a 28-pill picker fall back to this for index 27.
pub const COMBO_BOOM_NAME: &str = "Boom";

impl Fx3DState {
    /// Spawn `params.count` 3D particles from `(x, y)` using the same
    /// motion model as the 2D pool (direction up, spread cone, speed +
    /// gravity), then tag each with `material_index` for the shader.
    /// World radius shrinks vs the 2D pixel-radius so the unit-sphere
    /// procedural materials stay readable (`params.radius` in 2D is
    /// pixels; here we convert to world units with `WORLD_PX_PER_UNIT`
    /// = 30 so a 6-px slider value renders as a 0.2-unit sphere ≈
    /// 6 px on screen).
    pub fn burst(&mut self, x: f32, y: f32, params: &FxParams, material_index: usize) {
        // Composite "Boom" path: single hanabifx-side index that fans
        // out into multiple sub-bursts of real murakumo materials.
        // Bypasses the normal physics loop because each sub-particle
        // wants its own material / motion / lifetime.
        if material_index == COMBO_BOOM {
            self.burst_boom(x, y, params);
            return;
        }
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
            let jitter = self.rand_unit() - 0.5;
            let angle_offset = (t - 0.5) * spread_rad + jitter * 0.25;
            let angle = direction + angle_offset;
            let speed = params.speed * (0.75 + self.rand_unit() * 0.5);
            // Slight jitter only — held near WORLD_RADIUS so the
            // procedural shaders' unit-sphere assumption holds.
            let radius = WORLD_RADIUS * (0.85 + self.rand_unit() * 0.3);
            let color = pick_color(params.palette, i, t, self.next_rand());
            // Depth offset + z-velocity so bursts spread in 3 axes,
            // not just on the screen plane. Z range is small (~±0.6
            // world units, ~18 px on a 30 px/unit overlay) so the
            // burst still reads as "at the cursor" but parallax / FOV
            // foreshortening kicks in and the spheres clearly aren't
            // coplanar.
            let z = (self.rand_unit() - 0.5) * 1.2;
            let vz = (self.rand_unit() - 0.5) * 4.0;
            // Random unit vector for rotation axis. Box-Muller-ish
            // via two uniform samples on a sphere — good enough for
            // a per-particle visual axis, no need to be precise.
            let ax = self.rand_unit() * 2.0 - 1.0;
            let ay = self.rand_unit() * 2.0 - 1.0;
            let az = self.rand_unit() * 2.0 - 1.0;
            let len = (ax * ax + ay * ay + az * az).sqrt().max(1e-4);
            let rot_axis = [ax / len, ay / len, az / len];
            // 2–6 full turns/sec — visibly spinning but not nauseating.
            // Sign flips so half spin one way, half the other.
            let dir_sign = if self.next_rand() & 1 == 0 { 1.0 } else { -1.0 };
            let rot_speed = dir_sign
                * (std::f32::consts::TAU * (2.0 + self.rand_unit() * 4.0));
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
                radius,
                rot_axis,
                rot_speed,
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
            let ax = self.rand_unit() * 2.0 - 1.0;
            let ay = self.rand_unit() * 2.0 - 1.0;
            let az = self.rand_unit() * 2.0 - 1.0;
            let len = (ax * ax + ay * ay + az * az).sqrt().max(1e-4);
            let rot_axis = [ax / len, ay / len, az / len];
            let dir_sign = if self.next_rand() & 1 == 0 { 1.0 } else { -1.0 };
            let rot_speed = dir_sign
                * (std::f32::consts::TAU * (1.5 + self.rand_unit() * 3.0));
            let vz = (self.rand_unit() - 0.5) * 1.5;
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
                radius,
                rot_axis,
                rot_speed,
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
    }

    fn next_rand(&mut self) -> u32 {
        self.seed = self.seed.wrapping_mul(1664525).wrapping_add(1013904223);
        self.seed
    }
    fn rand_unit(&mut self) -> f32 {
        ((self.next_rand() >> 8) & 0xFFFF) as f32 / 65535.0
    }
}

/// murakumo `MATERIAL_NAMES` 上の Bubble。 key トリガの既定マテリアル。
pub const MATERIAL_BUBBLE: u32 = 0;

/// Per-material physics preset — each entry is
/// `(speed, gravity, lifetime)` in the same units the `FxParams`
/// sliders use (px/s, px/s², s). Index matches murakumo's
/// `MATERIAL_NAMES`. Picked so that the *physical metaphor* of each
/// material matches its motion: fire/smoke/bubbles rise, water/blood/
/// rock fall fast, lightning/slash/explosion stay where they hit and
/// fade. Settings UI applies this preset when the user picks a
/// material so sliders snap to sensible defaults without forbidding
/// further tweaks.
pub const MATERIAL_PRESETS: [(f32, f32, f32); 28] = [
    /*  0 Bubble    */ (150.0, -120.0, 2.0),
    /*  1 Glass     */ (280.0,  500.0, 1.0),
    /*  2 Portal    */ (100.0,    0.0, 0.9),
    /*  3 Grid      */ ( 80.0,    0.0, 1.0),
    /*  4 Water     */ (380.0,  800.0, 0.9),
    /*  5 Fire      */ (320.0, -260.0, 0.9),
    /*  6 Smoke     */ (120.0, -150.0, 1.8),
    /*  7 Aurora    */ (100.0,  -50.0, 2.0),
    /*  8 Hologram  */ (120.0,  -80.0, 1.5),
    /*  9 Crystal   */ (340.0,  600.0, 1.0),
    /* 10 Metal     */ (400.0,  900.0, 0.8),
    /* 11 Neon      */ ( 80.0,    0.0, 0.7),
    /* 12 Shield    */ ( 60.0,    0.0, 0.9),
    /* 13 Dissolve  */ ( 90.0,  -80.0, 1.3),
    /* 14 Lightning */ ( 50.0,    0.0, 0.35),
    /* 15 Lava      */ (300.0,  600.0, 1.0),
    /* 16 Ice       */ (320.0,  700.0, 0.9),
    /* 17 Cloud     */ (100.0, -100.0, 2.0),
    /* 18 Explosion */ (220.0,    0.0, 0.5),
    /* 19 Tornado   */ (200.0, -200.0, 1.2),
    /* 20 Skin      */ (260.0,  500.0, 1.0),
    /* 21 Rock      */ (340.0,  900.0, 1.0),
    /* 22 Field     */ ( 60.0,    0.0, 1.0),
    /* 23 Slash     */ (600.0,    0.0, 0.25),
    /* 24 Blood     */ (340.0,  700.0, 0.9),
    /* 25 Summon    */ ( 80.0,    0.0, 1.0),
    /* 26 Aura      */ ( 80.0,  -80.0, 1.5),
    // Boom is a composite — `speed` scales radial jet velocity,
    // `lifetime` scales the cascade length, `gravity` is unused
    // (each sub-particle sets its own).
    /* 27 Boom      */ (300.0,    0.0, 0.7),
];

/// 1 burst あたりの 3D particle 上限。murakumo の procedural shader
/// は ray-march が重くて 1 球あたり O(steps × pixels) かかるので、
/// M2 Max で 60fps を保つ実測上限。settings_ui の Count スライダー
/// 表示でも参照する。
pub const PER_BURST_CAP_3D: usize = 8;

/// material_index → 「Hue」 param のスロット index。murakumo 側で
/// `crates/murakumo/src/params.rs` の `material_params()` が返す
/// `ParamSpec` の並びに依存しているので、あちらに新しい param を
/// 追加して順番が変わる場合はここも合わせて直す必要がある。
///
/// `None` = その material は Hue param を持たない (Bubble / Water /
/// Smoke / Lava / Cloud / Explosion / Tornado)。hanabifx 側は
/// `set_param` 呼び出しを単純にスキップする。
pub const HUE_PARAM_INDEX: [Option<u32>; 28] = [
    /*  0 Bubble    */ None,
    /*  1 Glass     */ Some(1),
    /*  2 Portal    */ Some(1),
    /*  3 Grid      */ Some(3),
    /*  4 Water     */ None,
    /*  5 Fire      */ Some(6),
    /*  6 Smoke     */ None,
    /*  7 Aurora    */ Some(2),
    /*  8 Hologram  */ Some(2),
    /*  9 Crystal   */ Some(2),
    /* 10 Metal     */ Some(1),
    /* 11 Neon      */ Some(1),
    /* 12 Shield    */ Some(1),
    /* 13 Dissolve  */ Some(2),
    /* 14 Lightning */ Some(6),
    /* 15 Lava      */ None,
    /* 16 Ice       */ Some(2),
    /* 17 Cloud     */ None,
    /* 18 Explosion */ None,
    /* 19 Tornado   */ None,
    /* 20 Skin      */ Some(2),
    /* 21 Rock      */ Some(1),
    /* 22 Field     */ Some(1),
    /* 23 Slash     */ Some(0),
    /* 24 Blood     */ Some(0),
    /* 25 Summon    */ Some(0),
    /* 26 Aura      */ Some(0),
    /* 27 Boom      */ None, // composite — sub-burst が個別に色決定
];

/// その material に Hue スライダーを露出する価値があるかの判定。
/// settings_ui が「Hue 行を出すか / 出さないか」のためだけに使う。
pub fn material_has_hue(material_index: u32) -> bool {
    HUE_PARAM_INDEX
        .get(material_index as usize)
        .copied()
        .flatten()
        .is_some()
}

/// Overwrite the motion sliders on `params` with `MATERIAL_PRESETS[idx]`.
/// Leaves palette, spread, count, radius and twinkle alone — those are
/// orthogonal to material physics.
pub fn apply_material_preset(params: &mut FxParams, idx: usize) {
    if let Some(&(speed, gravity, lifetime)) = MATERIAL_PRESETS.get(idx) {
        params.speed = speed;
        params.gravity = gravity;
        params.lifetime = lifetime;
    }
}

/// Mirrors `fx_particle::pick_color`. Kept local rather than reused so
/// the 2D and 3D pools can diverge their colour schemes later without
/// dragging one along.
fn pick_color(palette: FxPalette, i: usize, t: f32, seed: u32) -> Color {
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

#[cfg(test)]
mod tests {
    use super::*;

    fn params(count: u32, lifetime: f32) -> FxParams {
        FxParams { count, lifetime, ..FxParams::default() }
    }

    #[test]
    fn burst_は_per_burst_上限で切られる() {
        let mut s = Fx3DState::default();
        s.burst(0.0, 0.0, &params(50, 1.0), 14);
        assert_eq!(s.bursts.len(), PER_BURST_CAP_3D);
    }

    #[test]
    fn boom_は複合でも_1_発ぶんだけ積む() {
        let mut s = Fx3DState::default();
        s.burst(0.0, 0.0, &params(8, 0.8), COMBO_BOOM);
        assert_eq!(s.bursts.len(), 1);
        assert_eq!(s.bursts[0].material_index, 18, "Explosion で描く");
    }

    #[test]
    fn 寿命が切れたら消える() {
        let mut s = Fx3DState::default();
        s.burst(0.0, 0.0, &params(4, 0.5), 5);
        s.tick(1.0);
        assert!(s.bursts.is_empty());
    }

    #[test]
    fn 同時に描く数は全体上限で頭打ち() {
        let mut s = Fx3DState::default();
        for _ in 0..20 {
            s.burst(0.0, 0.0, &params(8, 5.0), 14);
        }
        assert_eq!(s.bursts.len(), 32);
    }

    #[test]
    fn hue_表と_preset_表は全マテリアル_boom_込みで揃っている() {
        assert_eq!(HUE_PARAM_INDEX.len(), murakumo::MATERIAL_COUNT + 1);
        assert_eq!(MATERIAL_PRESETS.len(), murakumo::MATERIAL_COUNT + 1);
        assert_eq!(COMBO_BOOM, murakumo::MATERIAL_COUNT);
    }
}
