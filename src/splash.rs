//! 水しぶき: 押した所に水面があるつもりで、 王冠の形に跳ね、 真ん中から水柱が上がり、
//! 落ちた粒が波紋を残す。
//!
//! 近い水どうしがなめらかにつながって見えるのは murakumo の `LiquidPass` がやるので、
//! ここは水の糸の動きと千切れ方だけを決める。 水面の上では (右、 上、 手前) の論理 px で考え、 斜めに見下ろした
//! 形にして画面に置く。

use murakumo::{Drop, Ripple};

use crate::config::{FxPalette, FxParams};
use crate::look::OPACITY_UNIT;
use crate::math::{add, length, scale, smoothstep, sub, ToWorld, Vec3};
use crate::palette::{linear, pick_color, vivid};
use crate::rng::Rng;

/// 同時に飛ばす粒と波紋の数。 超えたら古い方から消す。
const MAX_NODES: usize = 6000;
const MAX_RIPPLES: usize = 96;
/// 見下ろす角度: 水面の奥行きが、 画面の縦にどれだけ写るか。
const TILT: f32 = 0.34;
/// 粒の大きさの基準になる `speed` (px/s)。 これより強いしぶきは粒も大きい。
const BASE_SPEED: f32 = 380.0;

/// 王冠: 縁の角の数 (`count` 1 つあたり)、 はじめの半径 (px)。
const HORNS_PER_COUNT: f32 = 1.1;
const HORNS: (usize, usize) = (6, 30);
const RIM_PX: f32 = 13.0;
/// 角の先の速さ (`speed` に掛ける): 外向きと上向き、 ばらつき。
const HORN_OUT: f32 = 0.46;
const HORN_UP: f32 = 1.05;
const HORN_JITTER: (f32, f32) = (0.62, 1.22);
/// 王冠の壁を作る縦の糸の数 (角 1 本あたり) と、 壁の高さ (角の先を 1 として)。
const THREADS_PER_HORN: usize = 6;
const WALL_TOP: f32 = 0.46;
const WALL_JITTER: (f32, f32) = (0.86, 1.10);
/// 角の細さ (大きいほど尖る)。
const HORN_SHARP: f32 = 5.0;
/// 糸 1 本の節の数 (壁、 角)。
const THREAD_NODES: (f32, f32) = (5.0, 13.0);
/// 糸の太さ (px): 根元、 先。 先端は表面張力で玉になる。
const THREAD_PX: (f32, f32) = (4.4, 2.3);
const TIP_SWELL: f32 = 1.6;
/// 節ごとの太さのばらつき。 千切れた後の粒の大きさの差になる。
const NODE_JITTER: (f32, f32) = (0.5, 1.3);
/// 奥の壁は、 手前の水を通して見えるので淡い。
const FAR_OPACITY: f32 = 0.60;
/// 細かいしぶきの数 (`count` 1 つあたり) と大きさ (px)。
const SPRAY_PER_COUNT: f32 = 8.0;
const SPRAY_PX: (f32, f32) = (0.7, 4.0);
/// 真ん中の水柱: 上がり始め (`speed` / `gravity` に対する比)、 節の数、 速さ、 太さ (px)。
const COLUMN_AT: f32 = 0.62;
const COLUMN_NODES: usize = 14;
const COLUMN_UP: f32 = 0.92;
const COLUMN_PX: (f32, f32) = (9.0, 3.6);

const DRAG: f32 = 0.35;
/// 千切れる長さ (px)。 糸はここまで伸びると切れて、 それぞれ丸い粒になる。
const SNAP_PX: (f32, f32) = (9.0, 26.0);
/// つながっていられる長さ (秒): 王冠の糸、 真ん中の水柱。
const THREAD_S: (f32, f32) = (0.45, 1.25);
const COLUMN_S: f32 = 3.0;
/// 離れた粒が速さの向きに伸びて見える長さ (秒) と、 その上限 (太さを 1 として)。
const SMEAR_S: f32 = 0.010;
const SMEAR_MAX: f32 = 1.6;
/// 消え始める所 (寿命に対する比)。
const FADE_FROM: f32 = 0.78;

