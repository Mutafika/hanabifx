//! 火の粉: 燃えている星が通り道に落としていく細かい粒。
//!
//! 1 粒ずつは持たない。 「いつ・どこで生まれたか」 を星の軌道の式と乱数の表引き
//! ([`hash`]) から毎フレーム求め直すので、 何千粒あっても状態は増えない。

use super::{add, mix, scale, Vec3};

/// 火の粉の性格。
pub struct Ember {
    /// 1 秒に落とす数。
    pub rate: f32,
    /// 一番長く残る粒の寿命 (秒)。
    pub life: f32,
    pub width_px: f32,
    pub brightness: f32,
    /// 散らばる速さと、 落ちていく速さ (px/s)。
    pub drift: f32,
    pub fall: f32,
    /// またたきの強さ (0 = 一定、 1 = 激しい)。
    pub glitter: f32,
}

/// 冷めきった火の粉の色。 linear。
const COOLED: Vec3 = [0.75, 0.10, 0.015];
/// 粒の寿命の短い方 (`life` に対する比)。
const LIFE_MIN: f32 = 0.35;
/// 落ち始めてから、 落ちる速さが半分に達するまでの時間 (秒)。
const FALL_LAG_S: f32 = 0.35;
/// 散らばりが止まる速さ (1/s)。
const DRIFT_DRAG: f32 = 3.0;
/// またたきの切り替わる回数 (1/s)。
const GLITTER_HZ: f32 = 22.0;

/// 今見えている 1 粒。
pub struct Lit {
    pub pos: Vec3,
    pub color: Vec3,
    pub brightness: f32,
}

/// 火の粉を落とす 1 つの星。
pub struct Source {
    pub seed: u32,
    /// 生まれてからの時間と、 そのうち燃えている長さ。
    pub age: f32,
    pub burn_s: f32,
    /// 落ちた直後の色。
    pub color: Vec3,
}

impl Ember {
    /// 同時に見えている粒の数の目安。
    pub fn expected(&self) -> f32 {
        self.rate * self.life * (1.0 + LIFE_MIN) * 0.5
    }

    /// 今見えている粒を `emit` に渡す。 `path(t)` は星の t 秒後の位置、
    /// `density` は出す割合 (混み合った時に間引く)。
    pub fn for_each(&self, src: &Source, density: f32, path: impl Fn(f32) -> Vec3, mut emit: impl FnMut(Lit)) {
        let first = ((src.age - self.life).max(0.0) * self.rate) as u32;
        let last = (src.age.min(src.burn_s) * self.rate) as u32;
        for k in first..=last {
            let roll = |channel: u32| hash(src.seed, k.wrapping_mul(8).wrapping_add(channel));
            if roll(0) >= density {
                continue;
            }
            let born = (k as f32 + roll(1)) / self.rate;
            let age = src.age - born;
            let life = self.life * (LIFE_MIN + (1.0 - LIFE_MIN) * roll(2));
            if born > src.burn_s || age < 0.0 || age >= life {
                continue;
            }
            let u = age / life;
            let spread = self.drift * (1.0 - (-DRIFT_DRAG * age).exp()) / DRIFT_DRAG;
            let drift = scale([roll(3) - 0.5, roll(4) - 0.5, roll(5) - 0.5], 2.0 * spread);
            let fall = self.fall * age * age / (age + FALL_LAG_S);
            let blink = hash(src.seed ^ k, (src.age * GLITTER_HZ + roll(6) * 7.0) as u32);
            let glitter = 1.0 + self.glitter * (2.6 * blink * blink * blink - 1.0);
            emit(Lit {
                pos: add(add(path(born), drift), [0.0, fall, 0.0]),
                color: mix(src.color, COOLED, u),
                brightness: self.brightness * (1.0 - u) * (1.0 - u * 0.5) * glitter,
            });
        }
    }
}

/// 2 つの数から決まる 0..1 の乱数 (同じ組なら毎回同じ)。
pub fn hash(a: u32, b: u32) -> f32 {
    let mut h = a.wrapping_mul(0x9E37_79B1) ^ b.wrapping_mul(0x85EB_CA77);
    h = (h ^ (h >> 15)).wrapping_mul(0x2C1B_3C6D);
    h = (h ^ (h >> 12)).wrapping_mul(0x297A_2D39);
    (h ^ (h >> 15)) as f32 / 4_294_967_808.0
}

#[cfg(test)]
mod tests {
    use super::*;

    const EMBER: Ember =
        Ember { rate: 60.0, life: 0.5, width_px: 3.0, brightness: 1.0, drift: 0.0, fall: 0.0, glitter: 0.0 };

    fn lit(age: f32, density: f32) -> Vec<Lit> {
        let src = Source { seed: 7, age, burn_s: 1.0, color: [1.0; 3] };
        let mut out = Vec::new();
        EMBER.for_each(&src, density, |t| [t * 100.0, 0.0, 0.0], |e| out.push(e));
        out
    }

    #[test]
    fn 星の通った所に落ちて_燃え尽きた後に消える() {
        let trail = lit(0.8, 1.0);
        assert!(!trail.is_empty());
        assert!(trail.iter().all(|e| (30.0..=80.0).contains(&e.pos[0])), "直近 0.5 秒の道の上");
        assert!(lit(1.2, 1.0).iter().all(|e| e.pos[0] <= 100.0), "燃え尽きた先には落とさない");
        assert!(lit(1.51, 1.0).is_empty());
    }

    #[test]
    fn 数は目安どおりで_間引ける() {
        let n = (0..20).map(|i| lit(0.6 + i as f32 * 0.02, 1.0).len()).sum::<usize>() as f32 / 20.0;
        assert!((n - EMBER.expected()).abs() < EMBER.expected() * 0.3, "{n} / {}", EMBER.expected());
        assert!(lit(0.8, 0.3).len() < lit(0.8, 1.0).len());
        assert!(lit(0.8, 0.0).is_empty());
    }

    #[test]
    fn 粒は次のフレームでも同じ道の上に居る() {
        // 毎フレーム求め直しても、 粒が別の場所へ飛び移らない。
        let (a, b) = (lit(0.8, 1.0), lit(0.8 + 1.0 / 60.0, 1.0));
        let kept = a.iter().filter(|x| b.iter().any(|y| y.pos == x.pos)).count();
        assert!(kept * 10 >= a.len() * 8, "{kept} / {}", a.len());
    }

    #[test]
    fn 乱数は_0_以上_1_未満() {
        let v: Vec<f32> = (0..4000).map(|i| hash(i, i / 7)).collect();
        assert!(v.iter().all(|x| (0.0..1.0).contains(x)));
        let mean = v.iter().sum::<f32>() / v.len() as f32;
        assert!((mean - 0.5).abs() < 0.03, "{mean}");
    }
}
