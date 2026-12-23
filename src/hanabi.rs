//! 花火: 打ち上げ → 開花 → (千輪だけ) 燃え尽きた先でもう一度開く。
//!
//! 位置は「生まれた点 + 初速」 から式で直接求める。 履歴を持たずに少し前の
//! 位置も出せるので、 尾の火の粉 ([`embers`]) も毎フレーム式から起こせる。
//! 絵は 3 層: 星の頭 (短い光の筋)、 火の粉、 広くにじむ光と煙 ([`Glow`])。 どれも
//! murakumo の `Spark` として 1 回の描画命令で出す。 座標は論理 px (左上原点、
//! y は下向き、 z は手前が正)。

mod embers;
mod style;

use murakumo::Spark;

use crate::config::FxParams;
use crate::palette::pick_color;
use crate::rng::Rng;
use embers::{hash, Ember, Lit, Source};
use style::{Style, ROCKET_EMBERS, STYLES};

type Vec3 = [f32; 3];

/// `params.count` 1 つあたりの星の数。 スライダーは 2D 粒子と共用 (1..=50) で、
/// 花火の星としてはそのままだと少なすぎる。
const STARS_PER_COUNT: usize = 18;
const MAX_STARS_PER_SHELL: usize = 480;
/// 同時に生きられる星の数。 超えたら古い方から捨てる。
const MAX_STARS: usize = 4096;
/// 同時に描く火の粉の数の目安。 超えそうなら全体を同じ割合で間引く。
const MAX_EMBERS: f32 = 16_000.0;
/// 同時に残す光と煙の数。 1 つの面積が大きいので少なめにする。
const MAX_GLOWS: usize = 96;

/// 打ち上げの高さと、 その高さを昇りきる時間。 低い時は時間も縮める。
const RISE_PX: f32 = 220.0;
const RISE_S: f32 = 0.55;
/// 開く位置をこれより画面の上端に近づけない。
const TOP_MARGIN_PX: f32 = 90.0;
/// これより低くしか上がれないなら、 昇らせずその場で開く。
const MIN_RISE_PX: f32 = 30.0;

/// 金色 (打ち上げの尾 / 錦冠 / 千輪の親)。 linear。
const GOLD: Vec3 = [1.0, 0.50, 0.13];
const WHITE: Vec3 = [1.0, 0.95, 0.85];
const ROCKET_WIDTH_PX: f32 = 7.0;
const ROCKET_BLUR_S: f32 = 0.05;

/// 芯 (内側の輪) に回す星の割合と、 外側に対する速さ。
const CORE_SHARE: f32 = 0.3;
const CORE_SPEED: f32 = 0.5;
/// 星ごとの速さ / 寿命のばらつき。
const SPEED_JITTER: (f32, f32) = (0.92, 1.06);
const LIFE_JITTER: (f32, f32) = (0.82, 1.12);
/// 星の向きを、 むらなく並べた所からずらす量。 揃いすぎると作り物に見える。
const DIRECTION_JITTER: f32 = 0.10;
/// 隣り合う星の角度をずらす量 (黄金角)。 球面にむらなく散る。
const GOLDEN_ANGLE: f32 = 2.399_963;
/// 火の粉を落とすのをやめる所 (寿命に対する比)。 止まりかけの星が同じ所に落とし
/// 続けて、 塊に見えるのを避ける。
const EMBERS_UNTIL: f32 = 0.8;
/// 色が変わり始める / 変わり終わる所 (寿命に対する比)。
const COLOR_CHANGE: (f32, f32) = (0.42, 0.62);
/// 奥の星の明るさ (手前を 1 として)。 丸い玉に見せるための差。
const FAR_BRIGHTNESS: f32 = 0.45;

