//! 稲妻: 空から枝分かれしながら落ちて、 2〜3 回またたいて消える。 落ちた所で火花が散る。
//!
//! ここが作るのは折れ線の形と明るさだけ。 まぶしい芯と周りの空気の光は murakumo の
//! `BoltPass`、 火花は `EmberPass`、 にじみは `GlowPass` が描く。 座標は論理 px。
//!
//! `FxMaterial::Spark` では稲妻は落とさず、 押した所の周りを電気が走る ([`runner`])。

mod runner;

use murakumo::{BoltSegment, Emitter};

use crate::config::{FxPalette, FxParams};
use crate::look::{halo, zoom, Look};
use crate::material::FxMaterial;
use crate::math::{add, length, mix, scale, smoothstep, sub, ToWorld, Vec3, Zoom};
use crate::palette::{hsv, linear, pick_color, vivid};
use crate::rng::Rng;
use runner::Runner;

/// 同時に光らせる数。 超えたら古い方から消す。
const MAX_STRIKES: usize = 12;
/// 落ちてくる長さ (px)。 届くなら画面の上端の外から落とす。
const REACH_PX: (f32, f32) = (260.0, 950.0);
const OFFSCREEN_PX: f32 = 24.0;
/// 出どころの横のずれ (長さに対する比)。
const LEAN: f32 = 0.16;
/// 折れ線の一番細かい区間 (px) と、 折れ曲がる幅 (長さに対する比)、 1 段ごとの縮み。
const FINEST_PX: f32 = 7.0;
const KINK: f32 = 0.105;
const KINK_DECAY: f32 = 0.60;
const MAX_DETAIL: u32 = 7;

/// 太さ (px) と明るさ。 枝は 1 段ごとに細く暗くなる。
const WIDTH_PX: f32 = 1.9;
const LIGHT: f32 = 26.0;
const BRANCH_WIDTH: f32 = 0.52;
const BRANCH_LIGHT: f32 = 0.34;
/// 枝の長さ (残りの長さに対する比) と、 開く角度の上限 (度)。
const BRANCH_LENGTH: (f32, f32) = (0.18, 0.60);
const BRANCH_ANGLE: (f32, f32) = (14.0, 62.0);
/// 枝からさらに枝が出る割合。
const TWIG_SHARE: f32 = 0.65;
/// 落ちた所で地面を這う枝の数と長さ (px)。
const CREEPERS: usize = 7;
const CREEPER_PX: (f32, f32) = (14.0, 58.0);
/// 地面を這う枝は、 空の枝より激しく折れ曲がる。
const CREEPER_KINK: f32 = 2.4;

/// 地面に届くまで (秒)。
const FALL_S: f32 = 0.035;
/// またたき: (始まり、 強さ)。 始まりは寿命に対する比。
const STROKES: [(f32, f32); 3] = [(0.0, 1.0), (0.20, 0.45), (0.36, 0.80)];
/// またたきが消える速さ (寿命に対する比) と、 その後に残る淡い光。
const STROKE_FADE: f32 = 0.085;
const AFTERGLOW: f32 = 0.035;
/// 2 回目からは、 枝はほとんど光らない。
const BRANCH_AGAIN: f32 = 0.12;

/// 落ちた所の光 (半径 px と明るさ)。
const FOOT_PX: f32 = 90.0;
const FOOT_LIGHT: f32 = 1.8;
/// 火花の数 (`count` 1 つあたり) と、 勢いのばらつき、 空気抵抗、 光る長さ (秒)。
const SPARKS_PER_COUNT: f32 = 2.5;
const MAX_SPARKS: usize = 90;
const SPARK_SPEED: (f32, f32) = (0.15, 1.0);
const SPARK_DRAG: f32 = 2.4;
const SPARK_S: (f32, f32) = (0.18, 0.62);
const SPARK_LIGHT: f32 = 7.0;
const SPARK_WIDTH_PX: f32 = 1.3;
const SPARK_STREAK_S: f32 = 0.035;
/// 溶けた金属の色。
const MOLTEN: Vec3 = [1.0, 0.62, 0.26];
/// にじみの広さ (花火の既定を 1 として)。
const GLOW: f32 = 1.5;

