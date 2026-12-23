//! 花火: 打ち上げ → 開花 → (千輪だけ) 燃え尽きた先でもう一度開く。
//!
//! 位置は「生まれた点 + 初速」 から式で直接求める。 履歴を持たずに少し前の
//! 位置も出せるので、 尾はそれを 3 点つないだ曲線の帯 (murakumo の `Spark`)
//! 1 本で描ける。 座標は論理 px (左上原点、 y は下向き、 z は手前が正)。

use murakumo::Spark;

use crate::config::FxParams;
use crate::palette::pick_color;
use crate::rng::Rng;

type Vec3 = [f32; 3];

/// `params.count` 1 つあたりの星の数。 スライダーは 2D 粒子と共用 (1..=50) で、
/// 花火の星としてはそのままだと少なすぎる。
const STARS_PER_COUNT: usize = 8;
const MAX_STARS_PER_SHELL: usize = 320;
/// 同時に生きられる星の数。 超えたら古い方から捨てる。
const MAX_STARS: usize = 4096;

/// 打ち上げの高さと、 その高さを昇りきる時間。 低い時は時間も縮める。
const RISE_PX: f32 = 220.0;
const RISE_S: f32 = 0.45;
/// 開く位置をこれより画面の上端に近づけない。
const TOP_MARGIN_PX: f32 = 90.0;
/// これより低くしか上がれないなら、 昇らせずその場で開く。
const MIN_RISE_PX: f32 = 30.0;

/// 金色 (打ち上げの尾 / 柳 / 燃え尽きる星)。 linear。
const GOLD: Vec3 = [1.0, 0.52, 0.14];
const WHITE: Vec3 = [1.0, 0.95, 0.85];
const ROCKET_WIDTH_PX: f32 = 9.0;
const ROCKET_TRAIL_S: f32 = 0.16;
const ROCKET_BRIGHTNESS: f32 = 0.9;
/// 開いた瞬間の閃光。
const FLASH_WIDTH_PX: f32 = 90.0;
const FLASH_LIFE_S: f32 = 0.22;

/// 芯 (内側の輪) に回す星の割合と、 外側に対する速さ。
const CORE_SHARE: f32 = 0.3;
const CORE_SPEED: f32 = 0.5;
/// 星ごとの速さ / 寿命のばらつき。
const SPEED_JITTER: (f32, f32) = (0.93, 1.07);
const LIFE_JITTER: (f32, f32) = (0.85, 1.1);
/// 隣り合う星の角度をずらす量 (黄金角)。 球面にむらなく散る。
const GOLDEN_ANGLE: f32 = 2.399_963;

/// 千輪で、 1 つの星が開き直す時の子の数・速さ・寿命 (親に対する比)。
const BLOOM_STARS: usize = 9;
const BLOOM_SPEED: f32 = 0.32;
const BLOOM_LIFE: f32 = 0.5;
/// 開き直す花火は星を減らす (子の分だけ増えるので)。
const BLOOM_PARENT_SHARE: f32 = 0.35;

/// `opacity_3d` の既定 (1.8) で明るさがちょうど 1 になる割り算。
const OPACITY_UNIT: f32 = 1.8;

/// 花火の種類ごとの性格。 倍率は `FxParams` の値に掛ける。
struct Style {
    speed: f32,
    gravity: f32,
    life: f32,
    /// 空気抵抗 (1/s)。 大きいほど勢いよく開いてぴたりと止まる。
    drag: f32,
    /// 尾の長さ (何秒前の位置まで引くか)。
    trail_s: f32,
    width_px: f32,
    gold_tail: bool,
    has_core: bool,
    /// 燃え際にちらつく。
    twinkle: bool,
    /// 燃え尽きた所でもう一度開く。
    blooms_again: bool,
}

/// 上げる順。 1 発ごとに次の種類へ進む。
static STYLES: [Style; 4] = [
    // 菊: 尾を引いて丸く開く。
    Style { speed: 1.0, gravity: 1.0, life: 1.0, drag: 2.2, trail_s: 0.32, width_px: 8.0, gold_tail: true, has_core: true, twinkle: false, blooms_again: false },
    // 牡丹: 尾を引かない光の玉。
    Style { speed: 1.05, gravity: 1.0, life: 0.95, drag: 2.6, trail_s: 0.05, width_px: 11.0, gold_tail: false, has_core: true, twinkle: true, blooms_again: false },
    // 柳: 金の尾が長く垂れる。
    Style { speed: 0.9, gravity: 2.6, life: 1.45, drag: 2.6, trail_s: 0.6, width_px: 7.0, gold_tail: true, has_core: false, twinkle: true, blooms_again: false },
    // 千輪: 散った先で小さな花が一斉に開く。
    Style { speed: 1.0, gravity: 0.8, life: 0.55, drag: 2.4, trail_s: 0.12, width_px: 7.0, gold_tail: false, has_core: false, twinkle: false, blooms_again: true },
];