/// 波紋: 始まり (秒)、 強さ。
const RINGS: [(f32, f32); 3] = [(0.0, 0.95), (0.10, 0.7), (0.56, 0.8)];
const RING_SPEED: f32 = 0.55;
const RING_WAVE_PX: f32 = 16.0;
const RING_S: f32 = 1.1;
/// 落ちた粒が残す小さな波紋: 残す割合と、 これより小さい粒は残さない大きさ (px)。
const PLIP_SHARE: f32 = 0.07;
const PLIP_MIN_PX: f32 = 2.0;
const PLIP: f32 = 0.35;

const WATER: Vec3 = [0.42, 0.78, 1.0];

/// 糸の節 1 つ。 次の節とつながっている間は糸、 切れたら 1 粒の水。
struct Node {
    /// 着水点からの (右、 上、 手前)。
    pos: Vec3,
    vel: Vec3,
    radius_px: f32,
    /// 出てくるまでの遅れ (秒)。
    delay: f32,
    /// 次の節との間がこれより伸びたら切れる (px)。 0 なら切れている。
    snap_px: f32,
}

/// 根元から先へ並んだ節。 1 つだけなら、 ばらの粒。
struct Strand {
    /// 着水点 (画面の論理 px)。
    foot: (f32, f32),
    nodes: Vec<Node>,
    gravity: f32,
    age: f32,
    life: f32,
    tint: Vec3,
    opacity: f32,
    /// 節どうしがつながっていられる長さ (秒)。
    bind_s: f32,
}

struct Ring {
    foot: (f32, f32),
    pos: Vec3,
    speed: f32,
    wave_px: f32,
    strength: f32,
    age: f32,
    life: f32,
}

/// 水面の上の位置を、 画面の位置にする。
fn on_screen(foot: (f32, f32), [right, up, near]: Vec3) -> Vec3 {
    [foot.0 + right, foot.1 - up + near * TILT, near * (1.0 - TILT)]
}

impl Strand {
    /// 進めて、 水面に落ちた節を外す。 落ちた所 (と粒の太さ) を `landed` に積む。
    fn tick(&mut self, dt: f32, landed: &mut Vec<(Vec3, f32)>) {
        let before = self.age;
        self.age += dt;
        for n in &mut self.nodes {
            let moving = (self.age - n.delay).max(0.0) - (before - n.delay).max(0.0);
            n.vel = scale(n.vel, (-DRAG * moving).exp());
            n.vel[1] -= self.gravity * moving;
            n.pos = add(n.pos, scale(n.vel, moving));
        }
        for i in 1..self.nodes.len() {
            let gap = length(sub(self.nodes[i].pos, self.nodes[i - 1].pos));
            // 時間が経つほど切れやすくなって、 最後は全部が玉になる。
            let hold = 1.0 - (self.age - self.nodes[i - 1].delay).max(0.0) / self.bind_s;
            if gap > self.nodes[i - 1].snap_px * hold {
                self.nodes[i - 1].snap_px = 0.0;
            }
        }
        let mut i = 0;
        while i < self.nodes.len() {
            let n = &self.nodes[i];
            if n.pos[1] > -n.radius_px || n.vel[1] > 0.0 {
                i += 1;
                continue;
            }
            landed.push((n.pos, n.radius_px));
            self.nodes.remove(i);
            if i > 0 {
                self.nodes[i - 1].snap_px = 0.0;
            }
        }
    }

    fn alive(&self) -> bool {
        self.age < self.life && !self.nodes.is_empty()
    }

