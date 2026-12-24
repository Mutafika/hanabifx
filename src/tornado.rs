//! 竜巻: 押した所から渦が立ち上がり、 うねりながら回り、 足元から離れて消える。
//! 巻き上げられた破片は渦と一緒に回りながら昇り、 渦がほどけると放り出されて落ちる。
//!
//! 漏斗と砂ぼこりは murakumo の `TwisterPass` が描く。 ここは渦の伸び方・ほどけ方と、
//! 破片の動きを決める。 座標は論理 px。

use murakumo::{Debris, Twister};

use crate::config::FxParams;
use crate::look::{zoom, OPACITY_UNIT};
use crate::math::{add, mix, scale, smoothstep, ToWorld, Vec3, Zoom};
use crate::palette::ink;
use crate::rng::Rng;

/// 同時に描く数。 超えたら古い方から消す。
const MAX_TORNADOES: usize = 6;
/// 高さ (px)。 画面の上端に収まるなら高い方まで伸ばす。
const HEIGHT_PX: (f32, f32) = (150.0, 360.0);
const TOP_MARGIN_PX: f32 = 12.0;
/// 上の端の半径 (高さに対する比) と、 `spread` を狭めた時の一番細い割合。
const WIDE: f32 = 0.27;
const NARROWEST: f32 = 0.35;
/// 立ち上がる長さ (秒) と、 ほどけ始める所 (寿命に対する比)。
const GROW_S: f32 = 0.42;
const WEAR_FROM: f32 = 0.66;
/// 1 秒に回る数 (`speed` が `BASE_SPEED` の時)。
const TURNS: f32 = 1.5;
const BASE_SPEED: f32 = 420.0;
/// 幹のうねりの速さ (rad/s) と、 足元がふらつく幅 (px)・速さ (rad/s)。
const SWAY: f32 = 2.1;
const WANDER_PX: f32 = 16.0;
const WANDER: f32 = 2.6;
/// 足元の土と、 上の方の煙の色 (linear)。 パレットの色はこの割合で混ぜる。
const DUST: Vec3 = [0.40, 0.27, 0.15];
const SMOKE: Vec3 = [0.44, 0.45, 0.48];
const TINT: f32 = 0.75;

/// 破片の数 (`count` 1 つあたり)。
const CHUNKS_PER_COUNT: f32 = 4.0;
const MAX_CHUNKS: usize = 160;
/// 昇る速さ (高さ/秒)、 幹からの離れ (その高さの半径を 1 として)、 漏斗より速く回る割合。
const LIFT: (f32, f32) = (0.28, 0.75);
const AWAY: (f32, f32) = (0.85, 1.65);
const HURRY: (f32, f32) = (0.55, 1.05);
/// 根元では細い所を回るので、 離れはこれより小さくしない (上の端の半径を 1 として)。
const NEAREST: f32 = 0.30;
/// 大きさ: 長い方の半径 (px) と、 それに対する短い方の割合。
const CHUNK_PX: (f32, f32) = (1.1, 4.6);
const SLIM: (f32, f32) = (0.20, 0.48);
/// 1 秒に翻る数。
const TUMBLE: (f32, f32) = (0.8, 3.2);
/// 葉の割合。
const LEAF_SHARE: f32 = 0.45;
/// 放り出されてから消えるまで (秒) と、 空気抵抗 (1/s)。
const FALL_S: f32 = 0.7;
const DRAG: f32 = 1.4;
/// 破片の色 (linear): 木と土、 葉。
const WOOD: [Vec3; 3] = [[0.16, 0.09, 0.045], [0.27, 0.17, 0.09], [0.10, 0.085, 0.075]];
const LEAVES: [Vec3; 2] = [[0.12, 0.20, 0.05], [0.34, 0.24, 0.05]];
const SEED_MAX: f32 = 60.0;

/// 巻き上げられる破片 1 つ。
struct Chunk {
    /// 地面から離れる時刻 (秒) と、 そこから昇る速さ (高さ/秒)。
    start: f32,
    lift: f32,
    /// はじめの向き (周)、 回る速さの割合、 幹からの離れ。
    phase: f32,
    hurry: f32,
    away: f32,
    long_px: f32,
    slim: f32,
    leaf: f32,
    /// 翻る速さ (周/秒) と、 はじめの傾き (rad)。
    tumble: f32,
    roll: f32,
    color: Vec3,
    /// 渦から離れた時刻 (秒)。
    leaves_at: f32,
}

