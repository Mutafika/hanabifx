//! 花火: 打ち上げ → 開花 → (千輪だけ) 燃え尽きた先でもう一度開く。
//!
//! ここが持つのは燃えている星だけ。 星がこぼす火の粉と、 光のにじみ・白飛びは
//! murakumo の `EmberPass` / `GlowPass` が GPU で作るので、 星ごとの光り方と
//! 火の粉の性格を [`Emitter`] として渡す。 座標は論理 px (左上原点、 y は下向き、
//! z は手前が正)。

mod style;

use murakumo::Emitter;

use crate::config::{FxPalette, FxParams};
use crate::palette::pick_color;
use crate::rng::Rng;
use style::{Ember, Style, COMBOS, FLORET, FLORETS, GOLD, IGNITION, ROCKET_EMBER, STYLES};

type Vec3 = [f32; 3];

/// `params.count` 1 つあたりの星の数。 スライダーは 2D 粒子と共用 (1..=50) で、
/// 花火の星としてはそのままだと少なすぎる。
const STARS_PER_COUNT: f32 = 18.0;
const MAX_STARS_PER_SHELL: usize = 480;
/// 同時に生きられる星の数。 超えたら古い方から捨てる。
const MAX_STARS: usize = 4096;

/// 打ち上げの高さと、 その高さを昇りきる時間。 低い時は時間も縮める。
const RISE_PX: f32 = 220.0;
const RISE_S: f32 = 0.6;
/// 開く位置をこれより画面の上端に近づけない。
const TOP_MARGIN_PX: f32 = 90.0;
/// これより低くしか上がれないなら、 昇らせずその場で開く。
const MIN_RISE_PX: f32 = 30.0;
const ROCKET_WIDTH_PX: f32 = 1.8;
const ROCKET_HEAD: f32 = 5.0;

/// 芯 (内側の輪) に回す星の割合と、 外側に対する速さ。
const CORE_SHARE: f32 = 0.3;
const CORE_SPEED: f32 = 0.5;
/// 星ごとの速さ / 寿命 / 明るさのばらつき。
const SPEED_JITTER: (f32, f32) = (0.90, 1.05);
const LIFE_JITTER: (f32, f32) = (0.72, 1.12);
const HEAD_JITTER: (f32, f32) = (0.55, 1.35);
/// 星の向きを、 むらなく並べた所からずらす量。 揃いすぎると作り物に見える。
const DIRECTION_JITTER: f32 = 0.10;
/// 隣り合う星の角度をずらす量 (黄金角)。 球面にむらなく散る。
const GOLDEN_ANGLE: f32 = 2.399_963;

/// 動きのぶれとして引く長さ (秒)。 およそ 1 フレーム強。
const BLUR_S: f32 = 0.022;
/// 火の粉が星の勢いを引き継ぐ割合。
const INHERIT: f32 = 0.22;
/// 開いた直後の白い炎から、 星の色が出きるまでの時間 (秒)。
const IGNITION_S: f32 = 0.16;
/// 開いた瞬間の閃光の強さ (普段の何倍ぶん足すか) と、 消える速さ (1/s)。
const FLASH: f32 = 3.0;
const FLASH_DECAY: f32 = 16.0;
/// 色が変わり始める所 (その花火の標準の寿命に対する比) と、 星ごとのばらつき。 良い玉ほど
/// 一斉に変わる。 ばらつかせすぎると 2 色が混ざって紙吹雪に見える。
const CHANGE_AT: f32 = 0.42;
const CHANGE_JITTER: (f32, f32) = (0.96, 1.05);
/// 変わりきるまでの時間 (秒) と、 その間に暗くなる深さ。
const CHANGE_S: f32 = 0.10;
const CHANGE_DIP: f32 = 0.6;
/// 燃え尽きる頃の星の太さ (はじめを 1 として)。 燃えて小さくなる。
const BURNT_WIDTH: f32 = 0.6;
/// 燃え尽きる頃の光の筋の長さ (はじめを 1 として)。 遅くなった星も点に見えないように。
const LATE_STREAK: f32 = 3.0;
/// 頭が消え始める所 (寿命に対する比)。
const FADE_FROM: f32 = 0.75;
/// 頭のちらつきの速さ (1/s)。
const FLICKER_HZ: f32 = 34.0;

