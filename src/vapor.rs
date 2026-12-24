//! 煙と雲: 押した所から煙がもくもくと昇る。 押した所に雲が 1 つ湧く。
//!
//! 塊をつないで 1 つの体に見せるのは murakumo の `VaporPass` がやる。 ここは塊 1 つずつの
//! 動きと大きさを決める。 座標は論理 px。

use murakumo::{Lobe, Vapor, MAX_LOBES};

use crate::config::FxParams;
use crate::look::{zoom, OPACITY_UNIT};
use crate::material::FxMaterial;
use crate::math::{mix, scale, smoothstep, ToWorld, Vec3, Zoom};
use crate::palette::ink;
use crate::rng::Rng;

/// 同時に描く数。 超えたら古い方から消す。
const MAX_VAPORS: usize = 8;
/// 色 (linear): 日の当たる所と影。 パレットの色はこの割合で混ぜる。
const SMOKE: [Vec3; 2] = [[0.72, 0.72, 0.74], [0.050, 0.052, 0.062]];
const CLOUD: [Vec3; 2] = [[1.0, 1.0, 1.0], [0.27, 0.33, 0.44]];
const TINT: f32 = 0.75;

/// 煙: 塊を出し続ける長さ (寿命に対する比)、 出たてと広がった後の半径 (px)、 広がる速さ (1/s)。
const EMIT: f32 = 0.55;
const PUFF_PX: (f32, f32) = (17.0, 62.0);
const PUFF_GROW: f32 = 1.2;
/// `speed` のうち出た時の速さになる割合と、 `gravity` の効き。
const RISE: f32 = 0.55;
const LIFT: f32 = 0.55;
/// 横へのふらつき (px) と、 風 (px/s²)。
const WANDER_PX: f32 = 13.0;
const WIND: f32 = 9.0;
const SMOKE_GRAIN_PX: f32 = 50.0;
/// 塊が出てから濃くなるまで (秒): 煙、 雲。
const THICKEN_S: (f32, f32) = (0.28, 0.07);

/// 雲: `speed` (px/s) に掛けて、 横幅の半分 (px) にする時間。
const CLOUD_S: f32 = 1.15;
/// 湧く長さ (秒) と、 塊ごとの時間差 (秒)。
const SWELL_S: f32 = 0.45;
const STAGGER_S: f32 = 0.035;
/// 流れる速さ (px/s) と、 もくもくの大きさ (横幅の半分を 1 として)。
const DRIFT: f32 = 16.0;
const CLOUD_GRAIN: f32 = 0.50;

/// 中が湧き上がる速さと、 崩れ始める所・薄れ始める所 (寿命に対する比)。
const CHURN: f32 = 0.55;
const WEAR_FROM: f32 = 0.50;
const THIN_FROM: f32 = 0.70;
/// `spread` を狭めた時の、 一番細い割合。
const NARROWEST: f32 = 0.45;
const SEED_MAX: f32 = 60.0;

/// 体を作る塊 1 つ。
struct Puff {
    delay: f32,
    /// 煙ならふらつきの位相と左右の向き、 雲なら置き場所 (横幅の半分を 1 として)。
    place: [f32; 2],
    /// 大きさ。 煙なら広がった後の半径に掛け、 雲なら横幅の半分に掛ける。
    size: f32,
}

struct Cloud {
    base: Vec3,
    /// 煙の塊が昇る速さ (px/s)。 `None` なら、 その場に湧く雲。
    rising: Option<f32>,
    /// 横幅の倍率 (煙) か、 横幅の半分 (px、 雲)。
    wide: f32,
    /// 昇る加速 (px/s²)。
    lift: f32,
    puffs: Vec<Puff>,
    colors: [Vec3; 2],
    opacity: f32,
    zoom: Zoom,
    seed: f32,
    age: f32,
    life: f32,
}

impl Cloud {
    /// 塊の今の位置 (右、 上) と半径と濃さ。
    fn lobe(&self, p: &Puff) -> Lobe {
        let t = self.age - p.delay;
        if t <= 0.0 {
            return Lobe::default();
        }
        let left = 1.0 - smoothstep(THIN_FROM, 1.0, self.age / self.life);
        let (at, radius, density) = match self.rising {
            Some(speed) => {
                let up = speed * RISE * t + 0.5 * self.lift * t * t;
                let swell = 1.0 - (-PUFF_GROW * t).exp();
                let sway = WANDER_PX * ((up * 0.022 + p.place[0]).sin() - p.place[0].sin()) + p.place[1] * 9.0 * swell;
                let radius = (PUFF_PX.0 + (PUFF_PX.1 * p.size - PUFF_PX.0) * swell) * self.wide;
                // 昇って広がるほど薄い。
                ([sway * self.wide + 0.5 * WIND * t * t, up], radius, 1.0 - 0.62 * smoothstep(0.0, 1.0, t / self.life))
            }
            None => {
                let u = (t / SWELL_S).clamp(0.0, 1.0) - 1.0;
                // 勢いよく膨らんで、 少しだけ行き過ぎる。
                let swell = 1.0 + 1.9 * u * u * u + 0.9 * u * u;
                let [x, y] = p.place;
                let up = y * swell.min(1.0) * self.wide + 0.5 * self.lift * self.age * self.age;
                ([x * (0.4 + 0.6 * swell) * self.wide, up], p.size * swell * self.wide, 1.0)
            }
        };
        Lobe { at, radius, density: density * left * self.opacity * smoothstep(0.0, if self.rising.is_some() { THICKEN_S.0 } else { THICKEN_S.1 }, t) }
    }