struct Tornado {
    foot: (f32, f32),
    height_px: f32,
    radius_px: f32,
    chunks: Vec<Chunk>,
    /// 1 秒に回る数。
    spin: f32,
    gravity: f32,
    dust: Vec3,
    smoke: Vec3,
    opacity: f32,
    zoom: Zoom,
    seed: f32,
    age: f32,
    life: f32,
}

impl Tornado {
    fn alive(&self) -> bool {
        self.age < self.life + FALL_S
    }

    /// `age` 秒後の漏斗。 長さは論理 px で、 y は上向き。
    fn twister(&self, age: f32) -> Twister {
        let rise = (age / GROW_S).clamp(0.0, 1.0);
        let wander = WANDER_PX * ((age * WANDER + self.seed).sin() - self.seed.sin());
        Twister {
            base: [self.foot.0 + wander, -self.foot.1, 0.0],
            height: self.height_px,
            radius: self.radius_px,
            grown: 1.0 - (1.0 - rise).powi(2),
            worn: smoothstep(WEAR_FROM, 1.0, age / self.life),
            density: self.opacity,
            turns: self.spin * age,
            sway: SWAY * age,
            seed: self.seed,
            dust: self.dust,
            smoke: self.smoke,
        }
    }

    /// 渦に乗っている間の、 `age` 秒後の位置 (論理 px、 y は上向き) と、 手前にいるか。
    fn riding(&self, c: &Chunk, age: f32) -> (Vec3, bool) {
        let twister = self.twister(age);
        let h = (c.lift * (age - c.start)).max(0.0);
        let out = c.away * (twister.width(h) + NEAREST * self.radius_px * (1.0 - h).max(0.0)) / twister.width(h).max(1e-3);
        twister.around(h, c.phase + self.spin * c.hurry * age, out)
    }

    /// 今の位置と、 手前にいるかと、 濃さ。 まだ巻き上げられていないか、 もう消えていれば `None`。
    fn chunk(&self, c: &Chunk) -> Option<(Vec3, bool, f32)> {
        if self.age < c.start {
            return None;
        }
        let shown = smoothstep(0.0, 0.12, self.age - c.start);
        let since = self.age - c.leaves_at;
        if since < 0.0 {
            let (at, front) = self.riding(c, self.age);
            return Some((at, front, shown));
        }
        // 離れた時の勢いのまま飛んで、 落ちる。
        const STEP: f32 = 0.01;
        let ((at, front), (before, _)) = (self.riding(c, c.leaves_at), self.riding(c, c.leaves_at - STEP));
        let vel = scale(add(at, scale(before, -1.0)), 1.0 / STEP);
        let glide = (1.0 - (-DRAG * since).exp()) / DRAG;
        let fall = self.gravity / DRAG * (since - glide);
        let left = 1.0 - smoothstep(0.5, 1.0, since / FALL_S);
        (left > 0.0).then(|| (add(add(at, scale(vel, glide)), [0.0, -fall, 0.0]), front, shown * left))
    }

    fn collect(&self, to: &ToWorld, out: &mut Storm) {
        let to = to.zoomed(self.zoom);
        // ここまでの計算は y が上向きなので、 論理 px (下向き) に戻してから換算する。
        let place = |[x, y, z]: Vec3| to.point([x, -y, z]);
        if self.age < self.life {
            let t = self.twister(self.age);
            out.twisters.push(Twister { base: place(t.base), height: t.height * to.per_px, radius: t.radius * to.per_px, ..t });
        }
        for c in &self.chunks {
            let Some((at, front, shown)) = self.chunk(c) else { continue };
            let turn = (self.age * c.tumble * std::f32::consts::TAU + c.roll).sin_cos();
            // 回っている向きへおおむね寝たまま、 傾きと見えている幅が変わる。
            let tilt = c.roll + 0.9 * turn.0;
            let along = scale([tilt.cos(), tilt.sin(), 0.0], c.long_px * (0.55 + 0.45 * turn.0.abs()) * to.per_px);
            let list = if front { &mut out.front } else { &mut out.behind };
            list.push(Debris {
                center: place(at),
                width: c.long_px * c.slim * (0.25 + 0.75 * turn.1.abs()) * to.per_px,
                along,
                leaf: c.leaf,
                // 翻ると、 光を受ける面が明るくなる。
                color: scale(c.color, 0.7 + 0.6 * turn.1.max(0.0)),
                opacity: shown * self.opacity.min(1.0),
            });
        }
    }
}

