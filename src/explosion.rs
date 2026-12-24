//! 爆発: もくもくと膨らむ火の玉 → 冷めて煙になり、 昇りながら千切れて消える。
//! 同時に、 溶けた破片が尾を引いて飛び散る。
//!
//! 火の玉と煙の中身は murakumo の `BlastPass`、 破片は `EmberPass` が描く。 ここは
//! 塊ごとの膨らみ方・冷め方と、 破片の飛び方を決める。 光るのは火の玉と破片だけで、 周りは
//! 光らせない (閃光もにじみも無し)。 座標は論理 px。

use murakumo::{Blast, Emitter};

use crate::config::FxParams;
use crate::look::{paced, zoom, Look};
use crate::math::{add, length, mix, scale, smoothstep, ToWorld, Vec3, Zoom};
use crate::palette::ink;
use crate::rng::Rng;

/// 同時に描く数。 超えたら古い方から消す。
const MAX_EXPLOSIONS: usize = 10;
/// `speed` (px/s) に掛けて、 火の玉の半径 (px) にする時間。
const SIZE_S: f32 = 0.23;
/// 本体の周りに少し遅れて噴き出す塊の数と、 大きさ・ずれ (本体の半径を 1 として)・遅れ (秒)。
const SIDE_PUFFS: usize = 4;
const SIDE_SIZE: (f32, f32) = (0.42, 0.68);
const SIDE_SHIFT: (f32, f32) = (0.45, 0.85);
const SIDE_DELAY_S: (f32, f32) = (0.01, 0.08);
/// 膨らむ速さ (1/s) と、 出た瞬間の大きさ、 煙になってから広がる分。
const GROW: f32 = 11.0;
const NEWBORN: f32 = 0.22;
const SPREAD_OUT: f32 = 0.45;
/// 冷める速さ: 寿命に対する比。
const COOLING: f32 = 0.21;
/// 煙が千切れ始める所と、 薄れ始める所 (寿命に対する比)。
const TEAR_FROM: f32 = 0.22;
const THIN_FROM: f32 = 0.16;
/// 煙が昇る速さ (半径/秒)。
const RISE: f32 = 0.75;

/// 破片の数 (`count` 1 つあたり)、 勢いのばらつき (`speed` に掛ける)、 空気抵抗、 燃える
/// 長さ (寿命に対する比)。
const SHARDS_PER_COUNT: f32 = 7.0;
const MAX_SHARDS: usize = 260;
const SHARD_SPEED: (f32, f32) = (0.35, 2.3);
const SHARD_DRAG: (f32, f32) = (1.8, 4.2);
const SHARD_BURN: (f32, f32) = (0.22, 0.75);
const SHARD_LIGHT: (f32, f32) = (4.0, 12.0);
const SHARD_WIDTH_PX: (f32, f32) = (0.9, 2.0);
const SHARD_STREAK_S: f32 = 0.045;
/// 火の粉をこぼす破片の割合と、 こぼし方。
const TRAILING_SHARE: f32 = 0.35;
const TRAIL_RATE: f32 = 150.0;
const TRAIL_LIFE_S: f32 = 0.42;
const TRAIL_WIDTH_PX: f32 = 0.9;
const TRAIL_LIGHT: f32 = 1.3;
/// 破片の色: 飛び出した時と、 冷めた時。
const HOT: Vec3 = [1.0, 0.86, 0.60];
const COOL: Vec3 = [1.0, 0.30, 0.05];
/// 形の種の幅。
const SEED_MAX: f32 = 60.0;

struct Puff {
    /// 本体の中心からのずれ (px)。
    shift: Vec3,
    radius_px: f32,
    delay: f32,
    seed: f32,
}

struct Shard {
    vel: Vec3,
    drag: f32,
    burn_s: f32,
    width_px: f32,
    light: f32,
    trailing: bool,
    seed: u32,
}

struct Explosion {
    center: Vec3,
    radius_px: f32,
    puffs: Vec<Puff>,
    shards: Vec<Shard>,
    gravity: f32,
    /// 破片の色 (熱い時、 冷めた時)。
    colors: [Vec3; 2],
    look: Look,
    zoom: Zoom,
    age: f32,
    /// 時間の進む倍率。
    pace: f32,
    life: f32,
}

impl Explosion {
    fn alive(&self) -> bool {
        let shards = self.shards.iter().map(|s| s.burn_s + if s.trailing { TRAIL_LIFE_S } else { 0.0 });
        self.age < shards.fold(self.life + SIDE_DELAY_S.1, f32::max)
    }