/// 千輪で、 1 つの星が開き直す時の子の数・速さ・寿命 (親に対する比)。
const BLOOM_STARS: usize = 16;
const BLOOM_SPEED: f32 = 0.30;
const BLOOM_LIFE: f32 = 1.0;
const BLOOM_HEAD: f32 = 1.3;
const BLOOM_WIDTH_PX: f32 = 7.0;
/// 開き直す花火は星を減らす (子の分だけ増えるので)。
const BLOOM_PARENT_SHARE: f32 = 0.18;
/// 開き直す時の小さな閃光の半径と長さ。
const BLOOM_FLASH_PX: f32 = 34.0;
const BLOOM_FLASH_S: f32 = 0.16;

/// 煙の数と、 開いた輪に対する散らばり。
const SMOKE_PUFFS: usize = 5;
const SMOKE_SPREAD: f32 = 0.45;

/// `opacity_3d` の既定 (1.8) で明るさがちょうど 1 になる割り算。
const OPACITY_UNIT: f32 = 1.8;

/// 昇っている玉。 開いた後も、 こぼした火の粉が消えるまで残す。
struct Shell {
    x: f32,
    y: f32,
    rise_px: f32,
    rise_s: f32,
    age: f32,
    opened: bool,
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

    fn alive(&self) -> bool {
        !self.opened || (self.rise_px > 0.0 && self.age < self.rise_s + ROCKET_EMBERS.life)
    }
}

/// 燃えている星 1 つ。 燃え尽きた後も、 落とした火の粉が消えるまで残す。
#[derive(Clone)]
struct Star {
    origin: Vec3,
    vel: Vec3,
    drag: f32,
    gravity: f32,
    age: f32,
    life: f32,
    blur_s: f32,
    width_px: f32,
    /// 燃え始めと、 色が変わった後の色。
    colors: [Vec3; 2],
    brightness: f32,
    embers: Option<&'static Ember>,
    twinkle: bool,
    blooms_again: bool,
    /// ちらつきと火の粉の乱数の種。
    seed: u32,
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

    fn color(&self) -> Vec3 {
        let u = self.age / self.life;
        mix(self.colors[0], self.colors[1], smoothstep(COLOR_CHANGE.0, COLOR_CHANGE.1, u))
    }

    /// 開いた瞬間に白く光り、 終わり際にすっと消える。
    fn head_glow(&self) -> f32 {
        let u = (self.age / self.life).clamp(0.0, 1.0);
        let flash = 1.0 + 1.6 * (-self.age * 11.0).exp();
        let fade = 1.0 - smoothstep(0.72, 1.0, u);
        // 火は一定には燃えない。 終わり際のちらつきはその強いもの。
        let flicker = hash(self.seed, (self.age * 30.0) as u32);
        let depth = if self.twinkle { 0.25 + 0.75 * smoothstep(0.45, 0.8, u) } else { 0.25 };
        self.brightness * flash * fade * (1.0 - depth * flicker)
    }

    fn burning(&self) -> bool {
        self.age < self.life
    }

    fn alive(&self) -> bool {
        self.age < self.life + self.embers.map_or(0.0, |e| e.life)
    }
}

/// 輪郭の無い広い光。 開いた瞬間の閃光、 周りへのにじみ、 照らされた煙。
struct Glow {
    center: Vec3,
    /// 流れていく速さ (px/s)。
    drift: Vec3,
    age: f32,
    life: f32,
    /// 生まれた時と消える時の半径 (px)。
    radius: (f32, f32),
    color: Vec3,
    peak: f32,
    /// 一番明るくなる所 (寿命に対する比)。
    peak_at: f32,
}

impl Glow {
    fn brightness(&self) -> f32 {
        let u = self.age / self.life;
        let rise = if self.peak_at > 0.0 { smoothstep(0.0, self.peak_at, u) } else { 1.0 };
        let fall = 1.0 - ((u - self.peak_at) / (1.0 - self.peak_at)).clamp(0.0, 1.0);
        self.peak * rise * fall * fall
    }