/// 1 フレームに描く物。
#[derive(Default)]
pub struct Storm {
    pub twisters: Vec<Twister>,
    /// 漏斗の奥と手前に見える破片。
    pub behind: Vec<Debris>,
    pub front: Vec<Debris>,
}

impl Storm {
    pub fn clear(&mut self) {
        self.twisters.clear();
        self.behind.clear();
        self.front.clear();
    }
}

#[derive(Default)]
pub struct TornadoState {
    tornadoes: Vec<Tornado>,
    rng: Rng,
}

impl TornadoState {
    /// `(x, y)` に 1 本立てる。 `speed` は回る速さ、 `spread` は太さ、 `count` は破片の数、
    /// `gravity` は放り出された破片の落ち方、 `lifetime` は消えるまでの長さ。
    pub fn launch(&mut self, x: f32, y: f32, params: &FxParams) {
        let r = &mut self.rng;
        let zoom = zoom((x, y), params);
        let height_px = (y / zoom.size - TOP_MARGIN_PX).clamp(HEIGHT_PX.0, HEIGHT_PX.1);
        let life = params.lifetime;
        let ink = ink(params.palette, r);
        let tinted = |base: Vec3| ink.map_or(base, |ink| mix(base, scale(ink, 0.6), TINT));
        let count = ((params.count.max(1) as f32 * CHUNKS_PER_COUNT) as usize).min(MAX_CHUNKS);
        let chunks = (0..count)
            .map(|_| {
                // 半分は立ち上がりと一緒に、 残りは後から次々に。
                let start = if r.unit() < 0.5 { r.range(0.0, GROW_S) } else { r.range(0.0, WEAR_FROM * life) };
                let lift = r.range(LIFT.0, LIFT.1);
                let leafy = r.unit() < LEAF_SHARE;
                let colors: &[Vec3] = if leafy { &LEAVES } else { &WOOD };
                // 上まで昇りきるか、 渦がほどける時に離れる。
                let top = start + r.range(0.75, 1.0) / lift;
                Chunk {
                    start,
                    lift,
                    phase: r.unit(),
                    hurry: r.range(HURRY.0, HURRY.1),
                    away: r.range(AWAY.0, AWAY.1),
                    // 大きい物は少ない。
                    long_px: CHUNK_PX.0 + (CHUNK_PX.1 - CHUNK_PX.0) * r.unit().powi(2),
                    slim: r.range(SLIM.0, SLIM.1),
                    leaf: if leafy { 1.0 } else { 0.0 },
                    tumble: r.range(TUMBLE.0, TUMBLE.1),
                    roll: r.range(0.0, std::f32::consts::TAU),
                    color: scale(colors[r.next() as usize % colors.len()], r.range(0.7, 1.15)),
                    leaves_at: top.min(life * r.range(WEAR_FROM, 0.95)),
                }
            })
            .collect();
        self.tornadoes.push(Tornado {
            foot: (x, y),
            height_px,
            radius_px: height_px * WIDE * (params.spread / 360.0).clamp(NARROWEST, 1.0),
            chunks,
            spin: TURNS * params.speed / BASE_SPEED,
            gravity: params.gravity,
            dust: tinted(DUST),
            smoke: tinted(SMOKE),
            opacity: params.opacity_3d / OPACITY_UNIT,
            zoom,
            seed: r.range(0.0, SEED_MAX),
            age: 0.0,
            life,
        });
        let over = self.tornadoes.len().saturating_sub(MAX_TORNADOES);
        self.tornadoes.drain(..over);
    }

    pub fn tick(&mut self, dt: f32) {
        self.tornadoes.retain_mut(|t| {
            t.age += dt;
            t.alive()
        });
    }

    pub fn is_empty(&self) -> bool {
        self.tornadoes.is_empty()
    }

    pub fn clear(&mut self) {
        self.tornadoes.clear();
    }