/// 昇っている玉。
struct Shell {
    x: f32,
    y: f32,
    rise_px: f32,
    rise_s: f32,
    age: f32,
    params: FxParams,
    style: &'static Style,
    serial: usize,
}

impl Shell {
    /// `age` 秒後の位置。 頂点で速さが 0 になるよう減速しながら昇る。
    fn pos(&self, age: f32) -> Vec3 {
        // その場で開く玉は rise_s が 0 (割ると NaN になって何も映らない)。
        if self.rise_s <= 0.0 {
            return [self.x, self.y, 0.0];
        }
        let left = 1.0 - (age / self.rise_s).clamp(0.0, 1.0);
        [self.x, self.y - self.rise_px * (1.0 - left * left), 0.0]
    }
}

/// 燃えている星 1 つ。
#[derive(Clone)]
struct Star {
    origin: Vec3,
    vel: Vec3,
    drag: f32,
    gravity: f32,
    age: f32,
    life: f32,
    trail_s: f32,
    width_px: f32,
    color: Vec3,
    tail_color: Vec3,
    brightness: f32,
    /// ちらつきの位相。 `None` ならちらつかない。
    twinkle: Option<f32>,
    blooms_again: bool,
}

impl Star {
    /// 空気抵抗と重力を受けた `age` 秒後の位置 (`dv/dt = g - k v` の解)。
    fn pos(&self, age: f32) -> Vec3 {
        let t = age.max(0.0);
        let glide = (1.0 - (-self.drag * t).exp()) / self.drag;
        let fall = self.gravity / self.drag * (t - glide);
        [
            self.origin[0] + self.vel[0] * glide,
            self.origin[1] + self.vel[1] * glide + fall,
            self.origin[2] + self.vel[2] * glide,
        ]
    }

    /// 開いた瞬間に強く光り、 後半で薄れる。
    fn glow(&self) -> f32 {
        let u = (self.age / self.life).clamp(0.0, 1.0);
        let flash = 1.0 + 1.2 * (-self.age * 14.0).exp();
        let fade = 1.0 - smoothstep(0.5, 1.0, u);
        let flicker = match self.twinkle {
            Some(phase) if u > 0.4 => 0.55 + 0.45 * (self.age * 55.0 + phase).sin(),
            _ => 1.0,
        };
        self.brightness * flash * fade * flicker
    }

    fn alive(&self) -> bool {
        self.age < self.life
    }
}

#[derive(Default)]
pub struct HanabiState {
    shells: Vec<Shell>,
    stars: Vec<Star>,
    /// 今まで上げた数。 種類と色を順に回すのに使う。
    fired: usize,
    rng: Rng,
}

impl HanabiState {
    /// `(x, y)` から 1 発上げる。 上に余裕が無ければその場で開く。
    pub fn launch(&mut self, x: f32, y: f32, params: &FxParams) {
        let room = (y - TOP_MARGIN_PX).clamp(0.0, RISE_PX);
        let rise_px = if room < MIN_RISE_PX { 0.0 } else { room };
        let shell = Shell {
            x,
            y,
            rise_px,
            rise_s: RISE_S * (rise_px / RISE_PX).sqrt(),
            age: 0.0,
            params: *params,
            style: &STYLES[self.fired % STYLES.len()],
            serial: self.fired,
        };
        self.fired += 1;
        if rise_px > 0.0 {
            self.shells.push(shell);
        } else {
            self.burst(&shell, 0.0);
        }
    }

    pub fn tick(&mut self, dt: f32) {
        // 先に星を進める。 このフレームで開いた星を二重に進めないため。
        let mut blooms = Vec::new();
        self.stars.retain_mut(|star| {
            star.age += dt;
            if !star.alive() && star.blooms_again {
                blooms.push(star.clone());
            }
            star.alive()
        });
        for parent in &blooms {
            self.bloom_again(parent);
        }

        let mut opened = Vec::new();
        for shell in std::mem::take(&mut self.shells) {
            let shell = Shell { age: shell.age + dt, ..shell };
            if shell.age >= shell.rise_s {
                opened.push(shell);
            } else {
                self.shells.push(shell);
            }
        }
        for shell in &opened {
            self.burst(shell, shell.age - shell.rise_s);
        }
    }