    fn spark(&self, to_world: impl Fn(Vec3) -> Vec3, world_per_px: f32) -> Spark {
        // すばやく広がってから落ち着く。
        let grow = 1.0 - (1.0 - (self.age / self.life).min(1.0)).powi(3);
        let radius = self.radius.0 + (self.radius.1 - self.radius.0) * grow;
        let at = to_world(add(self.center, scale(self.drift, self.age)));
        Spark::dot(at, radius * world_per_px, self.color, self.brightness())
    }
}

#[derive(Default)]
pub struct HanabiState {
    shells: Vec<Shell>,
    stars: Vec<Star>,
    glows: Vec<Glow>,
    /// 今まで上げた数。 種類と色を順に回すのに使う。
    fired: usize,
    rng: Rng,
}

impl HanabiState {
    /// `(x, y)` から 1 発上げる。 上に余裕が無ければその場で開く。
    pub fn launch(&mut self, x: f32, y: f32, params: &FxParams) {
        let room = (y - TOP_MARGIN_PX).clamp(0.0, RISE_PX);
        let rise_px = if room < MIN_RISE_PX { 0.0 } else { room };
        let mut shell = Shell {
            x,
            y,
            rise_px,
            rise_s: RISE_S * (rise_px / RISE_PX).sqrt(),
            age: 0.0,
            opened: false,
            params: *params,
            style: &STYLES[self.fired % STYLES.len()],
            serial: self.fired,
        };
        self.fired += 1;
        if rise_px > 0.0 {
            self.shells.push(shell);
        } else {
            self.open(&mut shell);
        }
    }

    pub fn tick(&mut self, dt: f32) {
        // 先に星を進める。 このフレームで開いた星を二重に進めないため。
        let mut blooms = Vec::new();
        self.stars.retain_mut(|star| {
            let was_burning = star.burning();
            star.age += dt;
            if was_burning && !star.burning() && star.blooms_again {
                blooms.push(star.clone());
            }
            star.alive()
        });
        self.glows.retain_mut(|glow| {
            glow.age += dt;
            glow.age < glow.life
        });
        for parent in &blooms {
            self.bloom_again(parent);
        }

        let mut shells = std::mem::take(&mut self.shells);
        for shell in &mut shells {
            shell.age += dt;
            if !shell.opened && shell.age >= shell.rise_s {
                self.open(shell);
            }
        }
        shells.retain(Shell::alive);
        self.shells = shells;
    }

    pub fn is_empty(&self) -> bool {
        self.shells.is_empty() && self.stars.is_empty() && self.glows.is_empty()
    }

    pub fn clear(&mut self) {
        self.shells.clear();
        self.stars.clear();
        self.glows.clear();
    }

    /// 今の姿を `out` に積む。 `to_world` は論理 px → world 座標、
    /// `world_per_px` は太さの換算。
    pub fn collect_sparks(&self, to_world: impl Fn(Vec3) -> Vec3, world_per_px: f32, out: &mut Vec<Spark>) {
        let ember_spark = |ember: &Ember, lit: Lit, gain: f32| {
            Spark::dot(to_world(lit.pos), ember.width_px * world_per_px, lit.color, lit.brightness * gain)
        };
        out.extend(self.glows.iter().map(|g| g.spark(&to_world, world_per_px)));

        let expected: f32 = self.stars.iter().filter_map(|s| s.embers).map(Ember::expected).sum();
        let density = (MAX_EMBERS / expected.max(1.0)).min(1.0);
        for s in &self.stars {
            let Some(ember) = s.embers else { continue };
            let src = Source { seed: s.seed, age: s.age, burn_s: s.life * EMBERS_UNTIL, color: mix(s.colors[0], GOLD, 0.7) };
            ember.for_each(&src, density, |t| s.pos(t), |lit| out.push(ember_spark(ember, lit, s.brightness)));
        }
        for s in &self.shells {
            let gain = opacity(&s.params);
            let src = Source { seed: s.serial as u32, age: s.age, burn_s: s.rise_s, color: GOLD };
            ROCKET_EMBERS.for_each(&src, 1.0, |t| s.pos(t), |lit| out.push(ember_spark(&ROCKET_EMBERS, lit, gain)));
            if !s.opened {
                let at = |back: f32| to_world(s.pos(s.age - back));
                let points = [at(0.0), at(ROCKET_BLUR_S * 0.5), at(ROCKET_BLUR_S)];
                out.push(Spark::streak(points, ROCKET_WIDTH_PX * world_per_px, WHITE, GOLD, gain));
            }
        }
        // 頭は一番上に重ねる。
        out.extend(self.stars.iter().filter(|s| s.burning()).map(|s| {
            let at = |back: f32| to_world(s.pos(s.age - back));
            let color = s.color();
            Spark::streak(
                [at(0.0), at(s.blur_s * 0.5), at(s.blur_s)],
                s.width_px * world_per_px,
                color,
                color,
                s.head_glow(),
            )
        }));
    }