    pub fn collect(&self, to: &ToWorld, out: &mut Storm) {
        for t in &self.tornadoes {
            t.collect(to, out);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::FxPalette;
    use crate::material::FxMaterial;
    use crate::math::length;

    const TO: ToWorld = ToWorld { center: (0.0, 0.0), per_px: 1.0 };
    const FOOT: (f32, f32) = (500.0, 600.0);

    fn params() -> FxParams {
        let mut p = FxParams { count: 12, spread: 360.0, ..FxParams::default() };
        FxMaterial::TORNADO.apply_motion(&mut p);
        p
    }

    fn after(p: &FxParams, seconds: f32) -> (Storm, TornadoState) {
        let mut s = TornadoState::default();
        s.launch(FOOT.0, FOOT.1, p);
        s.tick(seconds);
        let mut out = Storm::default();
        s.collect(&TO, &mut out);
        (out, s)
    }

    fn debris(s: &Storm) -> Vec<Debris> {
        s.behind.iter().chain(&s.front).copied().collect()
    }

    #[test]
    fn 押した所から一本だけ立ち上がり_ほどけて消える() {
        let p = params();
        let at = |u: f32| after(&p, p.lifetime * u).0.twisters;
        let (start, full, late) = (at(0.02), at(0.5), at(0.92));
        assert_eq!((start.len(), full.len(), late.len()), (1, 1, 1));
        assert!((start[0].base[0] - FOOT.0).abs() < 3.0 && start[0].base[1] == -FOOT.1, "{:?}", start[0].base);
        assert!(start[0].grown < 0.3 && full[0].grown == 1.0, "伸びる");
        assert!(full[0].worn == 0.0 && late[0].worn > 0.5, "最後にほどける");
        assert!(full[0].turns > 1.0, "回っている");
        assert!(after(&p, p.lifetime + FALL_S + 0.1).1.is_empty());
    }

    #[test]
    fn 破片は渦の周りを回りながら昇る() {
        let p = params();
        let (_, s) = after(&p, 0.0);
        let t = &s.tornadoes[0];
        for c in t.chunks.iter().filter(|c| c.leaves_at - c.start > 0.4) {
            let at = |s: f32| t.riding(c, c.start + s).0;
            assert!(at(0.4)[1] > at(0.0)[1] + 15.0, "昇る {:?} → {:?}", at(0.0), at(0.4));
            assert!((at(0.4)[0] - FOOT.0).abs() < t.radius_px * AWAY.1 + t.height_px * 0.3, "離れすぎない");
        }
        let (mid, _) = after(&p, p.lifetime * 0.5);
        assert!(mid.behind.len() > 5 && mid.front.len() > 5, "奥と手前の両方 {} / {}", mid.behind.len(), mid.front.len());
    }

    #[test]
    fn 渦から離れる時に_破片は飛び跳ねない() {
        let p = params();
        let (_, mut s) = after(&p, 0.0);
        let t = &mut s.tornadoes[0];
        for i in 0..t.chunks.len() {
            let leaves_at = t.chunks[i].leaves_at;
            let mut at = |age: f32| {
                t.age = age;
                t.chunk(&t.chunks[i]).expect("飛んでいる").0
            };
            let jump = length(add(at(leaves_at + 0.004), scale(at(leaves_at - 0.004), -1.0)));
            assert!(jump < 20.0, "{jump}");
        }
    }

    #[test]
    fn 設定が効く() {
        let made = |p: FxParams| after(&p, 0.6).0;
        assert!(debris(&made(FxParams { count: 30, ..params() })).len() > debris(&made(FxParams { count: 5, ..params() })).len() * 3);
        assert!(made(FxParams { spread: 120.0, ..params() }).twisters[0].radius < made(params()).twisters[0].radius * 0.5);
        assert!(made(FxParams { speed: 800.0, ..params() }).twisters[0].turns > made(params()).twisters[0].turns * 1.5);
        assert!(made(FxParams { size_3d: 1.5, ..params() }).twisters[0].height > made(params()).twisters[0].height * 1.4);
        assert_ne!(made(FxParams { palette: FxPalette::Neon, ..params() }).twisters[0].smoke, SMOKE);
    }

    #[test]
    fn 上に余裕が無ければ低く立つ() {
        let mut s = TornadoState::default();
        for y in [40.0, 250.0, 900.0] {
            s.launch(100.0, y, &params());
        }
        let tall: Vec<f32> = s.tornadoes.iter().map(|t| t.height_px).collect();
        assert_eq!(tall, [HEIGHT_PX.0, 250.0 - TOP_MARGIN_PX, HEIGHT_PX.1]);
    }

    #[test]
    fn 連打しても数は上限で止まる() {
        let mut s = TornadoState::default();
        for _ in 0..30 {
            s.launch(100.0, 500.0, &params());
        }
        assert_eq!(s.tornadoes.len(), MAX_TORNADOES);
    }
}