/// `opacity_3d` の既定 (1.8) で明るさがちょうど 1 になる割り算。
const OPACITY_UNIT: f32 = 1.8;

/// 光の見せ方。 上げた時の設定を、 その花火が消えるまで持っていく。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Look {
    /// 明るさの倍率。
    gain: f32,
    /// 光の周りのにじみ (1 = 既定)。
    pub glow: f32,
    /// 強い光が白く飛ぶ度合い (0..=1)。
    pub white: f32,
}

impl Look {
    fn of(params: &FxParams) -> Self {
        Self { gain: params.opacity_3d / OPACITY_UNIT, glow: params.glow_3d, white: params.white_3d }
    }
}

/// 論理 px から world への換算。
#[derive(Clone, Copy)]
pub struct ToWorld {
    /// world の原点に来る点 (画面の中央)。
    pub center: (f32, f32),
    pub per_px: f32,
}

impl ToWorld {
    pub fn point(&self, [x, y, z]: Vec3) -> Vec3 {
        self.vector([x - self.center.0, y - self.center.1, z])
    }

    /// 向きと長さだけの量。 world は y が上向き。
    pub fn vector(&self, [x, y, z]: Vec3) -> Vec3 {
        scale([x, -y, z], self.per_px)
    }
}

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
    fn alive(&self) -> bool {
        !self.opened || (self.rise_px > 0.0 && self.age < self.rise_s + ROCKET_EMBER.life)
    }

    /// 開く所。
    fn apex(&self) -> Vec3 {
        [self.x, self.y - self.rise_px, 0.0]
    }

    /// 頂点で速さが 0 になるよう減速しながら昇る光。
    fn emitter(&self, to: &ToWorld) -> Emitter {
        let gain = Look::of(&self.params).gain;
        let up = 2.0 * self.rise_px / self.rise_s;
        Emitter {
            origin: to.point([self.x, self.y, 0.0]),
            drag: 0.0,
            velocity: to.vector([0.0, -up, 0.0]),
            gravity: to.vector([0.0, up / self.rise_s, 0.0]),
            age: self.age,
            burn_s: self.rise_s,
            shed_s: self.rise_s,
            head_color: scale(IGNITION, ROCKET_HEAD * gain),
            head_width: ROCKET_WIDTH_PX * to.per_px,
            seed: self.serial as u32,
            ..shedding(&ROCKET_EMBER, GOLD, gain, to)
        }
    }
}

/// 燃えている星 1 つ。 燃え尽きた後も、 こぼした火の粉が消えるまで残す。
#[derive(Clone)]
struct Star {
    origin: Vec3,
    vel: Vec3,
    drag: f32,
    gravity: f32,
    age: f32,
    life: f32,
    width_px: f32,
    /// 前半と後半の色と、 変わり始める時刻 (秒)。
    colors: [Vec3; 2],
    change_at: f32,
    /// 頭の明るさ (`look` の倍率を掛けた後)。
    head: f32,
    look: Look,
    /// 頭が引く光の筋の長さ (秒)。
    streak_s: f32,
    ember: &'static Ember,
    /// 火の粉をこぼし続ける長さ (秒)。
    shed_s: f32,
    twinkle: bool,
    blooms_again: bool,
    /// ちらつきと火の粉の乱数の種。
    seed: u32,
}

impl Star {
    /// 空気抵抗と重力を受けた `age` 秒後の位置 (`dv/dt = g - k v` の解)。
    /// murakumo の ember.wgsl が描く位置と同じ式。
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

    /// どこまで燃えたか (0..=1)。
    fn burnt(&self) -> f32 {
        (self.age / self.life).clamp(0.0, 1.0)
    }

    /// 今の星の色と、 色変わりの進み (0..1)。
    fn color(&self) -> (Vec3, f32) {
        let t = smoothstep(self.change_at, self.change_at + CHANGE_S, self.age);
        (mix(self.colors[0], self.colors[1], t), t)
    }

