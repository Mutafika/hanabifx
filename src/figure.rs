//! マテリアルごとの、 形と出方。
//!
//! murakumo の模様はどんな形にも貼れる。 ここに無い物 (炎・煙・雲など) は球の中に
//! 描く体積の模様なので、 `fx_3d.rs` がそのまま球を撒く。

use std::f32::consts::{FRAC_PI_2, TAU};

use glam::{Quat, Vec3};
use sabitori::Color;

use crate::config::{FxPalette, FxParams};
use crate::fx_3d::{Fx3DBurst, WORLD_PX_PER_UNIT};
use crate::look::zoom;
use crate::material::FxMaterial;
use crate::palette::pick_color;
use crate::rng::Rng;
use crate::shape::Shape;

/// 1 種類の見た目の決めごと。 長さは world 単位 (1 = 30px)。
struct Figure {
    shape: Shape,
    /// 大きさの幅。
    size: (f32, f32),
    stage: Stage,
    /// パレットが既定の時の色 (模様に掛ける)。
    tint: [f32; 3],
    /// murakumo の既定から変えるパラメータ (名前と値)。
    tune: &'static [(&'static str, f32)],
}

#[derive(Clone, Copy)]
enum Stage {
    /// 飛び散る: `count` 1 つあたりの数、 はじめの散らばり、 1 秒に回る数。
    /// `upright` なら、 あまり傾けずに縦の軸で回す。
    Scatter { per_count: f32, from: f32, turns: f32, upright: bool },
    /// 地面から生える: 左右への開き (度)、 横の広がり、 生え揃うまでの時間差 (秒)。
    Sprout { fan: f32, reach: f32, stagger: f32 },
    /// その場に 1 つ: 傾き (度。 90 で床に寝る)、 持ち上げる高さ、 1 秒に回る数。
    Stand { lean: f32, lift: f32, turns: f32 },
    /// 大きさの違う物が、 時間差で重なって出る: 数、 時間差 (秒)。
    Ripple { times: usize, delay: f32 },
}

const WHITE: [f32; 3] = [1.0; 3];

fn figure(material: usize) -> Option<Figure> {
    use Stage::*;
    let scatter = |per_count, from, turns| Scatter { per_count, from, turns, upright: false };
    let (shape, size, stage, tint, tune): (_, _, _, _, &'static [_]) = match material {
        /* Glass    */ 1 => (Shape::Shard(0), (0.35, 1.25), scatter(3.0, 1.8, 0.7), [0.86, 1.0, 0.97], &[]),
        /* Portal   */ 2 => (Shape::Card, (4.2, 4.2), Stand { lean: 0.0, lift: 0.0, turns: 0.0 }, WHITE, &[]),
        /* Grid     */ 3 => (Shape::Card, (9.0, 9.0), Stand { lean: 68.0, lift: 0.0, turns: 0.0 }, WHITE, &[("Fade", 1.0)]),
        /* Aurora   */ 7 => (Shape::Curtain, (11.0, 11.0), Stand { lean: 0.0, lift: 3.0, turns: 0.0 }, WHITE, &[]),
        /* Hologram */ 8 => (Shape::Cube, (1.5, 1.5), Stand { lean: 18.0, lift: 1.5, turns: 0.18 }, WHITE, &[]),
        /* Crystal  */ 9 => (Shape::Gem(0), (2.2, 5.6), Sprout { fan: 62.0, reach: 0.5, stagger: 0.10 }, WHITE, &[]),
        /* Metal    */ 10 => (Shape::Nut, (0.42, 0.72), scatter(2.0, 0.3, 1.1), WHITE, &[("Saturation", 0.0)]),
        /* Neon     */ 11 => (Shape::Card, (2.0, 6.0), Ripple { times: 3, delay: 0.09 }, WHITE, &[]),
        /* Shield   */ 12 => (Shape::Dome, (4.0, 4.0), Stand { lean: 14.0, lift: 0.0, turns: 0.05 }, WHITE, &[]),
        /* Dissolve */ 13 => (Shape::Card, (2.6, 2.6), Stand { lean: 6.0, lift: 0.0, turns: 0.0 }, WHITE, &[]),
        /* Lava     */ 15 => (Shape::Boulder(0), (0.35, 0.95), scatter(1.6, 0.3, 0.5), WHITE, &[("Crack", 0.5), ("Glow", 1.4)]),
        /* Ice      */ 16 => (Shape::Chunk(0), (0.35, 1.05), scatter(2.0, 0.6, 0.7), [0.92, 0.98, 1.0], &[]),
        /* Skin     */ 20 => (Shape::Heart, (0.55, 1.05), Scatter { per_count: 1.0, from: 1.0, turns: 0.25, upright: true }, [1.05, 0.42, 0.85], &[]),
        /* Rock     */ 21 => (Shape::Boulder(0), (0.30, 1.15), scatter(2.0, 0.5, 0.6), [1.25, 1.22, 1.18], &[("Saturation", 0.1)]),
        /* Field    */ 22 => (Shape::Pillar(0), (1.4, 5.6), Sprout { fan: 20.0, reach: 3.0, stagger: 0.22 }, [1.25, 1.22, 1.18], &[("Saturation", 0.1)]),
        /* Slash    */ 23 => (Shape::Card, (6.5, 6.5), Stand { lean: 0.0, lift: 0.0, turns: 0.0 }, WHITE, &[]),
        /* Summon   */ 25 => (Shape::Card, (5.0, 5.0), Stand { lean: 66.0, lift: 0.0, turns: 0.0 }, WHITE, &[]),
        _ => return None,
    };
    Some(Figure { shape, size, stage, tint, tune })
}