/// 稲妻の色の鮮やかさ。
const SATURATION: f32 = 0.72;

struct Segment {
    from: Vec3,
    to: Vec3,
    /// 両端の太さと明るさ (幹の根元を 1 として)。
    width: (f32, f32),
    light: (f32, f32),
    /// 落ちてくる先端がここを通る時刻 (0..=1、 1 = 地面に届いた時)。
    at: f32,
    trunk: bool,
}

struct Spark {
    vel: Vec3,
    burn_s: f32,
    seed: u32,
}

struct Strike {
    foot: Vec3,
    /// 落ちてくる稲妻。 `Spark` では空。
    segments: Vec<Segment>,
    sparks: Vec<Spark>,
    /// 周りを走る電気。 `Spark` だけ。
    runners: Vec<Runner>,
    /// 稲妻が押した所に届くまで (秒)。
    fall_s: f32,
    gravity: f32,
    color: Vec3,
    look: Look,
    zoom: Zoom,
    age: f32,
    life: f32,
}

impl Strike {
    /// 今の明るさ (幹、 枝)。
    fn light(&self) -> (f32, f32) {
        let t = self.age - self.fall_s;
        if t < 0.0 {
            return (0.22, 0.22);
        }
        let fade = 1.0 - smoothstep(0.75, 1.0, t / self.life);
        let mut light = (AFTERGLOW * fade, AFTERGLOW * fade);
        for (i, (start, power)) in STROKES.into_iter().enumerate() {
            let since = t / self.life - start;
            if since >= 0.0 {
                let glow = power * (-since / STROKE_FADE).exp() * fade;
                light.0 += glow;
                light.1 += glow * if i == 0 { 1.0 } else { BRANCH_AGAIN };
            }
        }
        light
    }

    fn alive(&self) -> bool {
        let sparks = self.sparks.iter().map(|s| s.burn_s).fold(0.0, f32::max);
        let runners = self.runners.iter().map(Runner::end_s).fold(0.0, f32::max);
        self.age < self.fall_s + self.life.max(sparks).max(runners)
    }

    fn collect(&self, to: &ToWorld, bolts: &mut Vec<BoltSegment>, emitters: &mut Vec<Emitter>) {
        let to = &to.zoomed(self.zoom);
        let (trunk, branch) = self.light();
        let gain = LIGHT * self.look.gain;
        let bolt = |s: &Segment, light: f32| BoltSegment {
            from: to.point(s.from),
            from_width: WIDTH_PX * s.width.0 * to.per_px,
            to: to.point(s.to),
            to_width: WIDTH_PX * s.width.1 * to.per_px,
            color: self.color,
            from_light: gain * light * s.light.0,
            to_light: gain * light * s.light.1,
        };
        let falls = !self.segments.is_empty();
        if falls && self.age < self.fall_s + self.life {
            let tip = self.age / self.fall_s;
            let reached = self.segments.iter().filter(|s| s.at <= tip);
            bolts.extend(reached.map(|s| bolt(s, if s.trunk { trunk } else { branch })));
        }
        let since = self.age - self.fall_s;
        if since < 0.0 {
            return;
        }
        let mut running = Vec::new();
        for runner in &self.runners {
            runner.light_up(since, &mut running);
        }
        bolts.extend(running.iter().map(|s| bolt(s, 1.0)));
        if falls {
            emitters.extend(halo(Emitter {
                origin: to.point(self.foot),
                age: since,
                burn_s: self.life,
                head_color: scale(mix(self.color, [1.0; 3], 0.35), FOOT_LIGHT * self.look.gain * trunk),
                head_width: FOOT_PX * to.per_px,
                ..Emitter::default()
            }));
        }
        emitters.extend(self.sparks.iter().filter(|s| since < s.burn_s).map(|s| {
            let left = 1.0 - since / s.burn_s;
            Emitter {
                origin: to.point(self.foot),
                drag: SPARK_DRAG,
                velocity: to.vector(s.vel),
                gravity: to.vector([0.0, self.gravity, 0.0]),
                age: since,
                burn_s: s.burn_s,
                head_color: scale(mix(MOLTEN, [1.0, 0.95, 0.85], left * left), SPARK_LIGHT * self.look.gain * left),
                head_width: SPARK_WIDTH_PX * to.per_px,
                core: 1.0,
                streak_s: SPARK_STREAK_S,
                blur_s: SPARK_STREAK_S * 0.5,
                seed: s.seed,
                ..Emitter::default()
            }
        }));
    }
}