    fn blast(&self, puff: &Puff, to: &ToWorld) -> Option<Blast> {
        let t = self.age - puff.delay;
        let u = t / self.life;
        if !(0.0..1.0).contains(&u) {
            return None;
        }
        let swell = NEWBORN + (1.0 - NEWBORN) * (1.0 - (-GROW * t).exp());
        let worn = smoothstep(TEAR_FROM, 1.0, u);
        // はじめは勢いで広がり、 冷めてからは軽い煙として昇る。
        let lift = RISE * self.radius_px * (t - (1.0 - (-3.0 * t).exp()) / 3.0);
        let center = add(add(self.center, scale(puff.shift, swell)), [0.0, -lift, 0.0]);
        Some(Blast {
            center: to.point(center),
            radius: puff.radius_px * swell * (1.0 + SPREAD_OUT * u) * to.per_px,
            heat: (-u / COOLING).exp(),
            worn,
            density: (1.0 - smoothstep(THIN_FROM, 1.0, u)) * self.look.gain.min(1.0),
            churn: 0.9 * (1.0 - (-5.0 * t).exp()) + 0.5 * t,
            seed: puff.seed,
        })
    }

    fn shard(&self, s: &Shard, to: &ToWorld) -> Emitter {
        let left = (1.0 - self.age / s.burn_s).max(0.0);
        let color = mix(self.colors[1], self.colors[0], left);
        let trail = if s.trailing { TRAIL_RATE } else { 0.0 };
        Emitter {
            origin: to.point(self.center),
            drag: s.drag,
            velocity: to.vector(s.vel),
            gravity: to.vector([0.0, self.gravity, 0.0]),
            age: self.age,
            burn_s: s.burn_s,
            head_color: scale(color, s.light * self.look.gain * left.sqrt()),
            head_width: s.width_px * to.per_px,
            core: 1.0,
            streak_s: SHARD_STREAK_S,
            blur_s: SHARD_STREAK_S * 0.4,
            ember_color: scale(self.colors[0], TRAIL_LIGHT * self.look.gain),
            ember_width: TRAIL_WIDTH_PX * to.per_px,
            rate: trail,
            life: TRAIL_LIFE_S,
            shed_s: s.burn_s * 0.8,
            inherit: 0.15,
            fall: 60.0 * to.per_px,
            scatter: 26.0 * to.per_px,
            turbulence: 16.0 * to.per_px,
            glitter: 0.35,
            seed: s.seed,
            ..Emitter::default()
        }
    }

    fn collect(&self, to: &ToWorld, blasts: &mut Vec<Blast>, emitters: &mut Vec<Emitter>) {
        let to = &to.zoomed(self.zoom);
        blasts.extend(self.puffs.iter().filter_map(|p| self.blast(p, to)));
        emitters.extend(self.shards.iter().map(|s| self.shard(s, to)).filter(|e| !e.is_out()));
    }
}

#[derive(Default)]
pub struct ExplosionState {
    explosions: Vec<Explosion>,
    rng: Rng,
}

impl ExplosionState {
    /// `(x, y)` で 1 つ爆発させる。 `speed` は大きさと破片の勢い、 `count` は破片の数、
    /// `spread` は破片の飛ぶ範囲、 `lifetime` は煙が消えるまでの長さ。
    pub fn launch(&mut self, x: f32, y: f32, params: &FxParams) {
        let (params, pace) = &paced(params);
        let r = &mut self.rng;
        let radius_px = params.speed * SIZE_S;
        let mut puffs = Vec::with_capacity(SIDE_PUFFS + 1);
        // 奥の塊から順に描くので、 遅れて噴き出す塊は奥と手前に分ける。
        let turn = r.range(0.0, std::f32::consts::TAU);
        for i in 0..SIDE_PUFFS {
            let around = turn + (i as f32 + r.range(-0.3, 0.3)) * std::f32::consts::TAU / SIDE_PUFFS as f32;
            let shift = radius_px * r.range(SIDE_SHIFT.0, SIDE_SHIFT.1);
            puffs.push(Puff {
                shift: [around.cos() * shift, around.sin() * shift * 0.8, 0.0],
                radius_px: radius_px * r.range(SIDE_SIZE.0, SIDE_SIZE.1),
                delay: r.range(SIDE_DELAY_S.0, SIDE_DELAY_S.1),
                seed: r.range(0.0, SEED_MAX),
            });
        }
        puffs.insert(SIDE_PUFFS / 2, Puff { shift: [0.0; 3], radius_px, delay: 0.0, seed: r.range(0.0, SEED_MAX) });

        let count = ((params.count.max(1) as f32 * SHARDS_PER_COUNT) as usize).min(MAX_SHARDS);
        let half = (params.spread.clamp(0.0, 360.0) * 0.5).to_radians();
        let shards = (0..count)
            .map(|_| {
                // 速い破片は少ない。
                let u = r.unit();
                let speed = params.speed * (SHARD_SPEED.0 + (SHARD_SPEED.1 - SHARD_SPEED.0) * u * u);
                let angle = r.range(-half, half);
                let dir = [angle.sin(), -angle.cos(), r.range(-0.9, 0.9)];
                Shard {
                    vel: scale(dir, speed / length(dir)),
                    drag: r.range(SHARD_DRAG.0, SHARD_DRAG.1),
                    burn_s: params.lifetime * r.range(SHARD_BURN.0, SHARD_BURN.1),
                    width_px: r.range(SHARD_WIDTH_PX.0, SHARD_WIDTH_PX.1),
                    light: r.range(SHARD_LIGHT.0, SHARD_LIGHT.1),
                    trailing: r.unit() < TRAILING_SHARE,
                    seed: r.next(),
                }
            })
            .collect();
        let colors = [HOT, COOL].map(|color| ink(params.palette, r).unwrap_or(color));
        self.explosions.push(Explosion {
            center: [x, y, 0.0],
            radius_px,
            puffs,
            shards,
            gravity: params.gravity,
            colors,
            look: Look { glow: 0.0, ..Look::of(params) },
            zoom: zoom((x, y), params),
            age: 0.0,
            pace: *pace,
            life: params.lifetime,
        });
        let over = self.explosions.len().saturating_sub(MAX_EXPLOSIONS);
        self.explosions.drain(..over);
    }