    fn collect(&self, to: &ToWorld, out: &mut Vec<Drop>) {
        let left = 1.0 - smoothstep(FADE_FROM, 1.0, self.age / self.life);
        let at = |i: usize| on_screen(self.foot, self.nodes[i].pos);
        for (i, n) in self.nodes.iter().enumerate().filter(|(_, n)| self.age >= n.delay) {
            let here = at(i);
            let before = (i > 0 && self.nodes[i - 1].snap_px > 0.0).then(|| sub(here, at(i - 1)));
            let after = (n.snap_px > 0.0 && i + 1 < self.nodes.len()).then(|| sub(at(i + 1), here));
            let (center, smear, thick) = match (before, after) {
                (None, None) => {
                    let [right, up, near] = n.vel;
                    let v = scale([right, -up + near * TILT, 0.0], SMEAR_S);
                    let len = length(v).max(1e-3);
                    let v = scale(v, (SMEAR_MAX * n.radius_px / len).min(1.0));
                    (here, v, n.radius_px / (1.0 + 0.5 * length(v) / n.radius_px).sqrt())
                }
                (before, after) => {
                    // 隣の節の手前まで伸ばして、 すき間なくつなぐ。 伸びた分だけ細くなる。
                    let (b, a) = (before.unwrap_or_default(), after.unwrap_or_default());
                    let v = add(a, b);
                    let center = add(here, scale(sub(a, b), 0.25));
                    (center, v, n.radius_px / (1.0 + 0.35 * length(v) / n.radius_px).sqrt())
                }
            };
            out.push(Drop {
                center: to.point(center),
                radius: thick * left.sqrt() * to.per_px,
                smear: to.vector([smear[0], smear[1], 0.0]),
                tint: self.tint,
                opacity: self.opacity * left,
            });
        }
    }
}

#[derive(Default)]
pub struct SplashState {
    strands: Vec<Strand>,
    rings: Vec<Ring>,
    rng: Rng,
}

/// 1 回のしぶきで共通の値。
struct Source<'a> {
    foot: (f32, f32),
    params: &'a FxParams,
    tint: Vec3,
    /// 粒の大きさの倍率。
    size: f32,
}

impl Source<'_> {
    /// 横へ広がる勢いの倍率。
    fn spread(&self) -> f32 {
        (self.params.spread / 360.0).clamp(0.25, 1.0)
    }

    /// `near` = 着水点より手前にある度合い (-1..=1)。
    fn strand(&self, nodes: Vec<Node>, near: f32, bind_s: f32) -> Strand {
        let opacity = (self.params.opacity_3d / OPACITY_UNIT).clamp(0.0, 1.0);
        Strand {
            foot: self.foot,
            nodes,
            gravity: self.params.gravity,
            age: 0.0,
            life: self.params.lifetime * 1.5,
            tint: self.tint,
            bind_s,
            opacity: opacity * (FAR_OPACITY + (1.0 - FAR_OPACITY) * smoothstep(-0.7, 0.4, near)),
        }
    }
}

impl SplashState {
    /// `(x, y)` で水を跳ねさせる。 `speed` は高さ、 `spread` は横への広がり、 `count` は
    /// 王冠の角としぶきの数、 `gravity` は落ちる速さ。
    pub fn launch(&mut self, x: f32, y: f32, params: &FxParams) {
        let tint = match params.palette {
            FxPalette::Default => WATER,
            palette => vivid(linear(pick_color(palette, self.rng.next() as usize % 5, self.rng.unit(), 0))),
        };
        let size = (params.speed / BASE_SPEED).max(0.0).sqrt();
        let source = Source { foot: (x, y), params, tint, size };
        self.crown(&source);
        self.spray(&source);
        self.column(&source);
        for (at, strength) in RINGS {
            self.rings.push(Ring {
                foot: source.foot,
                pos: [0.0; 3],
                speed: params.speed * RING_SPEED,
                wave_px: RING_WAVE_PX * size,
                strength,
                age: -at * params.lifetime.min(1.0),
                life: RING_S,
            });
        }
        self.enforce_caps();
    }