    /// 頂点で開く。 フレームの端数 (もう開いてから過ぎた時間) も進めておく。
    fn open(&mut self, shell: &mut Shell) {
        shell.opened = true;
        let late = shell.age - shell.rise_s;
        let (p, style) = (&shell.params, shell.style);
        let center = shell.pos(shell.rise_s);
        let gain = opacity(p);
        let mut count = (p.count.max(1) as usize * STARS_PER_COUNT).min(MAX_STARS_PER_SHELL);
        if style.blooms_again {
            count = ((count as f32 * BLOOM_PARENT_SHARE) as usize).max(1);
        }
        // 1 発の中は外と芯の 2 色。 星ごとに変えると濁って花火に見えない。
        let hue = self.rng.unit();
        let pick = |i: usize, t: f32| vivid(linear(pick_color(p.palette, i, t, 0)));
        let (outer, inner) = if style.gold {
            (GOLD, GOLD)
        } else {
            (pick(shell.serial, hue), pick(shell.serial + 2, hue + 0.45))
        };
        let life = p.lifetime * style.life;
        // 開ききった輪の半径。
        let reach = p.speed * style.speed / style.drag;
        self.light_up(center, reach, life, outer, gain, late);

        let core = if style.has_core { (count as f32 * CORE_SHARE) as usize } else { 0 };
        for (n, speed, colors) in [(count - core, 1.0, [outer, inner]), (core, CORE_SPEED, [inner, outer])] {
            let turn = self.rng.unit() * std::f32::consts::TAU;
            for i in 0..n {
                let dir = self.jittered(cone_direction(i, n, p.spread, turn));
                let v = p.speed * style.speed * speed * self.rng.range(SPEED_JITTER.0, SPEED_JITTER.1);
                // z は手前が正。 奥の星ほど暗い。
                let near = FAR_BRIGHTNESS + (1.0 - FAR_BRIGHTNESS) * (dir[2] + 1.0) * 0.5;
                self.stars.push(Star {
                    origin: center,
                    vel: scale(dir, v),
                    drag: style.drag,
                    gravity: p.gravity * style.gravity,
                    age: late,
                    life: life * self.rng.range(LIFE_JITTER.0, LIFE_JITTER.1),
                    blur_s: style.blur_s,
                    width_px: style.width_px,
                    colors: if style.changes_color { colors } else { [colors[0]; 2] },
                    brightness: gain * style.head * near,
                    embers: style.embers.as_ref(),
                    twinkle: style.twinkle,
                    blooms_again: style.blooms_again,
                    seed: self.rng.next(),
                });
            }
        }
        self.enforce_caps();
    }