#[derive(Default)]
pub struct ThunderState {
    strikes: Vec<Strike>,
    rng: Rng,
}

impl ThunderState {
    /// `(x, y)` へ 1 本落とす (`Spark` なら、 その周りに電気を走らせる)。 `count` は枝の数、 `spread` は枝の開き、 `speed` と
    /// `gravity` は火花の飛び方、 `lifetime` は消えるまでの長さ。
    pub fn launch(&mut self, x: f32, y: f32, params: &FxParams) {
        let r = &mut self.rng;
        let zoom = zoom((x, y), params);
        let foot = [x, y, 0.0];
        let (segments, runners, fall_s) = if params.material == FxMaterial::Spark {
            (Vec::new(), runner::scatter(r, (x, y), params), 0.0)
        } else {
            let drop = ((y + OFFSCREEN_PX) / zoom.size).clamp(REACH_PX.0, REACH_PX.1);
            let from_sky = drop * zoom.size >= y;
            let top = [x + r.range(-LEAN, LEAN) * drop, y - drop, 0.0];
            (grow(r, top, foot, from_sky, params), Vec::new(), FALL_S)
        };

        let sparks = ((params.count.max(1) as f32 * SPARKS_PER_COUNT) as usize).min(MAX_SPARKS);
        let sparks = (0..sparks)
            .map(|_| {
                let side = r.range(-1.0, 1.0);
                let speed = params.speed * r.range(SPARK_SPEED.0, SPARK_SPEED.1);
                let dir = [side, -r.range(0.15, 1.0), r.range(-0.6, 0.6)];
                Spark { vel: scale(dir, speed / length(dir)), burn_s: r.range(SPARK_S.0, SPARK_S.1), seed: r.next() }
            })
            .collect();
        let color = match params.palette {
            FxPalette::Default => linear(hsv(params.hue_3d, SATURATION, 1.0)),
            palette => vivid(linear(pick_color(palette, r.next() as usize % 5, r.unit(), 0))),
        };
        let look = Look::of(params);
        self.strikes.push(Strike {
            foot,
            segments,
            sparks,
            runners,
            fall_s,
            gravity: params.gravity,
            color,
            look: Look { glow: look.glow * GLOW, ..look },
            zoom,
            age: 0.0,
            life: params.lifetime,
        });
        let over = self.strikes.len().saturating_sub(MAX_STRIKES);
        self.strikes.drain(..over);
    }

    pub fn tick(&mut self, dt: f32) {
        self.strikes.retain_mut(|s| {
            s.age += dt;
            s.alive()
        });
    }

    pub fn is_empty(&self) -> bool {
        self.strikes.is_empty()
    }

    pub fn clear(&mut self) {
        self.strikes.clear();
    }

    pub fn looks(&self) -> impl Iterator<Item = Look> {
        self.strikes.iter().map(|s| s.look)
    }

    pub fn collect(&self, to: &ToWorld, bolts: &mut Vec<BoltSegment>, emitters: &mut Vec<Emitter>) {
        for s in &self.strikes {
            s.collect(to, bolts, emitters);
        }
    }
}