    /// 外へ開きながら立ち上がる壁と、 その縁から伸びる角。 どちらも縦の糸の集まりで、
    /// 出たては隙間なく並んで膜に見え、 広がると裂けて糸になり、 最後は粒に千切れる。
    fn crown(&mut self, from: &Source) {
        let (p, r) = (from.params, &mut self.rng);
        let horns = ((p.count.max(1) as f32 * HORNS_PER_COUNT) as usize).clamp(HORNS.0, HORNS.1);
        let (out, up) = (p.speed * HORN_OUT * from.spread(), p.speed * HORN_UP);
        let rim = RIM_PX * from.size;
        let turn = r.range(0.0, std::f32::consts::TAU);
        let powers: Vec<f32> = (0..horns).map(|_| r.range(HORN_JITTER.0, HORN_JITTER.1)).collect();
        let threads = horns * THREADS_PER_HORN;
        for i in 0..threads {
            let along = i as f32 / THREADS_PER_HORN as f32 + r.range(-0.07, 0.07);
            let around = turn + along / horns as f32 * std::f32::consts::TAU;
            // 一番近い角の、 どれだけ真ん中にいるか。
            let horn = powers[(along.round() as usize) % horns];
            let peak = (1.0 - 2.0 * (along - along.round()).abs()).max(0.0).powf(HORN_SHARP);
            let height = WALL_TOP * r.range(WALL_JITTER.0, WALL_JITTER.1) * (1.0 - peak) + horn * peak;
            let count = THREAD_NODES.0 + (THREAD_NODES.1 - THREAD_NODES.0) * peak * horn;
            let (sin, cos) = around.sin_cos();
            // 伸びるほど横へ曲がる。
            let bend = r.range(-0.42, 0.42);
            let count = count.round() as usize;
            let nodes = (0..count)
                .map(|k| {
                    let f = (k + 1) as f32 / count as f32;
                    let speed = out * (0.30 + 0.62 * f) * (0.6 + 0.4 * height);
                    let side = (bend * f * f + r.range(-0.035, 0.035)) * speed;
                    let gap = r.range(0.9, 1.1);
                    let tip = if k + 1 == count { TIP_SWELL } else { 1.0 };
                    Node {
                        pos: [cos * rim, 0.0, sin * rim],
                        vel: [cos * speed - sin * side, up * height * f * gap, sin * speed + cos * side],
                        radius_px: (THREAD_PX.0 + (THREAD_PX.1 - THREAD_PX.0) * f) * tip * r.range(NODE_JITTER.0, NODE_JITTER.1) * from.size,
                        delay: (1.0 - f) * 0.045,
                        snap_px: r.range(SNAP_PX.0, SNAP_PX.1) * from.size,
                    }
                })
                .collect();
            self.strands.push(from.strand(nodes, sin, r.range(THREAD_S.0, THREAD_S.1)));
        }
    }

    /// 王冠より速く、 ばらばらに飛ぶ細かい粒。
    fn spray(&mut self, from: &Source) {
        let (p, r) = (from.params, &mut self.rng);
        for _ in 0..(p.count.max(1) as f32 * SPRAY_PER_COUNT) as usize {
            let (sin, cos) = r.range(0.0, std::f32::consts::TAU).sin_cos();
            let out = p.speed * r.range(0.08, 0.80) * from.spread();
            let rim = RIM_PX * from.size;
            let node = Node {
                pos: [cos * rim, 0.0, sin * rim],
                vel: [cos * out, p.speed * r.range(0.35, 1.40), sin * out],
                // ほとんどは霧のように細かい。
                radius_px: (SPRAY_PX.0 + (SPRAY_PX.1 - SPRAY_PX.0) * r.unit().powi(3)) * from.size,
                delay: r.range(0.0, 0.07),
                snap_px: 0.0,
            };
            self.strands.push(from.strand(vec![node], sin, THREAD_S.0));
        }
    }