const SLASH: usize = 23;

/// 出した所から上下に同じだけ広がる (上へ飛んだり伸びたりしない) か。
pub fn is_centered(material: usize) -> bool {
    figure(material).is_some_and(|f| matches!(f.shape, Shape::Card))
}

/// `(x, y)` に出す物を作る。 決めごとの無いマテリアルなら `None`。
pub fn cast(material: usize, (x, y): (f32, f32), p: &FxParams, count: usize, r: &mut Rng) -> Option<Vec<Fx3DBurst>> {
    let Figure { shape, size, stage, tint, tune } = figure(material)?;
    let mut shader_params = FxMaterial::Murakumo(material).shader_params(p.hue_3d).unwrap_or_else(|| murakumo::default_values(material));
    for (value, spec) in shader_params.iter_mut().zip(murakumo::material_params(material)) {
        if let Some((_, tuned)) = tune.iter().find(|(name, _)| *name == spec.name) {
            *value = *tuned;
        }
    }
    let px = WORLD_PX_PER_UNIT;
    let ink = |i: usize, t: f32, r: &mut Rng| match p.palette {
        FxPalette::Default => Color::new(tint[0], tint[1], tint[2], 1.0),
        palette => pick_color(palette, i, t, r.next()),
    };
    let still = |radius: f32, color: Color| Fx3DBurst {
        pos: (x, y),
        vx: 0.0,
        vy: 0.0,
        z: 0.0,
        vz: 0.0,
        age: 0.0,
        lifetime: p.lifetime,
        gravity: 0.0,
        material_index: material,
        shader_params: Some(shader_params),
        radius,
        zoom: zoom((x, y), p),
        shape,
        rest: Quat::IDENTITY,
        rooted: true,
        rot_axis: [0.0, 1.0, 0.0],
        rot_speed: 0.0,
        pattern_seed: 0.0,
        opacity: p.opacity_3d,
        color,
    };
    let made = match stage {
        Stage::Scatter { per_count, from, turns, upright } => {
            let n = (count as f32 * per_count).round().max(1.0) as usize;
            let cone = p.spread.to_radians();
            (0..n)
                .map(|i| {
                    let t = (i as f32 + 0.5) / n as f32;
                    let angle = FRAC_PI_2 + (t - 0.5) * cone + r.range(-0.2, 0.2);
                    // 小さいかけらほど数が多く、 速い。
                    let small = r.unit();
                    let speed = p.speed * r.range(0.35, 1.0) * (0.75 + 0.5 * small);
                    let (sin, cos) = r.range(0.0, TAU).sin_cos();
                    let away = from * r.unit().sqrt() * px;
                    Fx3DBurst {
                        pos: (x + cos * away, y + sin * away),
                        vx: angle.cos() * speed,
                        vy: -angle.sin() * speed,
                        z: r.range(-1.0, 1.0),
                        vz: r.range(-3.0, 3.0),
                        gravity: p.gravity,
                        shape: shape.variant(r.next() >> 8),
                        rest: if upright {
                            Quat::from_rotation_z(r.range(-0.4, 0.4)) * Quat::from_rotation_y(r.range(-0.6, 0.6))
                        } else {
                            Quat::from_euler(glam::EulerRot::XYZ, r.range(0.0, TAU), r.range(0.0, TAU), r.range(0.0, TAU))
                        },
                        rooted: false,
                        rot_axis: if upright {
                            [0.0, 1.0, 0.0]
                        } else {
                            Vec3::new(r.range(-1.0, 1.0), r.range(-1.0, 1.0), r.range(0.2, 1.0)).normalize().to_array()
                        },
                        rot_speed: TAU * turns * r.range(0.4, 1.6) * if r.unit() < 0.5 { -1.0 } else { 1.0 },
                        ..still(size.1 + (size.0 - size.1) * small.sqrt(), ink(i, t, r))
                    }
                })
                .collect()
        }
        Stage::Sprout { fan, reach, stagger } => (0..count)
            .map(|i| {
                // 真ん中から左右へ順に。
                let side = if i % 2 == 0 { 1.0 } else { -1.0 };
                let out = side * (i as f32 / 2.0).ceil() / (count as f32 / 2.0).max(1.0);
                let lean = -(out * fan + r.range(-7.0, 7.0)).to_radians();
                let tall = 1.0 - 0.8 * out.abs();
                Fx3DBurst {
                    pos: (x + out * reach * px, y),
                    z: r.range(-0.8, 0.8) + 0.8 * out.abs(),
                    age: -stagger * out.abs(),
                    shape: shape.variant(r.next() >> 8),
                    rest: Quat::from_rotation_z(lean) * Quat::from_rotation_x(r.range(0.0, 0.35)) * Quat::from_rotation_y(r.range(0.0, TAU)),
                    ..still((size.0 + (size.1 - size.0) * tall) * r.range(0.72, 1.1), ink(i, out.abs(), r))
                }
            })
            .collect(),
        Stage::Stand { lean, lift, turns } => {
            // 斬撃だけは、 毎回違う向きに走る。
            let roll = if material == SLASH { r.range(-0.9, 0.9) } else { 0.0 };
            vec![Fx3DBurst {
                pos: (x, y - lift * px),
                // 板は上の端を奥へ倒し、 立体は上の面が見えるようこちらへ倒す。
                rest: Quat::from_rotation_x(if matches!(shape, Shape::Card) { -lean } else { lean }.to_radians())
                    * Quat::from_rotation_z(roll),
                rot_speed: TAU * turns,
                ..still(size.1, ink(0, 0.0, r))
            }]
        }
        Stage::Ripple { times, delay } => (0..times)
            .map(|i| {
                let t = i as f32 / (times.max(2) - 1) as f32;
                Fx3DBurst {
                    z: 0.1 * i as f32,
                    age: -delay * i as f32,
                    rest: Quat::from_rotation_z(r.range(0.0, TAU)),
                    ..still(size.0 + (size.1 - size.0) * t, ink(i, t, r))
                }
            })
            .collect(),
    };
    Some(made)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make(name: &str, count: usize) -> Vec<Fx3DBurst> {
        let material = FxMaterial::from_slug(name).unwrap();
        let mut p = FxParams { material, ..Default::default() };
        material.apply_motion(&mut p);
        let FxMaterial::Murakumo(k) = material else { unreachable!() };
        cast(k, (500.0, 400.0), &p, count, &mut Rng::default()).unwrap_or_default()
    }

    #[test]
    fn 球のまま飛ぶのは体積の模様だけ() {
        for k in 0..murakumo::MATERIAL_COUNT {
            // 泡・水・稲妻・爆発は専用の描き方がある。
            let own = [FxMaterial::BUBBLE, FxMaterial::WATER, FxMaterial::LIGHTNING, FxMaterial::EXPLOSION];
            if own.contains(&FxMaterial::Murakumo(k)) { continue; }
            // Fire, Smoke, Cloud, Tornado, Blood, Aura
            let volume = [5, 6, 17, 19, 24, 26].contains(&k);
            assert_eq!(figure(k).is_none(), volume, "{}", murakumo::MATERIAL_NAMES[k]);
        }
    }

    #[test]
    fn 微調整の名前は_murakumo_にある() {
        for k in 0..murakumo::MATERIAL_COUNT {
            for (name, value) in figure(k).map_or(&[][..], |f| f.tune) {
                let spec = murakumo::material_params(k).iter().find(|s| s.name == *name);
                assert!(spec.is_some_and(|s| (s.min..=s.max).contains(value)), "{} / {name}", murakumo::MATERIAL_NAMES[k]);
            }
        }
    }

    #[test]
    fn 飛び散る物は数に応じて増え_立つ物は一つだけ動かない() {
        assert_eq!(make("rock", 4).len() * 2, make("rock", 8).len());
        for name in ["portal", "summon", "shield"] {
            let made = make(name, 8);
            assert!(made.len() == 1 && made[0].vx == 0.0 && made[0].gravity == 0.0, "{name}");
        }
    }

    #[test]
    fn 生える物は真ん中が高く_外側ほど遅れて出る() {
        let made = make("crystal", 8);
        assert_eq!(made.len(), 8);
        assert!(made[0].radius > made[7].radius && made[0].age > made[7].age);
    }
}