/// 幹 1 本と、 そこから出る枝。 `from_sky` は幹が画面の外から来ているか。
fn grow(r: &mut Rng, top: Vec3, foot: Vec3, from_sky: bool, params: &FxParams) -> Vec<Segment> {
    let mut out = Vec::new();
    let drop = length(sub(foot, top));
    let trunk = crack(r, top, foot, KINK);
    // 画面の途中から始まる時は、 雲から出てくるように根元を細く暗くする。
    let rise = |t: f32| if from_sky { 1.0 } else { smoothstep(0.0, 0.25, t) };
    push_path(&mut out, &trunk, (0.0, 1.0), true, |t| (rise(t), rise(t)));

    let open = (params.spread * 0.5).clamp(BRANCH_ANGLE.0, BRANCH_ANGLE.1);
    for _ in 0..params.count.max(1) {
        let i = (r.range(0.06, 0.88) * (trunk.len() - 1) as f32) as usize;
        let at = i as f32 / (trunk.len() - 1) as f32;
        let len = (1.0 - at) * drop * r.range(BRANCH_LENGTH.0, BRANCH_LENGTH.1) + FINEST_PX * 2.0;
        let turn = r.range(BRANCH_ANGLE.0, open.max(BRANCH_ANGLE.0 + 1.0)) * if r.unit() < 0.5 { -1.0 } else { 1.0 };
        let path = branch(r, trunk[i], sub(foot, top), turn, len);
        let grown = (at, at + len / drop);
        push_path(&mut out, &path, grown, false, |t| (BRANCH_WIDTH * (1.0 - 0.8 * t), BRANCH_LIGHT * (1.0 - 0.85 * t)));
        if r.unit() < TWIG_SHARE && path.len() > 4 {
            let j = (r.range(0.25, 0.75) * (path.len() - 1) as f32) as usize;
            let dir = sub(path[path.len() - 1], path[0]);
            let (turn, len) = (-turn * r.range(0.6, 1.1), len * r.range(0.25, 0.5));
            let twig = branch(r, path[j], dir, turn, len);
            push_path(&mut out, &twig, (grown.1, grown.1 + 0.05), false, |t| {
                (BRANCH_WIDTH * 0.7 * (1.0 - 0.8 * t), BRANCH_LIGHT * 0.5 * (1.0 - 0.9 * t))
            });
        }
    }
    for i in 0..CREEPERS {
        let side = if i % 2 == 0 { 1.0 } else { -1.0 };
        let len = r.range(CREEPER_PX.0, CREEPER_PX.1);
        let end = add(foot, [side * len, r.range(-0.35, 0.22) * len, r.range(-0.5, 0.5) * len]);
        let path = crack(r, foot, end, KINK * CREEPER_KINK);
        push_path(&mut out, &path, (1.0, 1.0), false, |t| (0.7 * (1.0 - 0.8 * t), 0.55 * (1.0 - 0.9 * t)));
    }
    out
}

/// `from` から、 `along` を `turn` 度だけ傾けた向きへ `len` 伸びる枝。
fn branch(r: &mut Rng, from: Vec3, along: Vec3, turn: f32, len: f32) -> Vec<Vec3> {
    let (sin, cos) = turn.to_radians().sin_cos();
    let d = scale(along, len / length(along).max(1e-3));
    let to = add(from, [d[0] * cos - d[1] * sin, d[0] * sin + d[1] * cos, r.range(-0.3, 0.3) * len]);
    crack(r, from, to, KINK)
}

/// 2 点の間を、 半分に割りながらずらして折れ線にする。 `kink` は折れ曲がる幅 (長さに
/// 対する比)。
fn crack(r: &mut Rng, from: Vec3, to: Vec3, kink: f32) -> Vec<Vec3> {
    let len = length(sub(to, from));
    let detail = ((len / FINEST_PX).max(1.0).log2().round() as u32).clamp(1, MAX_DETAIL);
    let mut path = vec![from, to];
    let mut kink = len * kink;
    for _ in 0..detail {
        let mut finer = Vec::with_capacity(path.len() * 2);
        for pair in path.windows(2) {
            let shift = [r.range(-kink, kink), r.range(-kink, kink) * 0.4, r.range(-kink, kink) * 0.5];
            finer.extend([pair[0], add(mix(pair[0], pair[1], r.range(0.38, 0.62)), shift)]);
        }
        finer.push(to);
        path = finer;
        kink *= KINK_DECAY;
    }
    path
}

