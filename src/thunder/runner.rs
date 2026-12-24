//! 押した所の周りを走る電気 (`FxMaterial::Spark`)。 空からは何も落ちてこない。
//!
//! 1 本ごとに、 通る道を先に決めておく。 光るのは道の一部だけで、 それが細かい形を
//! 変えながら先へ走り抜ける。 道は、 押した所から床を這う物と、 その周りを回る物の 2 種類。

use std::f32::consts::{PI, TAU};

use super::{crack, push_path, Segment, KINK};
use crate::config::FxParams;
use crate::math::{mix, on_floor, smoothstep, sub, Vec3};
use crate::rng::Rng;

/// 本数 (`count` 1 つあたり): 床を這う物、 周りを回る物。 と、 それぞれの上限。
const ON_FLOOR: f32 = 2.4;
const IN_ORBIT: f32 = 1.5;
const MAX_EACH: usize = 60;
/// 走り抜ける時間 (秒) と、 走り出しの偏り (大きいほど押した直後に集まる)。 `AT_ONCE` 本に 1 本は、
/// 押した瞬間に走り出す。
const RUN_S: (f32, f32) = (0.12, 0.30);
const EARLY: f32 = 1.3;
const AT_ONCE: usize = 4;
/// 一度に光る長さ (道の長さに対する比)。
const SPAN: (f32, f32) = (0.45, 0.80);
/// 細かい形が変わる速さ (1/s) と、 折れ曲がりの激しさ (稲妻を 1 として)、 明るさのちらつき。
const RESHAPE_HZ: f32 = 30.0;
const KINKY: f32 = 3.2;
const FLICKER: (f32, f32) = (0.45, 1.0);
/// 太さと明るさ (稲妻を 1 として)。
const WIDTH: f32 = 0.50;
const LIGHT: (f32, f32) = (0.12, 0.34);
/// 筋の両端が細く消えていく長さ (筋の長さに対する比): 後ろ、 先頭。
const TAPER: (f32, f32) = (0.55, 0.12);
/// 走り始めと終わりの、 まだ短い筋は暗くする (点に見えるので)。 この長さで元の明るさになる。
const FULL_SPAN: f32 = 0.22;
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
/// 設定の Spread を狭めても、 床の道はこれより短くしない (360 度の時を 1 として)。
const SHORTEST: f32 = 0.25;
/// 周りを回る道: 押した所からの離れ (px)、 回る数、 輪の傾き (rad)、 浮く高さ (離れを 1 として)。
const ORBIT_PX: (f32, f32) = (22.0, 78.0);
const ORBIT_TURNS: (f32, f32) = (0.25, 0.60);
const ORBIT_TILT: f32 = 0.9;
const ORBIT_LIFT: f32 = 0.25;

pub struct Runner {
    route: Vec<Vec3>,
    /// 走り出す時刻 (押してからの秒)。
    start: f32,
    run_s: f32,
    span: f32,
    light: f32,
    seed: u32,
}

/// `foot` の周りを、 `params.lifetime` が尽きるまで走る分をまとめて作る。
pub fn scatter(r: &mut Rng, foot: (f32, f32), params: &FxParams) -> Vec<Runner> {
    let many = |per_count: f32| ((params.count.max(1) as f32 * per_count).ceil() as usize).min(MAX_EACH);
    let (floor, orbits) = (many(ON_FLOOR), many(IN_ORBIT));
    let open = (params.spread / 360.0).clamp(SHORTEST, 1.0);
    let turn = r.range(0.0, TAU);
    (0..floor + orbits)
        .map(|i| {
            let route = if i < floor {
                let heading = turn + (i as f32 + r.range(-0.4, 0.4)) * TAU / floor as f32;
                floor_route(r, foot, heading, open)
            } else {
                orbit_route(r, foot)
            };
            let run_s = r.range(RUN_S.0, RUN_S.1).min(params.lifetime);
            let wait = if i % AT_ONCE == 0 { 0.0 } else { r.unit().powf(EARLY) };
            Runner {
                route,
                start: (params.lifetime - run_s) * wait,
                run_s,
                span: r.range(SPAN.0, SPAN.1),
                light: r.range(LIGHT.0, LIGHT.1),
                seed: r.next(),
            }
        })
        .collect()
}

/// `foot` から `heading` の向きへ、 ふらつきながら床を這う道。 `open` は長さの倍率。
fn floor_route(r: &mut Rng, foot: (f32, f32), mut heading: f32, open: f32) -> Vec<Vec3> {
    let step = open * r.range(FLOOR_PX.0, FLOOR_PX.1) / WAYPOINTS as f32;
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

/// 押した所の周りを、 傾いた輪に沿って回る道。
fn orbit_route(r: &mut Rng, foot: (f32, f32)) -> Vec<Vec3> {
    let (away, turns, phase) = (r.range(ORBIT_PX.0, ORBIT_PX.1), r.range(ORBIT_TURNS.0, ORBIT_TURNS.1), r.range(0.0, TAU));
    let turns = if r.unit() < 0.5 { -turns } else { turns };
    let (rise, run) = r.range(-ORBIT_TILT, ORBIT_TILT).sin_cos();
    (0..=WAYPOINTS)
        .map(|i| {
            let (sin, cos) = (phase + turns * TAU * i as f32 / WAYPOINTS as f32).sin_cos();
            let away = away * r.range(0.85, 1.15);
            on_floor(foot, [cos * away * run, cos * away * rise + ORBIT_LIFT * away, sin * away])
        })
        .collect()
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

    /// 押してから `since` 秒後に光っている所を積む。
    pub fn light_up(&self, since: f32, out: &mut Vec<Segment>) {
        let u = (since - self.start) / self.run_s;
        if !(0.0..1.0).contains(&u) {
            return;
        }
        let head = u * (1.0 + self.span);
        let (tail, head) = ((head - self.span).max(0.0), head.min(1.0));
        let r = &mut Rng::seeded(self.seed, (since * RESHAPE_HZ) as u32);
        let light = self.light * r.range(FLICKER.0, FLICKER.1) * smoothstep(0.0, FULL_SPAN, head - tail);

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

    fn made(count: u32) -> Vec<Runner> {
        scatter(&mut Rng::default(), FOOT, &FxParams { count, lifetime: 0.9, ..FxParams::default() })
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
    fn 床の道は押した所から出て_輪の道はその周りを回る() {
        let all = made(12);
        assert!(all.iter().filter(|x| x.start == 0.0).count() >= 8, "押した瞬間から走る");
        let floor = (12.0 * ON_FLOOR).ceil() as usize;
        for x in &all[..floor] {
            assert_eq!((x.route[0][0], x.route[0][1]), FOOT);
        }
        for x in &all[floor..] {
            let far = |p: &Vec3| length(sub(*p, [FOOT.0, FOOT.1, 0.0]));
            assert!(x.route.iter().all(|p| (3.0..ORBIT_PX.1 * 1.7).contains(&far(p))), "{:?}", x.route);
        }
    }
}