    /// へこんだ水面が戻る勢いで、 真ん中から上がる柱。 先が玉になって離れる。
    fn column(&mut self, from: &Source) {
        let (p, r) = (from.params, &mut self.rng);
        let start = COLUMN_AT * p.speed / p.gravity.max(200.0);
        let lean = [r.range(-14.0, 14.0), 0.0, r.range(-8.0, 8.0)];
        let nodes = (0..COLUMN_NODES)
            .map(|k| {
                let f = (k + 1) as f32 / COLUMN_NODES as f32;
                let tip = if k + 1 == COLUMN_NODES { TIP_SWELL } else { 1.0 };
                Node {
                    pos: [0.0; 3],
                    vel: add([0.0, p.speed * COLUMN_UP * f, 0.0], scale(lean, f)),
                    radius_px: (COLUMN_PX.0 + (COLUMN_PX.1 - COLUMN_PX.0) * f) * tip * from.size,
                    delay: start + (1.0 - f) * 0.05,
                    snap_px: r.range(SNAP_PX.0, SNAP_PX.1) * from.size,
                }
            })
            .collect();
        self.strands.push(from.strand(nodes, 1.0, COLUMN_S));
    }

    pub fn tick(&mut self, dt: f32) {
        let mut landed = Vec::new();
        let Self { strands, rings, rng } = self;
        strands.retain_mut(|s| {
            s.tick(dt, &mut landed);
            // 着水した所に小さな波紋。
            for (pos, radius_px) in landed.drain(..) {
                if radius_px > PLIP_MIN_PX && rng.unit() < PLIP_SHARE {
                    rings.push(Ring {
                        foot: s.foot,
                        pos: [pos[0], 0.0, pos[2]],
                        speed: BASE_SPEED * RING_SPEED * 0.22,
                        wave_px: RING_WAVE_PX * 0.45,
                        strength: PLIP,
                        age: 0.0,
                        life: RING_S * 0.5,
                    });
                }
            }
            s.alive()
        });
        rings.retain_mut(|r| {
            r.age += dt;
            r.age < r.life
        });
        self.enforce_caps();
    }

    fn enforce_caps(&mut self) {
        let mut nodes: usize = self.strands.iter().map(|s| s.nodes.len()).sum();
        let mut old = 0;
        while nodes > MAX_NODES {
            nodes -= self.strands[old].nodes.len();
            old += 1;
        }
        self.strands.drain(..old);
        let over = self.rings.len().saturating_sub(MAX_RIPPLES);
        self.rings.drain(..over);
    }

    pub fn is_empty(&self) -> bool {
        self.strands.is_empty() && self.rings.is_empty()
    }

    pub fn clear(&mut self) {
        self.strands.clear();
        self.rings.clear();
    }

