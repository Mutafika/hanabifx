//! 稲妻の周りを走る火花 (`FxMaterial::Spark`)。
//!
//! 1 本ごとに、 通る道を先に決めておく。 光るのは道の一部だけで、 それが細かい形を
//! 変えながら先へ走り抜ける。 道は、 落ちた所から床を這う物と、 幹に巻き付く物の 2 種類。

use std::f32::consts::{PI, TAU};

use super::{crack, push_path, Segment, KINK};
use crate::config::FxParams;
use crate::math::{add, mix, on_floor, smoothstep, sub, Vec3};
use crate::rng::Rng;

/// 本数 (`count` 1 つあたり): 床を這う物、 幹に巻き付く物。 と、 それぞれの上限。
const ON_FLOOR: f32 = 2.4;
const ON_TRUNK: f32 = 1.5;
const MAX_EACH: usize = 60;
/// 走り抜ける時間 (秒) と、 走り出しの偏り (大きいほど落ちた直後に集まる)。
const RUN_S: (f32, f32) = (0.12, 0.30);
const EARLY: f32 = 1.15;
/// 一度に光る長さ (道の長さに対する比)。
const SPAN: (f32, f32) = (0.45, 0.80);
/// 細かい形が変わる速さ (1/s) と、 折れ曲がりの激しさ (幹を 1 として)、 明るさのちらつき。
const RESHAPE_HZ: f32 = 30.0;
const KINKY: f32 = 3.2;
const FLICKER: (f32, f32) = (0.45, 1.0);
/// 太さと明るさ (幹を 1 として)。
const WIDTH: f32 = 0.50;
const LIGHT: (f32, f32) = (0.12, 0.34);
/// 筋の両端が細く消えていく長さ (筋の長さに対する比): 後ろ、 先頭。
const TAPER: (f32, f32) = (0.55, 0.12);
/// 脇に出る短い枝: 出る割合と長さ (px)。
const TWIG_SHARE: f32 = 0.55;
const TWIG_PX: (f32, f32) = (8.0, 26.0);

/// 道の節の数と、 一度に光る所の節の数。
const WAYPOINTS: usize = 10;
const JOINTS: usize = 3;
/// 床の道: 長さ (px)、 節ごとに曲がる角度 (rad)、 途中で跳ねる高さ (px)。
const FLOOR_PX: (f32, f32) = (70.0, 210.0);
const WANDER: f32 = 0.55;
const HOP_PX: f32 = 34.0;
/// 幹に巻き付く道: 長さ (幹に対する比)、 幹からの離れ (px)、 巻く数。
const COIL_SHARE: (f32, f32) = (0.12, 0.32);
const COIL_PX: (f32, f32) = (12.0, 40.0);
const COIL_TURNS: (f32, f32) = (0.6, 1.6);

pub struct Runner {
    route: Vec<Vec3>,
    /// 走り出す時刻 (幹が届いてからの秒)。
    start: f32,
    run_s: f32,
    span: f32,
    light: f32,
    seed: u32,
}

/// `trunk` と `foot` の周りを走る分をまとめて作る。 床では `params.lifetime` が尽きるまで、
/// 幹では稲妻が光っている `bolt_s` 秒の間だけ走る。
pub fn scatter(r: &mut Rng, trunk: &[Vec3], foot: (f32, f32), bolt_s: f32, params: &FxParams) -> Vec<Runner> {
    let many = |per_count: f32| ((params.count.max(1) as f32 * per_count).ceil() as usize).min(MAX_EACH);
    let (floor, coils) = (many(ON_FLOOR), many(ON_TRUNK));
    let turn = r.range(0.0, TAU);
    (0..floor + coils)
        .map(|i| {
            let (route, until) = if i < floor {
                let heading = turn + (i as f32 + r.range(-0.4, 0.4)) * TAU / floor as f32;
                (floor_route(r, foot, heading), params.lifetime)
            } else {
                (coil_route(r, trunk), bolt_s)
            };
            let run_s = r.range(RUN_S.0, RUN_S.1).min(until);
            Runner {
                route,
                start: (until - run_s) * r.unit().powf(EARLY),
                run_s,
                span: r.range(SPAN.0, SPAN.1),
                light: r.range(LIGHT.0, LIGHT.1),
                seed: r.next(),
            }
        })
        .collect()
}

/// `foot` から `heading` の向きへ、 ふらつきながら床を這う道。
fn floor_route(r: &mut Rng, foot: (f32, f32), mut heading: f32) -> Vec<Vec3> {
    let step = r.range(FLOOR_PX.0, FLOOR_PX.1) / WAYPOINTS as f32;
    // 高く跳ねる物は少ない。
    let hop = HOP_PX * r.unit().powi(2);
    let (mut right, mut near) = (0.0, 0.0);
    (0..=WAYPOINTS)
        .map(|i| {
            let up = hop * (PI * i as f32 / WAYPOINTS as f32).sin();
            let here = on_floor(foot, [right, up, near]);
            heading += r.range(-WANDER, WANDER);
            right += heading.cos() * step;
            near += heading.sin() * step;
            here
        })
        .collect()
}