    pub fn is_empty(&self) -> bool {
        self.shells.is_empty() && self.stars.is_empty()
    }

    pub fn clear(&mut self) {
        self.shells.clear();
        self.stars.clear();
    }

    /// 今の姿を `out` に積む。 `to_world` は論理 px → world 座標、
    /// `world_per_px` は太さの換算。
    pub fn collect_sparks(&self, to_world: impl Fn(Vec3) -> Vec3, world_per_px: f32, out: &mut Vec<Spark>) {
        out.extend(self.shells.iter().map(|s| {
            let at = |back: f32| to_world(s.pos(s.age - back));
            Spark::streak(
                [at(0.0), at(ROCKET_TRAIL_S * 0.5), at(ROCKET_TRAIL_S)],
                ROCKET_WIDTH_PX * world_per_px,
                WHITE,
                GOLD,
                ROCKET_BRIGHTNESS * brightness(&s.params),
            )
        }));
        out.extend(self.stars.iter().map(|s| {
            let at = |back: f32| to_world(s.pos(s.age - back));
            Spark::streak(
                [at(0.0), at(s.trail_s * 0.5), at(s.trail_s)],
                s.width_px * world_per_px,
                s.color,
                s.tail_color,
                s.glow(),
            )
        }));
    }

    /// 頂点で開く。 `late` はフレームの端数 (もう開いてから過ぎた時間)。
    fn burst(&mut self, shell: &Shell, late: f32) {
        let (p, style) = (&shell.params, shell.style);
        let center = shell.pos(shell.rise_s);
        let brightness = brightness(p);
        let mut count = (p.count.max(1) as usize * STARS_PER_COUNT).min(MAX_STARS_PER_SHELL);
        if style.blooms_again {
            count = ((count as f32 * BLOOM_PARENT_SHARE) as usize).max(1);
        }
        // 1 発の中は外と芯の 2 色。 星ごとに変えると濁って花火に見えない。
        let hue = self.rng.unit();
        let pick = |i: usize, t: f32| linear(pick_color(p.palette, i, t, 0));
        let (outer, inner) = (pick(shell.serial, hue), pick(shell.serial + 2, hue + 0.45));

        self.stars.push(Star {
            origin: center,
            vel: [0.0; 3],
            drag: 1.0,
            gravity: 0.0,
            age: late,
            life: FLASH_LIFE_S,
            trail_s: 0.0,
            width_px: FLASH_WIDTH_PX,
            color: WHITE,
            tail_color: WHITE,
            brightness: brightness * 0.8,
            twinkle: None,
            blooms_again: false,
        });

        let core = if style.has_core { (count as f32 * CORE_SHARE) as usize } else { 0 };
        for (n, speed, color) in [(count - core, 1.0, outer), (core, CORE_SPEED, inner)] {
            let turn = self.rng.unit() * std::f32::consts::TAU;
            for i in 0..n {
                let dir = cone_direction(i, n, p.spread, turn);
                let v = p.speed * style.speed * speed * self.rng.range(SPEED_JITTER.0, SPEED_JITTER.1);
                let life = p.lifetime * style.life * self.rng.range(LIFE_JITTER.0, LIFE_JITTER.1);
                let phase = self.rng.unit() * std::f32::consts::TAU;
                self.stars.push(Star {
                    origin: center,
                    vel: dir.map(|d| d * v),
                    drag: style.drag,
                    gravity: p.gravity * style.gravity,
                    age: late,
                    life,
                    trail_s: style.trail_s,
                    width_px: style.width_px,
                    color,
                    tail_color: if style.gold_tail { GOLD } else { color },
                    brightness,
                    twinkle: style.twinkle.then_some(phase),
                    blooms_again: style.blooms_again,
                });
            }
        }
        self.enforce_cap();
    }

