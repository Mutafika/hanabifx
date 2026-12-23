//! 2D 粒子プールと 3D burst プールを 1 組にしたもの。
//!
//! 「params の render_mode を見て 2D / 3D のどちらに撃つか」 と 「2D 粒子を
//! sabitori の Element に起こす」 を、 全画面の fx と設定パネルのプレビューの
//! 両方がここを通して使う。 片方にだけ直して見た目がずれる、 を防ぐため。

use sabitori::{div, text, Element, Px};

use crate::config::{FxParams, FxRenderMode};
use crate::fx_3d::Fx3DState;
use crate::fx_particle::{FxState, ShapeKind};

/// Ring の線幅 (論理 px)。
const RING_BORDER_PX: f32 = 2.0;
/// Square の角丸 (論理 px)。
const SQUARE_CORNER_PX: f32 = 1.5;
/// Glyph のフォントサイズ / 箱の大きさを半径に対する倍率で。
const GLYPH_FONT_PER_RADIUS: f32 = 2.6;
const GLYPH_BOX_PER_RADIUS: f32 = 2.4;

#[derive(Default)]
pub struct FxPools {
    pub d2: FxState,
    pub d3: Fx3DState,
}

impl FxPools {
    /// `params.render_mode` に従って 2D か 3D のどちらかに 1 burst 撃つ。
    /// `typed_label` は 2D の Typed shape だけが使う。
    pub fn burst(&mut self, x: f32, y: f32, params: &FxParams, typed_label: Option<&str>) {
        match params.render_mode {
            FxRenderMode::Particles2D => self.d2.burst(x, y, params, typed_label),
            FxRenderMode::Effects3D => self.d3.burst(x, y, params),
        }
    }

    pub fn tick(&mut self, dt: f32) {
        self.d2.tick(dt);
        self.d3.tick(dt);
    }

    pub fn is_empty(&self) -> bool {
        self.d2.particles.is_empty() && self.d3.is_empty()
    }

    pub fn clear(&mut self) {
        self.d2.particles.clear();
        self.d3.clear();
    }

    /// 2D 粒子を窓いっぱいの箱に絶対配置で並べた Element。 箱の大きさは窓に
    /// 任せる (画面の大きさで固定すると、 実際の窓が 1px 低くてはみ出す)。 3D は
    /// `render_extra_scene` 側で描くのでここには出ない。
    pub fn view_2d(&self) -> Element {
        let particles: Vec<Element> = self
            .d2
            .particles
            .iter()
            .map(|p| {
                let d = p.radius * 2.0;
                let c = p.color.with_alpha(p.alpha());
                let dot = || div().pos(p.x - p.radius, p.y - p.radius).w(Px(d)).h(Px(d));
                match p.shape {
                    ShapeKind::Disc => dot().rounded_px(p.radius).bg(c),
                    ShapeKind::Square => dot().rounded_px(SQUARE_CORNER_PX).bg(c),
                    ShapeKind::Ring => dot().rounded_px(p.radius).border(RING_BORDER_PX, c),
                    ShapeKind::Glyph(ch) => {
                        let half = p.radius * GLYPH_BOX_PER_RADIUS * 0.5;
                        div()
                            .pos(p.x - half, p.y - half)
                            .w(Px(half * 2.0))
                            .h(Px(half * 2.0))
                            .flex_row()
                            .items_center()
                            .justify_center()
                            .children([text(ch.to_string())
                                .font_size(p.radius * GLYPH_FONT_PER_RADIUS)
                                .color(c)])
                    }
                }
            })
            .collect();
        div().w_full().h_full().children(particles)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn render_mode_で_2d_と_3d_に振り分ける() {
        let mut pools = FxPools::default();
        let p2 = FxParams { count: 3, render_mode: FxRenderMode::Particles2D, ..FxParams::default() };
        pools.burst(0.0, 0.0, &p2, None);
        assert_eq!(pools.d2.particles.len(), 3);
        assert!(pools.d3.bursts.is_empty());

        let p3 = FxParams { render_mode: FxRenderMode::Effects3D, ..p2 };
        pools.burst(0.0, 0.0, &p3, None);
        assert!(!pools.d3.bursts.is_empty());
        assert_eq!(pools.d2.particles.len(), 3, "2D 側は増えない");
    }

    #[test]
    fn 土台は窓の大きさに合ってはみ出さない() {
        let mut pools = FxPools::default();
        pools.burst(100.0, 100.0, &FxParams::default(), None);
        for (w, h) in [(1512.0, 982.0), (1512.0, 981.0), (308.0, 220.0)] {
            let built = sabitori::testing::layout(&pools.view_2d(), w, h);
            assert!(built.overflows.is_empty(), "{w}x{h}: {} か所はみ出す", built.overflows.len());
        }
    }

    #[test]
    fn clear_と_tick_で空に戻る() {
        let mut pools = FxPools::default();
        let p = FxParams { lifetime: 0.5, ..FxParams::default() };
        pools.burst(0.0, 0.0, &p, None);
        assert!(!pools.is_empty());
        pools.tick(1.0);
        assert!(pools.is_empty(), "寿命切れで消える");
        pools.burst(0.0, 0.0, &p, None);
        pools.clear();
        assert!(pools.is_empty());
    }
}