/// 幹の途中から離れて、 巻き付きながら進み、 また幹へ戻る道。
fn coil_route(r: &mut Rng, trunk: &[Vec3]) -> Vec<Vec3> {
    let share = r.range(COIL_SHARE.0, COIL_SHARE.1);
    let from = r.range(0.0, 1.0 - share);
    let (away, turns, phase) = (r.range(COIL_PX.0, COIL_PX.1), r.range(COIL_TURNS.0, COIL_TURNS.1), r.range(0.0, TAU));
    let mut route: Vec<Vec3> = (0..=WAYPOINTS)
        .map(|i| {
            let t = i as f32 / WAYPOINTS as f32;
            let away = away * (PI * t).sin();
            let (sin, cos) = (phase + turns * TAU * t).sin_cos();
            add(along(trunk, from + share * t), [cos * away, 0.0, sin * away])
        })
        .collect();
    if r.unit() < 0.5 {
        route.reverse();
    }
    route
}

/// 折れ線の、 根元から `t` (0..=1) の所。
fn along(path: &[Vec3], t: f32) -> Vec3 {
    let at = t.clamp(0.0, 1.0) * (path.len() - 1) as f32;
    let i = (at as usize).min(path.len() - 2);
    mix(path[i], path[i + 1], at - i as f32)
}

impl Runner {
    /// 走り終わる時刻。
    pub fn end_s(&self) -> f32 {
        self.start + self.run_s
    }

    /// 幹が届いて `since` 秒後に光っている所を積む。
    pub fn light_up(&self, since: f32, out: &mut Vec<Segment>) {
        let u = (since - self.start) / self.run_s;
        if !(0.0..1.0).contains(&u) {
            return;
        }
        let head = u * (1.0 + self.span);
        let (tail, head) = ((head - self.span).max(0.0), head.min(1.0));
        let r = &mut Rng::seeded(self.seed, (since * RESHAPE_HZ) as u32);
        let light = self.light * r.range(FLICKER.0, FLICKER.1);

        let joint = |i: usize| along(&self.route, tail + (head - tail) * i as f32 / JOINTS as f32);
        let mut path = vec![joint(0)];
        for i in 0..JOINTS {
            path.extend(crack(r, joint(i), joint(i + 1), KINK * KINKY).into_iter().skip(1));
        }
        let body = |t: f32| smoothstep(0.0, TAPER.0, t) * (0.3 + 0.7 * smoothstep(0.0, TAPER.1, 1.0 - t));
        push_path(out, &path, (0.0, 0.0), false, |t| (WIDTH * (0.5 + 0.5 * body(t)), light * body(t)));

        if r.unit() < TWIG_SHARE {
            let at = r.range(0.35, 0.95);
            let from = path[(at * (path.len() - 1) as f32) as usize];
            let ahead = sub(joint(JOINTS), joint(0));
            let len = r.range(TWIG_PX.0, TWIG_PX.1);
            let turn = r.range(25.0, 80.0) * if r.unit() < 0.5 { -1.0 } else { 1.0 };
            let twig = super::branch(r, from, ahead, turn, len);
            push_path(out, &twig, (0.0, 0.0), false, |t| (WIDTH * 0.7 * (1.0 - 0.7 * t), light * at * 0.7 * (1.0 - t)));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::math::length;

    const FOOT: (f32, f32) = (400.0, 500.0);
    const BOLT_S: f32 = 0.5;

    fn made(count: u32) -> Vec<Runner> {
        let trunk = [[380.0, 0.0, 0.0], [430.0, 250.0, 0.0], [400.0, 500.0, 0.0]];
        scatter(&mut Rng::default(), &trunk, FOOT, BOLT_S, &FxParams { count, lifetime: 0.9, ..FxParams::default() })
    }

    fn lit(x: &Runner, u: f32) -> Vec<Segment> {
        let mut out = Vec::new();
        x.light_up(x.start + x.run_s * u, &mut out);
        out
    }

    #[test]
    fn 数は_count_で増えて_寿命の内に走り終わる() {
        assert!(made(12).len() > made(3).len() * 3);
        assert_eq!(made(50).len(), MAX_EACH * 2);
        assert!(made(50).iter().all(|x| x.start >= 0.0 && x.end_s() <= 0.9 + 1e-4));
    }

    #[test]
    fn 光る所は道の上を先へ進む() {
        for x in made(12) {
            // 道のどこにいるかを、 一番近い所で測る。
            let place = |p: Vec3| {
                (0..=100).map(|i| i as f32 / 100.0).min_by(|a, b| {
                    let far = |t: f32| length(sub(along(&x.route, t), p));
                    far(*a).total_cmp(&far(*b))
                })
            };
            let start = |u: f32| place(lit(&x, u)[0].from).unwrap();
            assert!(start(0.95) > start(0.05) + 0.3, "{} → {}", start(0.05), start(0.95));
            assert!(lit(&x, -0.1).is_empty() && lit(&x, 1.1).is_empty(), "走る前と後は光らない");
        }
    }

    #[test]
    fn 走りながら形が変わり_同じ時刻なら同じ形() {
        let x = &made(12)[0];
        let shape = |u: f32| lit(x, u).iter().map(|s| s.to).collect::<Vec<_>>();
        assert_eq!(shape(0.5), shape(0.5));
        assert_ne!(shape(0.5), shape(0.8));
    }

    #[test]
    fn 床の道は足元から_幹の道は幹に沿って() {
        let all = made(12);
        let floor = (12.0 * ON_FLOOR).ceil() as usize;
        for x in &all[..floor] {
            assert_eq!((x.route[0][0], x.route[0][1]), FOOT);
        }
        for x in &all[floor..] {
            assert!(x.end_s() <= BOLT_S + 1e-4, "幹が消えたら巻き付かない");
            assert!(x.route.iter().all(|p| (p[0] - 405.0).abs() < 25.0 + COIL_PX.1 && p[1] <= FOOT.1));
        }
    }
}