    /// 燃え尽きた星の所で小さく開き直す。
    fn bloom_again(&mut self, parent: &Star) {
        let center = parent.pos(parent.life);
        let speed = length(parent.vel) * BLOOM_SPEED;
        let turn = self.rng.unit() * std::f32::consts::TAU;
        for i in 0..BLOOM_STARS {
            let dir = cone_direction(i, BLOOM_STARS, 360.0, turn);
            self.stars.push(Star {
                origin: center,
                vel: dir.map(|d| d * speed),
                age: parent.age - parent.life,
                life: parent.life * BLOOM_LIFE * self.rng.range(LIFE_JITTER.0, LIFE_JITTER.1),
                tail_color: GOLD,
                blooms_again: false,
                ..parent.clone()
            });
        }
        self.enforce_cap();
    }

    fn enforce_cap(&mut self) {
        let over = self.stars.len().saturating_sub(MAX_STARS);
        self.stars.drain(..over);
    }
}

fn brightness(params: &FxParams) -> f32 {
    params.opacity_3d / OPACITY_UNIT
}

/// 真上を軸に `spread` 度まで開いた範囲へ、 `n` 個をむらなく散らした `i` 番目の
/// 向き。 360 度で球面全体。
fn cone_direction(i: usize, n: usize, spread: f32, turn: f32) -> Vec3 {
    let half = (spread.clamp(0.0, 360.0) * 0.5).to_radians();
    let up = 1.0 - (1.0 - half.cos()) * (i as f32 + 0.5) / n as f32;
    let side = (1.0 - up * up).max(0.0).sqrt();
    let around = i as f32 * GOLDEN_ANGLE + turn;
    [side * around.cos(), -up, side * around.sin()]
}

/// 画面用の色 (sRGB) を、 光の足し算ができる linear に直す。
fn linear(c: sabitori::Color) -> Vec3 {
    [c.r, c.g, c.b].map(|v| v.powf(2.2))
}

fn length(v: Vec3) -> f32 {
    v.iter().map(|c| c * c).sum::<f32>().sqrt()
}

