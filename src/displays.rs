//! つながっている画面と、 画面ごとに出ている演出。
//!
//! macOS は標準で 1 枚の窓を複数の画面にまたがせない。 画面ごとに窓を 1 枚ずつ張り、
//! 演出はカーソルのある画面にだけ、 その画面の左上を原点にした座標で出す。

use crate::config::FxParams;
use crate::fx_pool::FxPools;

/// 画面が 1 つも見つからない時 (ヘッドレスなど) の大きさ。
const FALLBACK_SIZE: (f32, f32) = (1920.0, 1080.0);

/// 画面 1 つ。 単位は論理 px、 メイン画面の左上が原点で y は下向き
/// (メインの左や上にある画面では負になる)。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Display {
    pub origin: (f32, f32),
    pub size: (f32, f32),
}

impl Default for Display {
    fn default() -> Self {
        Self { origin: (0.0, 0.0), size: FALLBACK_SIZE }
    }
}

impl Display {
    fn local(&self, (x, y): (f32, f32)) -> (f32, f32) {
        (x - self.origin.0, y - self.origin.1)
    }

    /// 画面の外なら、 縁までの距離の 2 乗。 中なら 0。
    fn away(&self, at: (f32, f32)) -> f32 {
        let (x, y) = self.local(at);
        let (dx, dy) = (x - x.clamp(0.0, self.size.0), y - y.clamp(0.0, self.size.1));
        dx * dx + dy * dy
    }
}

/// 今つながっている画面。 先頭がメイン (メニューバーの原点がある画面)。 復帰の途中などで
/// 1 つも見えない時は空。
#[cfg(target_os = "macos")]
pub fn connected() -> Vec<Display> {
    let Some(mtm) = objc2::MainThreadMarker::new() else { return Vec::new() };
    let frames: Vec<_> = objc2_app_kit::NSScreen::screens(mtm).iter().map(|s| s.frame()).collect();
    let main_height = frames.first().map_or(0.0, |f| f.size.height);
    frames
        .iter()
        .map(|f| Display {
            // AppKit は左下が原点で y は上向き。
            origin: (f.origin.x as f32, (main_height - f.origin.y - f.size.height) as f32),
            size: (f.size.width as f32, f.size.height as f32),
        })
        .collect()
}

#[cfg(not(target_os = "macos"))]
pub fn connected() -> Vec<Display> {
    Vec::new()
}

#[derive(Default)]
struct Stage {
    display: Display,
    pools: FxPools,
}

/// 画面ごとの演出の置き場。 必ず 1 つ以上あり、 先頭がメイン画面。
pub struct Stages {
    stages: Vec<Stage>,
    /// 画面の並びが変わって、 窓の組み直しを待っているか。
    rearranged: bool,
}

impl Stages {
    pub fn new(displays: Vec<Display>) -> Self {
        let mut this = Self { stages: vec![Stage::default()], rearranged: false };
        this.arrange(displays);
        this.rearranged = false;
        this
    }

    /// 画面の並びを入れ替える。 空なら前の並びのまま待つ。
    pub fn arrange(&mut self, displays: Vec<Display>) {
        if displays.is_empty() || self.displays().eq(displays.iter().copied()) {
            return;
        }
        self.stages.resize_with(displays.len(), Stage::default);
        for (stage, display) in self.stages.iter_mut().zip(displays) {
            stage.display = display;
        }
        self.rearranged = true;
    }

    /// 並びが変わっていたら、 1 回だけ true。
    pub fn take_rearranged(&mut self) -> bool {
        std::mem::take(&mut self.rearranged)
    }