    pub fn collect(&self, to: &ToWorld, drops: &mut Vec<Drop>, ripples: &mut Vec<Ripple>) {
        for s in &self.strands {
            s.collect(to, drops);
        }
        ripples.extend(self.rings.iter().filter(|r| r.age >= 0.0).map(|r| {
            let u = r.age / r.life;
            // 広がるほど遅く、 弱く。
            let radius = r.speed * r.life * (1.0 - (1.0 - u).powi(2)) * 0.5 + r.wave_px;
            Ripple {
                center: to.point(on_screen(r.foot, r.pos)),
                radius: radius * to.per_px,
                wavelength: r.wave_px * (1.0 + 0.6 * u) * to.per_px,
                strength: r.strength * (1.0 - u).powi(2),
                squash: TILT,
            }
        }));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::material::FxMaterial;

    const DT: f32 = 1.0 / 60.0;
    const TO: ToWorld = ToWorld { center: (0.0, 0.0), per_px: 1.0 };

    fn params() -> FxParams {
        let mut p = FxParams { count: 12, spread: 360.0, ..FxParams::default() };
        FxMaterial::WATER.apply_motion(&mut p);
        p
    }

    fn after(p: &FxParams, seconds: f32) -> SplashState {
        let mut s = SplashState::default();
        s.launch(400.0, 400.0, p);
        for _ in 0..(seconds / DT).round() as usize {
            s.tick(DT);
        }
        s
    }

    /// (横幅、 高さ)。
    fn extent(s: &SplashState) -> (f32, f32) {
        let max = |f: fn(&Node) -> f32| s.strands.iter().flat_map(|s| &s.nodes).map(f).fold(0.0, f32::max);
        (max(|p| p.pos[0].abs()), max(|p| p.pos[1]))
    }

    #[test]
    fn 王冠は開きながら立ち上がり_全部落ちて消える() {
        let p = params();
        let (early, high) = (extent(&after(&p, 0.05)), extent(&after(&p, 0.35)));
        assert!(high.0 > early.0 * 2.0 && high.1 > early.1 * 2.0, "{early:?} → {high:?}");
        assert!(after(&p, 3.0).is_empty());
    }

    #[test]
    fn 水柱は王冠より後から上がる() {
        let p = params();
        let middle = |s: f32| {
            let s = after(&p, s);
            let up = s.strands.iter().flat_map(|s| &s.nodes).filter(|n| n.pos[1] > 4.0);
            up.filter(|n| n.pos[0].hypot(n.pos[2]) < 6.0).count()
        };
        assert_eq!(middle(0.1), 0);
        assert!(middle(0.5) > 5, "{}", middle(0.5));
    }

    #[test]
    fn 強さと広がりが設定で変わる() {
        let at = |p: &FxParams| extent(&after(p, 0.25));
        let (weak, strong) = (at(&FxParams { speed: 250.0, ..params() }), at(&FxParams { speed: 600.0, ..params() }));
        assert!(strong.1 > weak.1 * 1.8, "高さ {weak:?} {strong:?}");
        let narrow = at(&FxParams { spread: 90.0, ..params() });
        assert!(narrow.0 < at(&params()).0 * 0.6, "横幅 {narrow:?}");
    }

    #[test]
    fn 糸は伸びるとつながりが切れて粒になる() {
        let linked = |s: f32| {
            let s = after(&params(), s);
            s.strands.iter().flat_map(|s| &s.nodes).filter(|n| n.snap_px > 0.0).count()
        };
        let (early, late) = (linked(0.05), linked(0.45));
        assert!(early > 200 && late * 3 < early, "つながっている所 {early} → {late}");
        // つながっている間は、 節どうしの間に隙間が無い。
        let s = after(&params(), 0.1);
        for strand in &s.strands {
            for pair in strand.nodes.windows(2).filter(|p| p[0].snap_px > 0.0) {
                assert!(length(sub(pair[1].pos, pair[0].pos)) <= pair[0].snap_px);
            }
        }
    }

    #[test]
    fn 粒は水面で止まり_波紋を残す() {
        let s = after(&params(), 0.8);
        assert!(s.strands.iter().flat_map(|s| &s.nodes).all(|n| n.pos[1] > -n.radius_px || n.vel[1] > 0.0));
        let (mut drops, mut ripples) = (Vec::new(), Vec::new());
        s.collect(&TO, &mut drops, &mut ripples);
        assert!(ripples.len() > RINGS.len(), "落ちた粒の波紋もある {}", ripples.len());
        assert!(ripples.iter().all(|r| r.squash == TILT && r.strength >= 0.0));
    }

    #[test]
    fn 連打しても数は上限で止まる() {
        let mut s = SplashState::default();
        for _ in 0..60 {
            s.launch(100.0, 300.0, &FxParams { count: 50, ..params() });
        }
        assert!(s.strands.iter().map(|s| s.nodes.len()).sum::<usize>() <= MAX_NODES && s.rings.len() <= MAX_RIPPLES);
    }
}