    /// 閃光と、 周りへのにじみと、 照らされた煙。
    fn light_up(&mut self, center: Vec3, reach: f32, life: f32, color: Vec3, gain: f32, late: f32) {
        let glow = Glow {
            center,
            drift: [0.0; 3],
            age: late,
            life: 0.22,
            radius: (reach * 0.4, reach * 1.0),
            color: mix(WHITE, color, 0.35),
            peak: 0.7 * gain,
            peak_at: 0.0,
        };
        let halo = Glow { life, radius: (reach * 1.2, reach * 2.6), color, peak: 0.055 * gain, peak_at: 0.08, ..glow };
        self.glows.extend([glow, halo]);
        for _ in 0..SMOKE_PUFFS {
            let at = [self.rng.unit() - 0.5, self.rng.unit() - 0.5, self.rng.unit() - 0.5];
            self.glows.push(Glow {
                center: add(center, scale(at, 2.0 * reach * SMOKE_SPREAD)),
                drift: [self.rng.range(6.0, 16.0), self.rng.range(-4.0, 6.0), 0.0],
                age: late,
                life: life * self.rng.range(1.3, 1.8),
                radius: (reach * 0.5, reach * self.rng.range(1.1, 1.6)),
                color: mix(WHITE, color, 0.5),
                peak: 0.010 * gain,
                peak_at: 0.3,
            });
        }
    }

    /// 燃え尽きた星の所で小さく開き直す。
    fn bloom_again(&mut self, parent: &Star) {
        let center = parent.pos(parent.life);
        let speed = length(parent.vel) * BLOOM_SPEED;
        let turn = self.rng.unit() * std::f32::consts::TAU;
        let color = BLOOM_COLORS[self.rng.next() as usize % BLOOM_COLORS.len()];
        self.glows.push(Glow {
            center,
            drift: [0.0; 3],
            age: parent.age - parent.life,
            life: BLOOM_FLASH_S,
            radius: (BLOOM_FLASH_PX * 0.5, BLOOM_FLASH_PX),
            color: mix(WHITE, color, 0.4),
            peak: 0.8 * parent.brightness / parent_head(),
            peak_at: 0.0,
        });
        for i in 0..BLOOM_STARS {
            let dir = self.jittered(cone_direction(i, BLOOM_STARS, 360.0, turn));
            self.stars.push(Star {
                origin: center,
                vel: scale(dir, speed * self.rng.range(SPEED_JITTER.0, SPEED_JITTER.1)),
                age: parent.age - parent.life,
                life: parent.life * BLOOM_LIFE * self.rng.range(LIFE_JITTER.0, LIFE_JITTER.1),
                width_px: BLOOM_WIDTH_PX,
                colors: [color; 2],
                brightness: parent.brightness * BLOOM_HEAD / parent_head(),
                embers: None,
                twinkle: true,
                blooms_again: false,
                seed: self.rng.next(),
                ..parent.clone()
            });
        }
        self.enforce_caps();
    }

    /// 向きを少しだけずらす。
    fn jittered(&mut self, dir: Vec3) -> Vec3 {
        let noise = [self.rng.unit() - 0.5, self.rng.unit() - 0.5, self.rng.unit() - 0.5];
        let v = add(dir, scale(noise, 2.0 * DIRECTION_JITTER));
        scale(v, 1.0 / length(v))
    }

    fn enforce_caps(&mut self) {
        let over = self.stars.len().saturating_sub(MAX_STARS);
        self.stars.drain(..over);
        let over = self.glows.len().saturating_sub(MAX_GLOWS);
        self.glows.drain(..over);
    }
}

/// 千輪の小さな花の色。 linear。
const BLOOM_COLORS: [Vec3; 5] =
    [[1.0, 0.10, 0.06], [0.12, 1.0, 0.18], [0.10, 0.28, 1.0], [1.0, 0.55, 0.08], [0.85, 0.12, 1.0]];

/// 開き直す親の頭の明るさ (子の明るさを親の倍率から戻すのに使う)。
fn parent_head() -> f32 {
    STYLES.iter().find(|s| s.blooms_again).map_or(1.0, |s| s.head)
}