    pub fn tick(&mut self, dt: f32) {
        self.explosions.retain_mut(|e| {
            e.age += dt * e.pace;
            e.alive()
        });
    }

    pub fn is_empty(&self) -> bool {
        self.explosions.is_empty()
    }

    pub fn clear(&mut self) {
        self.explosions.clear();
    }

    pub fn looks(&self) -> impl Iterator<Item = Look> {
        self.explosions.iter().map(|e| e.look)
    }

    pub fn collect(&self, to: &ToWorld, blasts: &mut Vec<Blast>, emitters: &mut Vec<Emitter>) {
        for e in &self.explosions {
            e.collect(to, blasts, emitters);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::material::FxMaterial;

    const TO: ToWorld = ToWorld { center: (0.0, 0.0), per_px: 1.0 };

    fn params() -> FxParams {
        FxMaterial::Boom.natural()
    }

    fn after(p: &FxParams, seconds: f32) -> (Vec<Blast>, Vec<Emitter>, ExplosionState) {
        let mut s = ExplosionState::default();
        s.launch(300.0, 300.0, p);
        s.tick(seconds);
        let (mut blasts, mut emitters) = (Vec::new(), Vec::new());
        s.collect(&TO, &mut blasts, &mut emitters);
        (blasts, emitters, s)
    }

    fn body(blasts: &[Blast]) -> Blast {
        *blasts.iter().max_by(|a, b| a.radius.total_cmp(&b.radius)).expect("本体")
    }

    #[test]
    fn 早回ししても_同じ所まで進めば同じ絵になる() {
        let at = |lifetime: f32| after(&FxParams { lifetime, ..params() }, lifetime * 0.3);
        let (quick, natural) = (at(0.3), at(FxMaterial::Boom.full_s()));
        assert_eq!((quick.0.len(), quick.1.len()), (natural.0.len(), natural.1.len()));
        for (a, b) in quick.0.iter().zip(&natural.0) {
            assert!((a.radius - b.radius).abs() < 0.1 && (a.center[1] - b.center[1]).abs() < 0.1, "{a:?} / {b:?}");
        }
    }

    #[test]
    fn 膨らんで_冷めて_煙になって昇る() {
        let p = params();
        let at = |s: f32| body(&after(&p, s).0);
        let (start, ball, smoke) = (at(0.01), at(0.25), at(p.lifetime * 0.7));
        assert!(ball.radius > start.radius * 2.0, "{} → {}", start.radius, ball.radius);
        assert!(start.heat > 0.9 && ball.heat < 0.5 && smoke.heat < 0.05, "{} {} {}", start.heat, ball.heat, smoke.heat);
        assert!(smoke.worn > ball.worn && smoke.density < ball.density);
        assert!(smoke.center[1] > ball.center[1] + 10.0, "煙は昇る");
        assert!(after(&p, 5.0).2.is_empty());
    }

    #[test]
    fn 周りは光らない() {
        let p = FxParams { glow_3d: 3.0, ..params() };
        for seconds in [0.0, 0.01, 0.05, 0.2] {
            let (_, emitters, s) = after(&p, seconds);
            assert!(emitters.iter().all(|e| e.head_width <= SHARD_WIDTH_PX.1), "破片より大きな光は出さない");
            assert!(s.looks().all(|l| l.glow == 0.0), "Glow を上げてもにじまない");
        }
    }

    #[test]
    fn 破片の数は_count_で_大きさは_speed_で変わる() {
        let shards = |count| after(&FxParams { count, ..params() }, 0.01).1.len();
        assert!(shards(20) > shards(5) * 3, "{} / {}", shards(5), shards(20));
        let size = |speed| body(&after(&FxParams { speed, ..params() }, 0.3).0).radius;
        assert!((size(800.0) / size(400.0) - 2.0).abs() < 0.05);
    }

    #[test]
    fn 破片は_spread_の範囲へ飛ぶ() {
        let (_, emitters, _) = after(&FxParams { spread: 90.0, ..params() }, 0.1);
        for e in &emitters {
            assert!(e.velocity[1] >= e.velocity[0].abs() - 1e-2, "上へ 45 度まで {:?}", e.velocity);
        }
    }

    #[test]
    fn 連打しても数は上限で止まる() {
        let mut s = ExplosionState::default();
        for _ in 0..40 {
            s.launch(100.0, 300.0, &params());
        }
        assert_eq!(s.explosions.len(), MAX_EXPLOSIONS);
    }
}