    /// 頭の光。 白く着火してから色が出て、 途中で変わり、 終わり際に消える。
    /// 着火の白さと閃光は `look.white` に比例し、 0 なら最初から星の色で開く。
    fn head_light(&self) -> Vec3 {
        let u = self.burnt();
        let (color, changed) = self.color();
        // 次の薬に火が移る間、 いったん暗くなる。
        let dip = if self.colors[0] == self.colors[1] { 0.0 } else { CHANGE_DIP * 4.0 * changed * (1.0 - changed) };
        let unlit = 1.0 - smoothstep(0.0, IGNITION_S, self.age);
        let color = mix(color, IGNITION, self.look.white * unlit);
        let flash = 1.0 + self.look.white * FLASH * (-self.age * FLASH_DECAY).exp();
        let fade = 1.0 - smoothstep(FADE_FROM, 1.0, u);
        // 火は一定には燃えない。 終わり際のちらつきはその強いもの。
        let depth = if self.twinkle { 0.3 + 0.7 * smoothstep(0.5, 0.8, u) } else { 0.3 };
        let flicker = 1.0 - depth * hash(self.seed, (self.age * FLICKER_HZ) as u32);
        scale(color, self.head * flash * fade * flicker * (1.0 - dip))
    }

    fn emitter(&self, to: &ToWorld) -> Emitter {
        let toward = |end: f32| 1.0 + (end - 1.0) * self.burnt();
        Emitter {
            origin: to.point(self.origin),
            drag: self.drag,
            velocity: to.vector(self.vel),
            gravity: to.vector([0.0, self.gravity, 0.0]),
            age: self.age,
            burn_s: self.life,
            shed_s: self.shed_s,
            head_color: self.head_light(),
            head_width: self.width_px * toward(BURNT_WIDTH) * to.per_px,
            core: 1.0,
            streak_s: self.streak_s * toward(LATE_STREAK),
            seed: self.seed,
            ..shedding(self.ember, self.color().0, self.look.gain, to)
        }
    }

    fn burning(&self) -> bool {
        self.age < self.life
    }

    fn alive(&self) -> bool {
        self.age < self.life.max(self.shed_s + self.ember.life)
    }
}

/// `Emitter` のうち、 火の粉の性格の部分。 `color` はこぼす星の色。
fn shedding(ember: &Ember, color: Vec3, gain: f32, to: &ToWorld) -> Emitter {
    Emitter {
        ember_color: scale(if ember.tinted { color } else { GOLD }, ember.brightness * gain),
        hold: if ember.tinted { 1.0 } else { 0.0 },
        ember_width: ember.width_px * to.per_px,
        rate: ember.rate,
        life: ember.life,
        inherit: INHERIT,
        fall: ember.fall * to.per_px,
        scatter: ember.scatter * to.per_px,
        turbulence: ember.sway * to.per_px,
        glitter: ember.glitter,
        blur_s: BLUR_S,
        ..Emitter::default()
    }
}