fn opacity(params: &FxParams) -> f32 {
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

/// 淡い色を、 炎色反応らしい濃さにする。 灰色は灰色のまま。
fn vivid(c: Vec3) -> Vec3 {
    const SATURATION: f32 = 1.7;
    let gray = (c[0] + c[1] + c[2]) / 3.0;
    let boosted = c.map(|v| (gray + (v - gray) * SATURATION).max(0.0));
    scale(boosted, 1.0 / boosted.iter().copied().fold(1e-3, f32::max))
}

fn add(a: Vec3, b: Vec3) -> Vec3 {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}

fn scale(v: Vec3, k: f32) -> Vec3 {
    v.map(|c| c * k)
}

fn mix(a: Vec3, b: Vec3, t: f32) -> Vec3 {
    add(scale(a, 1.0 - t), scale(b, t))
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
        assert!(s.shells[0].opened, "こぼした火の粉が消えるまでは残る");
        assert_eq!(s.stars.len(), 12 * STARS_PER_COUNT);
        assert!(!s.glows.is_empty(), "閃光とにじみ");
        assert_eq!(s.stars[0].origin, [FROM.0, FROM.1 - RISE_PX, 0.0], "頂点で開く");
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
            run(&mut s, 6.0);
            assert!(s.is_empty(), "STYLES[{i}] が残った");
        }
    }

    #[test]
    fn 千輪は燃え尽きた所でもう一度だけ開く() {
        let i = STYLES.iter().position(|s| s.blooms_again).expect("千輪");
        let mut s = next_style(i);
        s.launch(FROM.0, FROM.1, &params());
        run(&mut s, RISE_S + DT);
        let unopened = |s: &HanabiState| s.stars.iter().filter(|x| x.blooms_again && x.burning()).count();
        let parents = unopened(&s);
        assert!(parents > 0);
        let mut children = 0;
        for _ in 0..360 {
            let before = unopened(&s);
            s.tick(DT);
            children += (before - unopened(&s)) * BLOOM_STARS;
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
        assert!(s.glows.len() <= MAX_GLOWS);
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
            blur_s: 0.0,
            width_px: 1.0,
            colors: [WHITE; 2],
            brightness: 1.0,
            embers: None,
            twinkle: false,
            seed: 0,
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
    fn 描く粒は有限の値で_数に上限がある() {
        let mut s = HanabiState::default();
        for i in 0..60 {
            s.launch(FROM.0, if i % 2 == 0 { FROM.1 } else { 0.0 }, &FxParams { count: 50, ..params() });
        }
        let mut out = Vec::new();
        for frame in 0..90 {
            s.tick(DT);
            if frame % 15 != 0 {
                continue;
            }
            out.clear();
            s.collect_sparks(|p| p, 1.0, &mut out);
            // 上限は目安 (粒の数は乱数で決まる) なので余裕を見る。
            let rockets = s.shells.len() * (ROCKET_EMBERS.rate * ROCKET_EMBERS.life) as usize;
            let limit = MAX_EMBERS as usize * 5 / 4 + MAX_STARS + MAX_GLOWS + rockets;
            assert!(out.len() <= limit, "{} > {limit}", out.len());
            assert!(out.iter().all(|x| x.head.iter().chain(&x.color).chain([&x.width]).all(|v| v.is_finite() && v.abs() < 1e5)));
            assert!(out.iter().all(|x| x.color[3] >= 0.0), "明るさは負にならない");
        }
    }

    #[test]
    fn 星は途中で色が変わる() {
        let mut s = next_style(0);
        s.launch(FROM.0, 0.0, &params());
        let mut star = s.stars[0].clone();
        assert!(STYLES[0].changes_color && star.colors[0] != star.colors[1]);
        star.age = star.life * COLOR_CHANGE.0;
        assert_eq!(star.color(), star.colors[0]);
        star.age = star.life * COLOR_CHANGE.1;
        assert_eq!(star.color(), star.colors[1]);
    }

    #[test]
    fn 濃くしても灰色は灰色のまま() {
        let [r, g, b] = vivid([0.4, 0.4, 0.4]);
        assert!((r - g).abs() < 1e-5 && (g - b).abs() < 1e-5);
        let c = vivid([0.9, 0.5, 0.5]);
        assert!(c[0] > 0.99 && c[1] < 0.5, "赤が濃くなる {c:?}");
    }
}