fn smoothstep(lo: f32, hi: f32, x: f32) -> f32 {
    let t = ((x - lo) / (hi - lo)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

#[cfg(test)]
mod tests {
    use super::*;

    const DT: f32 = 1.0 / 60.0;
    /// 上に十分な余裕がある打ち上げ位置。
    const FROM: (f32, f32) = (500.0, 800.0);

    fn params() -> FxParams {
        FxParams { count: 12, speed: 520.0, gravity: 160.0, lifetime: 1.0, ..FxParams::default() }
    }

    fn run(s: &mut HanabiState, seconds: f32) {
        for _ in 0..(seconds / DT).ceil() as usize {
            s.tick(DT);
        }
    }

    /// 次に上がる種類を `STYLES` の番号で選んだ状態。
    fn next_style(i: usize) -> HanabiState {
        HanabiState { fired: i, ..HanabiState::default() }
    }

    #[test]
    fn 昇ってから開く() {
        let mut s = HanabiState::default();
        s.launch(FROM.0, FROM.1, &params());
        assert_eq!((s.shells.len(), s.stars.len()), (1, 0), "まだ開かない");
        s.tick(RISE_S * 0.5);
        let y = s.shells[0].pos(s.shells[0].age)[1];
        assert!(y < FROM.1 && y > FROM.1 - RISE_PX, "途中まで昇った {y}");
        s.tick(RISE_S * 0.5 + DT);
        assert!(s.shells.is_empty());
        assert_eq!(s.stars.len(), 12 * STARS_PER_COUNT + 1, "星 + 閃光");
        assert_eq!(s.stars[1].origin, [FROM.0, FROM.1 - RISE_PX, 0.0], "頂点で開く");
    }

    #[test]
    fn 上端に近ければその場で開く() {
        let mut s = HanabiState::default();
        let y = TOP_MARGIN_PX + MIN_RISE_PX - 1.0;
        s.launch(500.0, y, &params());
        assert!(s.shells.is_empty() && !s.stars.is_empty());
        assert!(s.stars.iter().all(|x| x.origin == [500.0, y, 0.0]));
    }

    #[test]
    fn 開く位置は上端の余白より上に行かない() {
        for y in [120.0, 150.0, 250.0, 309.0, 1000.0] {
            let mut s = HanabiState::default();
            s.launch(0.0, y, &params());
            run(&mut s, RISE_S + DT);
            assert!(s.stars[0].origin[1] >= TOP_MARGIN_PX - 0.01, "y={y} → {}", s.stars[0].origin[1]);
        }
    }

    #[test]
    fn どの種類も最後は全部消える() {
        for i in 0..STYLES.len() {
            let mut s = next_style(i);
            s.launch(FROM.0, FROM.1, &params());
            run(&mut s, 4.0);
            assert!(s.is_empty(), "STYLES[{i}] が残った");
        }
    }

    #[test]
    fn 千輪は燃え尽きた所でもう一度だけ開く() {
        let i = STYLES.iter().position(|s| s.blooms_again).expect("千輪");
        let mut s = next_style(i);
        s.launch(FROM.0, FROM.1, &params());
        run(&mut s, RISE_S + DT);
        let parents = s.stars.iter().filter(|x| x.blooms_again).count();
        assert!(parents > 0);
        let mut children = 0;
        for _ in 0..240 {
            let before = s.stars.iter().filter(|x| x.blooms_again).count();
            s.tick(DT);
            children += (before - s.stars.iter().filter(|x| x.blooms_again).count()) * BLOOM_STARS;
        }
        assert_eq!(children, parents * BLOOM_STARS);
        assert!(s.is_empty(), "子はもう開かない");
    }

    #[test]
    fn 種類は順に回る() {
        let mut s = HanabiState::default();
        for _ in 0..=STYLES.len() {
            s.launch(FROM.0, FROM.1, &params());
        }
        assert!(std::ptr::eq(s.shells[0].style, &STYLES[0]));
        assert!(std::ptr::eq(s.shells[1].style, &STYLES[1]));
        assert!(std::ptr::eq(s.shells[STYLES.len()].style, &STYLES[0]), "一周して戻る");
    }

    #[test]
    fn 連打しても星は上限まで() {
        let mut s = HanabiState::default();
        for _ in 0..40 {
            // 上端なので昇らずすぐ開く。
            s.launch(0.0, 0.0, &FxParams { count: 50, ..params() });
        }
        assert_eq!(s.stars.len(), MAX_STARS);
        assert_eq!(s.stars.last().map(|x| x.age), Some(0.0), "新しい方が残る");
    }

    #[test]
    fn 星は抵抗で減速しながら重力で垂れる() {
        let star = Star {
            origin: [0.0; 3],
            vel: [400.0, 0.0, 0.0],
            drag: 2.0,
            gravity: 200.0,
            age: 0.0,
            life: 2.0,
            trail_s: 0.0,
            width_px: 1.0,
            color: WHITE,
            tail_color: WHITE,
            brightness: 1.0,
            twinkle: None,
            blooms_again: false,
        };
        let x = |t: f32| star.pos(t)[0];
        assert!(x(0.2) - x(0.0) > 2.0 * (x(1.2) - x(1.0)), "だんだん遅くなる");
        assert!(star.pos(1.0)[1] > star.pos(0.5)[1], "y は下向きに増える");
        // 細かく刻んだ積分と式が一致する。
        let (mut p, mut v, dt) = ([0.0f32; 2], [400.0f32, 0.0], 1e-4);
        for _ in 0..10_000 {
            v = [v[0] - 2.0 * v[0] * dt, v[1] + (200.0 - 2.0 * v[1]) * dt];
            p = [p[0] + v[0] * dt, p[1] + v[1] * dt];
        }
        let got = star.pos(1.0);
        assert!((got[0] - p[0]).abs() < 0.5 && (got[1] - p[1]).abs() < 0.5, "{got:?} / {p:?}");
    }

    #[test]
    fn spread_が開く範囲を決める() {
        const N: usize = 100;
        for i in 0..N {
            let narrow = cone_direction(i, N, 60.0, 0.0);
            assert!((length(narrow) - 1.0).abs() < 1e-4);
            assert!(narrow[1] <= -(30f32.to_radians().cos()) + 1e-4, "上向き 30 度以内 {narrow:?}");
        }
        let sum = (0..N).map(|i| cone_direction(i, N, 360.0, 0.0)[1]).sum::<f32>();
        assert!(sum.abs() < 0.01, "全方位なら上下が釣り合う ({sum})");
        assert_eq!(cone_direction(0, 1, 0.0, 0.0)[1], -1.0, "0 度は真上");
    }

    #[test]
    fn 描く帯の数は玉と星の数() {
        let mut s = HanabiState::default();
        s.launch(FROM.0, FROM.1, &params());
        run(&mut s, RISE_S + DT);
        s.launch(FROM.0, FROM.1, &params());
        let mut out = Vec::new();
        s.collect_sparks(|p| p, 1.0, &mut out);
        assert_eq!(out.len(), 1 + s.stars.len());
        assert!(out.iter().all(|x| x.head.iter().chain(&x.color).all(|v| v.is_finite())));
    }
}