#[derive(Default)]
pub struct HanabiState {
    shells: Vec<Shell>,
    stars: Vec<Star>,
    /// 今まで上げた数。 種類と配色を順に回すのに使う。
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
        self.shells.is_empty() && self.stars.is_empty()
    }

    pub fn clear(&mut self) {
        self.shells.clear();
        self.stars.clear();
    }

    /// 画面全体の光の見せ方 (何も無ければ `None`)。 現像は 1 枚まとめて行うので、
    /// 設定の違う花火が同時に上がっている間は、 玉と星の数で均す。
    pub fn look(&self) -> Option<Look> {
        let looks = self.shells.iter().map(|s| Look::of(&s.params)).chain(self.stars.iter().map(|s| s.look));
        let (sum, n) = looks.fold(([0.0; 3], 0), |([a, b, c], n), l| ([a + l.gain, b + l.glow, c + l.white], n + 1));
        let [gain, glow, white] = scale(sum, 1.0 / n.max(1) as f32);
        (n > 0).then_some(Look { gain, glow, white })
    }

    /// 今燃えている物を `out` に積む。
    pub fn collect(&self, to: &ToWorld, out: &mut Vec<Emitter>) {
        // その場で開いた玉は昇っていないので、 尾も無い。
        out.extend(self.shells.iter().filter(|s| s.rise_px > 0.0).map(|s| s.emitter(to)));
        out.extend(self.stars.iter().map(|s| s.emitter(to)));
    }

    /// 頂点で開く。 フレームの端数 (もう開いてから過ぎた時間) も進めておく。
    fn open(&mut self, shell: &mut Shell) {
        shell.opened = true;
        let late = shell.age - shell.rise_s;
        let (p, style) = (&shell.params, shell.style);
        let look = Look::of(p);
        let count = ((p.count.max(1) as f32 * STARS_PER_COUNT * style.stars) as usize).clamp(1, MAX_STARS_PER_SHELL);
        let [early, late_color, inner] = if style.gold { [GOLD; 3] } else { self.colors(p.palette, shell.serial) };

        let core = if style.has_core { (count as f32 * CORE_SHARE) as usize } else { 0 };
        for (n, speed, colors) in [(count - core, 1.0, [early, late_color]), (core, CORE_SPEED, [inner; 2])] {
            let turn = self.rng.unit() * std::f32::consts::TAU;
            for i in 0..n {
                let dir = self.jittered(cone_direction(i, n, p.spread, turn));
                let v = p.speed * style.speed * speed * self.rng.range(SPEED_JITTER.0, SPEED_JITTER.1);
                let life = p.lifetime * style.life * self.rng.range(LIFE_JITTER.0, LIFE_JITTER.1);
                self.stars.push(Star {
                    origin: shell.apex(),
                    vel: scale(dir, v),
                    drag: style.drag,
                    gravity: p.gravity * style.gravity,
                    age: late,
                    life,
                    width_px: style.width_px,
                    colors,
                    change_at: p.lifetime * style.life * CHANGE_AT * self.rng.range(CHANGE_JITTER.0, CHANGE_JITTER.1),
                    head: look.gain * style.head * self.rng.range(HEAD_JITTER.0, HEAD_JITTER.1),
                    look,
                    streak_s: style.streak_s,
                    ember: &style.ember,
                    shed_s: life * style.shed_until,
                    twinkle: style.twinkle,
                    blooms_again: style.blooms_again,
                    seed: self.rng.next(),
                });
            }
        }
        self.enforce_cap();
    }

    /// 1 発の配色 (外側の前半、 外側の後半、 芯)。 星ごとに変えると濁るので、
    /// 1 発の中は 2〜3 色に絞る。
    fn colors(&mut self, palette: FxPalette, serial: usize) -> [Vec3; 3] {
        if palette == FxPalette::Default {
            return COMBOS[self.rng.next() as usize % COMBOS.len()];
        }
        let hue = self.rng.unit();
        [0, 1, 2].map(|i| vivid(linear(pick_color(palette, serial + i, hue + 0.4 * i as f32, 0))))
    }

    /// 燃え尽きた星の所で小さく開き直す。
    fn bloom_again(&mut self, parent: &Star) {
        let origin = parent.pos(parent.life);
        let speed = length(parent.vel) * FLORET.speed;
        let turn = self.rng.unit() * std::f32::consts::TAU;
        let color = FLORETS[self.rng.next() as usize % FLORETS.len()];
        for i in 0..FLORET.stars {
            let dir = self.jittered(cone_direction(i, FLORET.stars, 360.0, turn));
            let life = parent.life * FLORET.life * self.rng.range(LIFE_JITTER.0, LIFE_JITTER.1);
            self.stars.push(Star {
                origin,
                vel: scale(dir, speed * self.rng.range(SPEED_JITTER.0, SPEED_JITTER.1)),
                drag: FLORET.drag,
                gravity: parent.gravity,
                age: parent.age - parent.life,
                life,
                width_px: FLORET.width_px,
                colors: [color; 2],
                change_at: 0.0,
                head: parent.look.gain * FLORET.head * self.rng.range(HEAD_JITTER.0, HEAD_JITTER.1),
                look: parent.look,
                streak_s: FLORET.streak_s,
                ember: &FLORET.ember,
                shed_s: life * FLORET.shed_until,
                twinkle: true,
                blooms_again: false,
                seed: self.rng.next(),
            });
        }
        self.enforce_cap();
    }

    /// 向きを少しだけずらす。
    fn jittered(&mut self, dir: Vec3) -> Vec3 {
        let noise = [self.rng.unit() - 0.5, self.rng.unit() - 0.5, self.rng.unit() - 0.5];
        let v = add(dir, scale(noise, 2.0 * DIRECTION_JITTER));
        scale(v, 1.0 / length(v))
    }

    fn enforce_cap(&mut self) {
        let over = self.stars.len().saturating_sub(MAX_STARS);
        self.stars.drain(..over);
    }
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