/// 折れ線を区間にして積む。 `shape` は根元から先 (0..=1) に対する (太さ、 明るさ)。
fn push_path(out: &mut Vec<Segment>, path: &[Vec3], (start, end): (f32, f32), trunk: bool, shape: impl Fn(f32) -> (f32, f32)) {
    let n = (path.len() - 1) as f32;
    for (i, pair) in path.windows(2).enumerate() {
        let (t0, t1) = (i as f32 / n, (i + 1) as f32 / n);
        let (a, b) = (shape(t0), shape(t1));
        out.push(Segment {
            from: pair[0],
            to: pair[1],
            width: (a.0, b.0),
            light: (a.1, b.1),
            at: (start + (end - start) * t0).min(1.0),
            trunk,
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::material::FxMaterial;

    const TO: ToWorld = ToWorld { center: (0.0, 0.0), per_px: 1.0 };

    fn params() -> FxParams {
        let mut p = FxParams { count: 12, ..FxParams::default() };
        FxMaterial::LIGHTNING.apply_motion(&mut p);
        p
    }

    fn struck(y: f32, p: &FxParams, seconds: f32) -> (Vec<BoltSegment>, Vec<Emitter>, ThunderState) {
        let mut s = ThunderState::default();
        s.launch(400.0, y, p);
        s.tick(seconds);
        let (mut bolts, mut emitters) = (Vec::new(), Vec::new());
        s.collect(&TO, &mut bolts, &mut emitters);
        (bolts, emitters, s)
    }

    fn brightest(bolts: &[BoltSegment]) -> f32 {
        bolts.iter().map(|b| b.from_light).fold(0.0, f32::max)
    }

    #[test]
    fn 空から落ちて押した所に届く() {
        let (bolts, ..) = struck(500.0, &params(), FALL_S * 1.01);
        let top = bolts.iter().map(|b| b.from[1]).fold(f32::MIN, f32::max);
        assert!(top >= 0.0, "画面の上端より上から始まる {top}");
        let hits = bolts.iter().any(|b| (b.to[0] - 400.0).abs() < 0.1 && (b.to[1] + 500.0).abs() < 0.1);
        assert!(hits, "幹の先が押した所に届く");
        let (early, ..) = struck(500.0, &params(), FALL_S * 0.4);
        assert!(early.len() < bolts.len() * 3 / 4, "落ちる途中は上の方だけ {} / {}", early.len(), bolts.len());
    }

    #[test]
    fn 折れ線は途切れずにつながる() {
        let mut r = Rng::default();
        let path = crack(&mut r, [0.0; 3], [0.0, 800.0, 0.0], KINK);
        assert_eq!(path.len(), (1 << MAX_DETAIL) + 1);
        assert_eq!((path[0], path[path.len() - 1]), ([0.0; 3], [0.0, 800.0, 0.0]));
        let bent = path.iter().map(|p| p[0].abs()).fold(0.0, f32::max);
        assert!(bent > 15.0, "まっすぐではない {bent}");
        let longest = path.windows(2).map(|w| length(sub(w[1], w[0]))).fold(0.0, f32::max);
        assert!(longest < 60.0, "飛び飛びにならない {longest}");
    }

    #[test]
    fn 枝の数は_count_で増える() {
        let segments = |count| struck(600.0, &FxParams { count, ..params() }, FALL_S * 1.1).0.len();
        assert!(segments(30) > segments(3) * 2, "{} / {}", segments(3), segments(30));
    }

    #[test]
    fn またたいてから消える() {
        let p = params();
        let at = |u: f32| brightest(&struck(500.0, &p, FALL_S + p.lifetime * u).0);
        assert!(at(0.18) < at(0.0) * 0.4, "1 回目が薄れる {} → {}", at(0.0), at(0.18));
        assert!(at(0.37) > at(0.18) * 1.5, "もう一度光る {} → {}", at(0.18), at(0.37));
        assert!(at(0.95) < at(0.0) * 0.02, "最後は暗い {}", at(0.95));
        assert!(struck(500.0, &p, 3.0).2.is_empty());
    }

    #[test]
    fn 火花は届いてから散る() {
        assert!(struck(500.0, &params(), FALL_S * 0.5).1.is_empty());
        let (_, emitters, _) = struck(500.0, &params(), FALL_S * 1.5);
        assert!(emitters.len() > 20, "{}", emitters.len());
        // 足元の光は動かない。 動く物は全部、 上へ跳ねる火花。
        let sparks: Vec<_> = emitters.iter().filter(|e| e.velocity != [0.0; 3]).collect();
        assert!(sparks.len() > 20 && sparks.iter().all(|e| e.velocity[1] > 0.0), "上へ跳ねる");
    }

    #[test]
    fn 色相とパレットで色が変わる() {
        let color = |p: &FxParams| struck(500.0, p, FALL_S * 1.1).0[0].color;
        let red = color(&FxParams { hue_3d: 0.0, ..params() });
        let blue = color(&FxParams { hue_3d: 0.66, ..params() });
        assert!(red[0] > red[2] * 2.0 && blue[2] > blue[0] * 2.0, "{red:?} {blue:?}");
        assert_ne!(color(&FxParams { palette: FxPalette::Neon, ..params() }), color(&params()));
    }

    #[test]
    fn spark_は稲妻を落とさず_押した所の周りだけを走る() {
        let mut p = FxParams { spread: 360.0, ..params() };
        assert!(struck(500.0, &p, 0.1).2.strikes[0].runners.is_empty(), "普通の稲妻には無い");
        p.material = FxMaterial::Spark;
        p.material.apply_motion(&mut p);
        for i in 1..9 {
            let (bolts, ..) = struck(500.0, &p, p.lifetime * i as f32 / 10.0);
            assert!(!bolts.is_empty(), "{i}: 途切れない");
            let far = bolts.iter().map(|b| length(sub(b.to, [400.0, -500.0, 0.0]))).fold(0.0, f32::max);
            assert!(far < 280.0, "{i}: 空からは何も来ない {far}");
        }
        let (_, emitters, s) = struck(500.0, &p, 0.05);
        assert!(emitters.iter().all(|e| e.head_width <= SPARK_WIDTH_PX), "足元を大きく光らせない");
        assert!(s.strikes[0].segments.is_empty() && struck(500.0, &p, 3.0).2.is_empty());
    }

    #[test]
    fn 大きくしても押した所に落ちて_空から来る() {
        for size_3d in [0.5, 1.0, 2.0] {
            let (bolts, ..) = struck(400.0, &FxParams { size_3d, ..params() }, FALL_S * 1.01);
            let hits = bolts.iter().any(|b| (b.to[0] - 400.0).abs() < 0.1 && (b.to[1] + 400.0).abs() < 0.1);
            let top = bolts.iter().map(|b| b.from[1]).fold(f32::MIN, f32::max);
            let width = bolts.iter().map(|b| b.from_width).fold(0.0, f32::max);
            assert!(hits && top >= 0.0, "{size_3d}: 上端 {top}");
            assert!((width - WIDTH_PX * size_3d).abs() < 1e-3, "太さも変わる {width}");
        }
    }

    #[test]
    fn 連打しても数は上限で止まる() {
        let mut s = ThunderState::default();
        for _ in 0..50 {
            s.launch(100.0, 300.0, &params());
        }
        assert_eq!(s.strikes.len(), MAX_STRIKES);
    }
}