    fn vapor(&self, to: &ToWorld) -> Vapor {
        let to = to.zoomed(self.zoom);
        let still = self.rising.is_none();
        let mut lobes = [Lobe::default(); MAX_LOBES];
        for (lobe, puff) in lobes.iter_mut().zip(&self.puffs) {
            let l = self.lobe(puff);
            *lobe = Lobe { at: l.at.map(|v| v * to.per_px), radius: l.radius * to.per_px, density: l.density };
        }
        // 雲は丸ごと横へ流れ、 底も一緒に上がる。
        let [x, y, z] = self.base;
        let drift = if still { DRIFT * self.age } else { 0.0 };
        let grain = if still { CLOUD_GRAIN } else { SMOKE_GRAIN_PX };
        Vapor {
            base: to.point([x + drift, y, z]),
            grain: grain * self.wide * to.per_px,
            churn: CHURN * self.age,
            worn: smoothstep(WEAR_FROM, 1.0, self.age / self.life),
            seed: self.seed,
            flat: if still { 1.0 } else { 0.0 },
            lit: self.colors[0],
            soft: if still { 0.0 } else { 1.0 },
            shade: self.colors[1],
            lobes,
        }
    }
}

#[derive(Default)]
pub struct VaporState {
    clouds: Vec<Cloud>,
    rng: Rng,
}

impl VaporState {
    /// `(x, y)` から煙を昇らせるか、 雲を湧かせる。 `speed` は煙の昇る勢いか雲の大きさ、
    /// `spread` は太さ、 `count` は塊の数、 `gravity` は浮き方 (負なら上へ)、 `lifetime` は
    /// 消えるまでの長さ。
    pub fn launch(&mut self, x: f32, y: f32, params: &FxParams) {
        let r = &mut self.rng;
        let smoky = params.material == FxMaterial::SMOKE;
        let narrow = (params.spread / 360.0).clamp(NARROWEST, 1.0);
        let colors = if smoky { SMOKE } else { CLOUD };
        let colors = ink(params.palette, r).map_or(colors, |ink| {
            [mix(colors[0], ink, TINT), mix(colors[1], scale(ink, 0.18), TINT)]
        });
        let least = if smoky { 4 } else { 6 };
        let n = (params.count as usize).clamp(least, MAX_LOBES);
        let puffs = (0..n).map(|i| if smoky { smoke_puff(i, n, params.lifetime, r) } else { cloud_puff(i, n, r) }).collect();
        let wide = if smoky { narrow } else { params.speed * CLOUD_S * narrow };
        self.clouds.push(Cloud {
            // 雲は押した所が真ん中に来るように、 底を下げる。
            base: [x, if smoky { y } else { y + 0.36 * wide }, 0.0],
            rising: smoky.then_some(params.speed),
            wide,
            lift: -params.gravity * if smoky { LIFT } else { LIFT * 0.16 },
            puffs,
            colors,
            opacity: (params.opacity_3d / OPACITY_UNIT).max(0.0),
            zoom: zoom((x, y), params),
            seed: r.range(0.0, SEED_MAX),
            age: 0.0,
            life: params.lifetime,
        });
        let over = self.clouds.len().saturating_sub(MAX_VAPORS);
        self.clouds.drain(..over);
    }

    pub fn tick(&mut self, dt: f32) {
        self.clouds.retain_mut(|c| {
            c.age += dt;
            c.age < c.life
        });
    }

    pub fn is_empty(&self) -> bool {
        self.clouds.is_empty()
    }

    pub fn clear(&mut self) {
        self.clouds.clear();
    }

    pub fn collect(&self, to: &ToWorld, out: &mut Vec<Vapor>) {
        out.extend(self.clouds.iter().map(|c| c.vapor(to)));
    }
}

/// 煙: 順に出て、 1 つずつ昇る。
fn smoke_puff(i: usize, n: usize, life: f32, r: &mut Rng) -> Puff {
    let side = if i.is_multiple_of(2) { 1.0 } else { -1.0 };
    Puff {
        delay: life * EMIT * i as f32 / n as f32,
        place: [r.range(-0.5, 0.5), side * r.range(0.3, 1.3)],
        size: r.range(0.75, 1.15),
    }
}