/// 2 つの数から決まる 0..1 の乱数 (同じ組なら毎回同じ)。
fn hash(a: u32, b: u32) -> f32 {
    let mut h = a.wrapping_mul(0x9E37_79B1) ^ b.wrapping_mul(0x85EB_CA77);
    h = (h ^ (h >> 15)).wrapping_mul(0x2C1B_3C6D);
    h = (h ^ (h >> 12)).wrapping_mul(0x297A_2D39);
    ((h ^ (h >> 15)) >> 8) as f32 / (1 << 24) as f32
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
        s.tick(RISE_S * 0.5 + DT);
        assert!(s.shells[0].opened, "こぼした火の粉が消えるまでは残る");
        assert_eq!(s.stars.len(), (12.0 * STARS_PER_COUNT * STYLES[0].stars) as usize);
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
            children += (before - unopened(&s)) * FLORET.stars;
        }
        assert_eq!(children, parents * FLORET.stars);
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
    fn 光の見せ方は上げた時の設定で_混ざれば均す() {
        let mut s = HanabiState::default();
        assert_eq!(s.look(), None);
        // 上端なので、 どちらもその場で開いて同じ数の星になる。
        let calm = FxParams { glow_3d: 0.0, white_3d: 0.0, ..params() };
        let bright = FxParams { glow_3d: 2.0, white_3d: 1.0, ..params() };
        s.launch(0.0, 0.0, &calm);
        let look = s.look().expect("燃えている");
        assert_eq!((look.glow, look.white), (0.0, 0.0));
        s.fired = 0;
        s.launch(0.0, 0.0, &bright);
        let look = s.look().expect("燃えている");
        assert!((look.glow - 1.0).abs() < 1e-3 && (look.white - 0.5).abs() < 1e-3, "{look:?}");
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
            width_px: 1.0,
            colors: [GOLD; 2],
            change_at: 0.0,
            head: 1.0,
            streak_s: 0.0,
            look: Look::of(&FxParams::default()),
            ember: &ROCKET_EMBER,
            shed_s: 1.0,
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
    fn 昇る光は頂点で止まり_そこで開く() {
        let mut s = HanabiState::default();
        s.launch(FROM.0, FROM.1, &params());
        let to = ToWorld { center: (0.0, 0.0), per_px: 1.0 };
        let e = s.shells[0].emitter(&to);
        // 抵抗なしの等加速度: 着いた高さが頂点、 速さが 0。 world は y が上向き。
        let t = e.burn_s;
        let y = e.origin[1] + e.velocity[1] * t + 0.5 * e.gravity[1] * t * t;
        assert!((y - -s.shells[0].apex()[1]).abs() < 0.1, "{y}");
        assert!((e.velocity[1] + e.gravity[1] * t).abs() < 0.1, "頂点で止まる");
    }

    #[test]
    fn 渡す値は連打しても有限() {
        let mut s = HanabiState::default();
        for i in 0..60 {
            s.launch(FROM.0, if i % 2 == 0 { FROM.1 } else { 0.0 }, &FxParams { count: 50, ..params() });
        }
        let to = ToWorld { center: (640.0, 400.0), per_px: 1.0 / 30.0 };
        let mut out = Vec::new();
        for _ in 0..90 {
            s.tick(DT);
            out.clear();
            s.collect(&to, &mut out);
            for e in &out {
                let v = e.origin.iter().chain(&e.velocity).chain(&e.gravity).chain(&e.head_color);
                assert!(v.chain([&e.age, &e.burn_s, &e.shed_s]).all(|v| v.is_finite()), "{e:?}");
                assert!(e.head_color.iter().all(|c| *c >= 0.0), "光は負にならない");
            }
        }
    }

    #[test]
    fn 星は白く着火してから色が出て_途中で変わる() {
        const COLORS: [Vec3; 2] = [[1.0, 0.0, 0.0], [0.0, 0.0, 1.0]];
        let light = |white_3d: f32, age: f32| {
            let mut s = next_style(0);
            s.launch(FROM.0, 0.0, &FxParams { white_3d, ..params() });
            Star { head: 1.0, life: 1.0, colors: COLORS, change_at: 0.4, age, ..s.stars[0].clone() }.head_light()
        };
        let peak = |c: Vec3| c.iter().copied().fold(1e-6, f32::max);
        // 明るさは揺れるので、 一番強い成分を 1 に揃えて色だけを見る。
        let tint = |age: f32| scale(light(1.0, age), 1.0 / peak(light(1.0, age)));
        assert!(tint(0.0)[1] > 0.8, "着火は白");
        let plain = light(0.0, 0.0);
        assert!(plain[0] > 0.0 && plain[1..] == [0.0, 0.0], "White 0 なら最初から星の色 {plain:?}");
        assert!(peak(light(1.0, 0.0)) > 3.0 * peak(plain), "閃光も White に比例する");
        let near = |a: Vec3, b: Vec3| length(add(a, scale(b, -1.0))) < 1e-4;
        assert!(near(tint(0.3), [1.0, 0.0, 0.0]), "前半の色");
        assert!(near(tint(0.65), [0.0, 0.0, 1.0]), "後半の色");
    }

    #[test]
    fn 色は寿命がばらついてもほぼ一斉に変わる() {
        let mut s = next_style(0);
        s.launch(FROM.0, 0.0, &params());
        let range = |f: fn(&Star) -> f32| {
            let v: Vec<f32> = s.stars.iter().map(f).collect();
            (v.iter().copied().fold(f32::MAX, f32::min), v.iter().copied().fold(0.0, f32::max))
        };
        let (change, life) = (range(|x| x.change_at), range(|x| x.life));
        assert!(change.1 / change.0 < 1.12, "変わる時刻 {change:?}");
        assert!(life.1 / life.0 > 1.3, "燃え尽きる時刻はばらつく {life:?}");
        assert!(change.1 + CHANGE_S < life.0, "どの星も変わりきってから燃え尽きる");
    }

    #[test]
    fn 牡丹の火の粉は星の色_菊の火の粉は金色() {
        let to = ToWorld { center: (0.0, 0.0), per_px: 1.0 };
        let blue = [0.0, 0.0, 1.0];
        let ember = |style: usize| {
            let mut s = next_style(style);
            s.launch(FROM.0, 0.0, &params());
            Star { colors: [blue; 2], ..s.stars[0].clone() }.emitter(&to)
        };
        let (kiku, botan) = (ember(0), ember(1));
        assert!(kiku.ember_color[0] > kiku.ember_color[2] && kiku.hold == 0.0, "{kiku:?}");
        assert!(botan.ember_color[0] == 0.0 && botan.ember_color[2] > 0.0 && botan.hold == 1.0, "{botan:?}");
        assert!(botan.streak_s > kiku.streak_s, "牡丹は光の筋で見せる");
    }

    #[test]
    fn 濃くしても灰色は灰色のまま() {
        let [r, g, b] = vivid([0.4, 0.4, 0.4]);
        assert!((r - g).abs() < 1e-5 && (g - b).abs() < 1e-5);
        let c = vivid([0.9, 0.5, 0.5]);
        assert!(c[0] > 0.99 && c[1] < 0.5, "赤が濃くなる {c:?}");
    }

    #[test]
    fn 乱数は_0_以上_1_未満で偏らない() {
        let v: Vec<f32> = (0..4000).map(|i| hash(i, i / 7)).collect();
        assert!(v.iter().all(|x| (0.0..1.0).contains(x)));
        let mean = v.iter().sum::<f32>() / v.len() as f32;
        assert!((mean - 0.5).abs() < 0.03, "{mean}");
    }
}