    pub fn displays(&self) -> impl ExactSizeIterator<Item = Display> + '_ {
        self.stages.iter().map(|s| s.display)
    }

    /// メイン画面の大きさ。
    pub fn main_size(&self) -> (f32, f32) {
        self.stages[0].display.size
    }

    /// `index` 番目の画面に出ている演出。
    pub fn pools(&self, index: usize) -> Option<&FxPools> {
        self.stages.get(index).map(|s| &s.pools)
    }

    /// `cursor` のある画面に出す。 `cursor` は AppKit の座標 (メイン画面の左下が原点で
    /// y は上向き)。 画面の縁ちょうどや隙間なら、 一番近い画面。
    pub fn burst(&mut self, cursor: (f32, f32), params: &FxParams, typed_label: Option<&str>) {
        let at = (cursor.0, self.main_size().1 - cursor.1);
        let nearest = self.stages.iter_mut().min_by(|a, b| a.display.away(at).total_cmp(&b.display.away(at)));
        if let Some(stage) = nearest {
            let (x, y) = stage.display.local(at);
            stage.pools.burst(x, y, params, typed_label);
        }
    }

    pub fn tick(&mut self, dt: f32) {
        for stage in &mut self.stages {
            stage.pools.tick(dt);
        }
    }

    pub fn is_empty(&self) -> bool {
        self.stages.iter().all(|s| s.pools.is_empty())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MAIN: Display = Display { origin: (0.0, 0.0), size: (2000.0, 1300.0) };
    /// メインの左にあって、 上端が揃っている大きい画面。
    const LEFT: Display = Display { origin: (-2560.0, 0.0), size: (2560.0, 1600.0) };
    /// メインの上にある画面。
    const ABOVE: Display = Display { origin: (100.0, -900.0), size: (1600.0, 900.0) };

    /// `cursor` で出した粒が、 何番目の画面のどこに出たか。
    fn landed(displays: &[Display], cursor: (f32, f32)) -> (usize, (f32, f32)) {
        let mut stages = Stages::new(displays.to_vec());
        stages.burst(cursor, &FxParams { count: 1, ..FxParams::default() }, None);
        let hit: Vec<_> = (0..displays.len()).filter(|i| !stages.pools(*i).unwrap().is_empty()).collect();
        assert_eq!(hit.len(), 1, "出るのは 1 画面だけ");
        let p = &stages.pools(hit[0]).unwrap().d2.particles[0];
        (hit[0], (p.x, p.y))
    }

    #[test]
    fn カーソルのある画面に_その画面の座標で出る() {
        let all = [MAIN, LEFT, ABOVE];
        // AppKit の座標はメインの左下が原点で y は上向き。
        assert_eq!(landed(&all, (500.0, 1000.0)), (0, (500.0, 300.0)));
        assert_eq!(landed(&all, (-560.0, 1200.0)), (1, (2000.0, 100.0)));
        assert_eq!(landed(&all, (-560.0, -200.0)), (1, (2000.0, 1500.0)), "メインの下端より下");
        assert_eq!(landed(&all, (300.0, 1500.0)), (2, (200.0, 700.0)));
    }

    #[test]
    fn 画面の縁や隙間では_一番近い画面に出る() {
        assert_eq!(landed(&[MAIN, LEFT], (0.0, 0.0)).0, 0);
        assert_eq!(landed(&[MAIN, LEFT], (1999.9, 1300.0)).0, 0);
        assert_eq!(landed(&[MAIN, ABOVE], (1900.0, 1400.0)).0, 0, "ABOVE の右、 MAIN の上");
        assert_eq!(landed(&[MAIN, ABOVE], (1720.0, 1700.0)).0, 1);
    }

    #[test]
    fn 並びが変わった時だけ組み直しを求める() {
        let mut s = Stages::new(vec![MAIN]);
        assert!(!s.take_rearranged(), "起動時の並びは窓を作る時に読まれる");
        s.arrange(vec![MAIN]);
        assert!(!s.take_rearranged(), "同じなら何もしない");
        s.arrange(vec![MAIN, LEFT]);
        assert!(s.take_rearranged());
        assert!(!s.take_rearranged(), "要求は 1 回きり");
        s.arrange(Vec::new());
        assert!(!s.take_rearranged());
        assert_eq!(s.displays().len(), 2, "画面が 1 つも見えない間は、 前の並びのまま");
        s.arrange(vec![LEFT]);
        assert!(s.take_rearranged());
        assert_eq!(s.main_size(), LEFT.size);
    }

    #[test]
    fn 抜いた画面の演出は消え_残った画面の演出は続く() {
        let mut s = Stages::new(vec![MAIN, LEFT]);
        let p = FxParams::default();
        s.burst((500.0, 1000.0), &p, None);
        s.burst((-560.0, 1200.0), &p, None);
        s.arrange(vec![MAIN]);
        assert!(!s.pools(0).unwrap().is_empty());
        assert!(s.pools(1).is_none());
        s.tick(p.lifetime * 4.0);
        assert!(s.is_empty());
    }

    #[test]
    fn 画面が見つからなくても_1_枚は用意する() {
        assert_eq!(Stages::new(Vec::new()).main_size(), FALLBACK_SIZE);
    }
}