/// 雲: 半分は底に横並び、 残りは真ん中寄りに積み上がる。
fn cloud_puff(i: usize, n: usize, r: &mut Rng) -> Puff {
    let row = n.div_ceil(2);
    let (place, size) = if i < row {
        let x = (i as f32 + 0.5) / row as f32 * 2.0 - 1.0;
        let size = 0.40 - 0.17 * x.abs() + r.range(-0.03, 0.03);
        ([x * 0.80, size * 0.45], size)
    } else {
        let x = ((i - row) as f32 + 0.5) / (n - row) as f32 * 2.0 - 1.0;
        let size = 0.36 - 0.10 * x.abs() + r.range(-0.05, 0.05);
        ([x * 0.46 + r.range(-0.06, 0.06), 0.50 - 0.20 * x.abs() + r.range(-0.05, 0.07)], size)
    };
    Puff { delay: STAGGER_S * i as f32, place, size }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::FxPalette;

    const TO: ToWorld = ToWorld { center: (0.0, 0.0), per_px: 1.0 };

    fn params(material: FxMaterial) -> FxParams {
        let mut p = FxParams { material, count: 12, spread: 360.0, ..FxParams::default() };
        material.apply_motion(&mut p);
        p
    }

    fn after(p: &FxParams, seconds: f32) -> Vapor {
        let mut s = VaporState::default();
        s.launch(300.0, 400.0, p);
        s.tick(seconds);
        let mut out = Vec::new();
        s.collect(&TO, &mut out);
        assert_eq!(out.len(), 1, "1 回で 1 つ");
        out[0]
    }

    fn lobes(v: &Vapor) -> Vec<Lobe> {
        v.lobes.iter().filter(|l| l.radius > 0.0).copied().collect()
    }

    fn top(v: &Vapor) -> f32 {
        lobes(v).iter().map(|l| l.at[1] + l.radius).fold(0.0, f32::max)
    }

    #[test]
    fn 煙は押した所から次々に出て_昇りながら広がる() {
        let p = params(FxMaterial::SMOKE);
        let (start, later) = (after(&p, 0.1), after(&p, p.lifetime * 0.6));
        assert_eq!(start.base, [300.0, -400.0, 0.0]);
        assert!(lobes(&start).len() < 3 && lobes(&later).len() == MAX_LOBES, "{}", lobes(&start).len());
        assert!(top(&later) > top(&start) * 3.0, "昇る {} → {}", top(&start), top(&later));
        let (first, last) = (later.lobes[0], later.lobes[MAX_LOBES - 1]);
        assert!(first.at[1] > last.at[1] && first.radius > last.radius && first.density < last.density);
        // 隣の塊と離れず、 1 本につながっている。
        for pair in lobes(&later).windows(2) {
            let gap = (pair[0].at[0] - pair[1].at[0]).hypot(pair[0].at[1] - pair[1].at[1]);
            assert!(gap < pair[0].radius + pair[1].radius, "{pair:?}");
        }
    }

    #[test]
    fn 雲は押した所に横長に湧く() {
        let p = params(FxMaterial::CLOUD);
        let v = after(&p, 1.0);
        let wide = lobes(&v).iter().map(|l| l.at[0].abs() + l.radius).fold(0.0, f32::max);
        assert!(wide * 2.0 > top(&v) * 1.5, "横 {} 高さ {}", wide * 2.0, top(&v));
        assert!(v.base[1] < -400.0 && v.base[1] + top(&v) > -400.0, "押した所が中に入る");
        assert_eq!((v.flat, after(&params(FxMaterial::SMOKE), 1.0).flat), (1.0, 0.0));
    }

    #[test]
    fn 終わりは崩れて薄れ_消える() {
        for material in [FxMaterial::SMOKE, FxMaterial::CLOUD] {
            let p = params(material);
            let (mid, late) = (after(&p, p.lifetime * 0.4), after(&p, p.lifetime * 0.97));
            assert!(mid.worn == 0.0 && late.worn > 0.9);
            assert!(late.lobes.iter().all(|l| l.density < 0.1), "{:?}", late.lobes);
            let mut s = VaporState::default();
            s.launch(0.0, 0.0, &p);
            s.tick(p.lifetime);
            assert!(s.is_empty());
        }
    }

    #[test]
    fn 設定が効く() {
        for material in [FxMaterial::SMOKE, FxMaterial::CLOUD] {
            let base = params(material);
            let made = |p: FxParams| after(&p, 0.8);
            assert!(top(&made(FxParams { speed: base.speed * 2.0, ..base })) > top(&made(base)) * 1.3, "{material:?}");
            assert!(made(FxParams { spread: 90.0, ..base }).grain < made(base).grain * 0.6);
            assert_ne!(made(FxParams { palette: FxPalette::Neon, ..base }).lit, made(base).lit);
        }
    }

    #[test]
    fn 連打しても数は上限で止まる() {
        let mut s = VaporState::default();
        for _ in 0..40 {
            s.launch(100.0, 300.0, &params(FxMaterial::SMOKE));
        }
        assert_eq!(s.clouds.len(), MAX_VAPORS);
    }
}
