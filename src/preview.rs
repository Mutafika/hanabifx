//! 設定パネルのプレビュー。
//!
//! 今のタブ (trigger) の設定で、 プレビュー枠の中に花火を繰り返し上げる。
//! 全画面 fx とは別のプールを持つので、 ユーザーの実クリックの花火は
//! 混ざらない。 描画は main.rs の preview extra window (枠の上に重ねた
//! click-through 窓) が受け持つ。 窓で切り取られるので、 枠からはみ出した
//! 粒子はそのまま見えなくなる。

use crate::config::{FxParams, FxRenderMode};
use crate::figure::is_centered;
use crate::fx_pool::FxPools;
use crate::material::FxMaterial;
use crate::settings_ui::Trigger;

/// 1 発が消えてから次を上げるまでの間 (秒)。
const GAP_S: f32 = 0.35;
/// lifetime が極端に短い設定でも、 連射に見えない最低の間隔 (秒)。
const MIN_INTERVAL_S: f32 = 0.6;
/// 打ち上げ位置 (枠の幅・高さに対する比)。 既定は上向きに飛ぶので下寄り。
const EMIT_AT: (f32, f32) = (0.5, 0.7);
/// 上へ飛ばず、 その場で広がる見た目の位置。
const EMIT_CENTERED_AT: (f32, f32) = (0.5, 0.5);
/// Key タブの Typed shape で飛ばす文字。
const TYPED_LABEL: &str = "hanabi";

#[derive(Default)]
pub struct PreviewStage {
    pools: FxPools,
    since_burst: f32,
    /// 直近に上げた設定。 これと違う設定で tick されたら、 待たずに
    /// 消して上げ直す (値を変えた結果がすぐ見えるように)。
    shown: Option<(Trigger, FxParams)>,
}

impl PreviewStage {
    pub fn pools(&self) -> &FxPools {
        &self.pools
    }

    /// 時間を進め、 間隔が来たか設定が変わっていたら次を上げる。
    /// `size` はプレビュー枠の大きさ (論理 px)。
    pub fn tick(&mut self, dt: f32, trigger: Trigger, params: &FxParams, size: (f32, f32)) {
        self.pools.tick(dt);
        if self.shown != Some((trigger, *params)) {
            self.pools.clear();
            self.fire(trigger, params, size);
            return;
        }
        self.since_burst += dt;
        if self.since_burst >= interval(params) {
            self.fire(trigger, params, size);
        }
    }

    /// 次の tick で今の設定を上げ直す (枠のクリック用)。
    pub fn replay(&mut self) {
        self.shown = None;
    }

    /// 設定パネルを閉じた時に呼ぶ。 次に開いた時は最初から。
    pub fn reset(&mut self) {
        *self = Self::default();
    }

    fn fire(&mut self, trigger: Trigger, params: &FxParams, size: (f32, f32)) {
        // 実機と同じく、 打鍵文字を持つのは Key だけ。
        let label = (trigger == Trigger::Key).then_some(TYPED_LABEL);
        let at = emit_at(params);
        self.pools.burst(size.0 * at.0, size.1 * at.1, params, label);
        self.since_burst = 0.0;
        self.shown = Some((trigger, *params));
    }
}

fn emit_at(params: &FxParams) -> (f32, f32) {
    match (params.render_mode, params.material) {
        (FxRenderMode::Effects3D, FxMaterial::Murakumo(k)) if is_centered(k) => EMIT_CENTERED_AT,
        (FxRenderMode::Effects3D, FxMaterial::Spark | FxMaterial::AURA | FxMaterial::CLOUD | FxMaterial::BLOOD) => EMIT_CENTERED_AT,
        _ => EMIT_AT,
    }
}

/// 1 発の寿命が尽きてから少し置いて次、 の間隔。
fn interval(params: &FxParams) -> f32 {
    params.lifetime.max(MIN_INTERVAL_S) + GAP_S
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::FxShape;

    const SIZE: (f32, f32) = (300.0, 200.0);

    fn params() -> FxParams {
        FxParams { count: 5, lifetime: 1.0, ..FxParams::default() }
    }

    #[test]
    fn 最初の_tick_ですぐ上がる() {
        let mut st = PreviewStage::default();
        st.tick(0.0, Trigger::Mouse, &params(), SIZE);
        assert_eq!(st.pools().d2.particles.len(), 5);
        let p = &st.pools().d2.particles[0];
        assert_eq!((p.x, p.y), (SIZE.0 * EMIT_AT.0, SIZE.1 * EMIT_AT.1));
    }

    #[test]
    fn 間隔ごとに繰り返し上がる() {
        let mut st = PreviewStage::default();
        let p = params();
        st.tick(0.0, Trigger::Mouse, &p, SIZE);
        // 寿命が尽きて空になる。
        st.tick(p.lifetime + 0.01, Trigger::Mouse, &p, SIZE);
        assert!(st.pools().is_empty(), "間隔が来るまでは次を上げない");
        st.tick(GAP_S, Trigger::Mouse, &p, SIZE);
        assert_eq!(st.pools().d2.particles.len(), 5, "間隔が来たら次の 1 発");
    }

    #[test]
    fn 設定を変えると待たずに上げ直す() {
        let mut st = PreviewStage::default();
        let p = params();
        st.tick(0.0, Trigger::Mouse, &p, SIZE);
        let changed = FxParams { count: 9, ..p };
        st.tick(0.01, Trigger::Mouse, &changed, SIZE);
        assert_eq!(st.pools().d2.particles.len(), 9, "古い粒子は消して新しい設定で");
    }

    #[test]
    fn タブを変えても上げ直す() {
        let mut st = PreviewStage::default();
        let p = params();
        st.tick(0.0, Trigger::Mouse, &p, SIZE);
        st.tick(0.01, Trigger::Right, &p, SIZE);
        assert_eq!(st.pools().d2.particles.len(), 5);
        assert_eq!(st.pools().d2.particles[0].age, 0.0, "上げ直した直後");
    }

    #[test]
    fn replay_で次の_tick_に上げ直す() {
        let mut st = PreviewStage::default();
        let p = params();
        st.tick(0.0, Trigger::Mouse, &p, SIZE);
        st.tick(0.5, Trigger::Mouse, &p, SIZE);
        st.replay();
        st.tick(0.0, Trigger::Mouse, &p, SIZE);
        assert!(st.pools().d2.particles.iter().all(|x| x.age == 0.0));
    }

    #[test]
    fn typed_の文字は_key_タブだけ() {
        let typed = FxParams { shape: FxShape::Typed, ..params() };
        let mut key = PreviewStage::default();
        key.tick(0.0, Trigger::Key, &typed, SIZE);
        assert!(key
            .pools()
            .d2
            .particles
            .iter()
            .all(|p| matches!(p.shape, crate::fx_particle::ShapeKind::Glyph(_))));
        let mut mouse = PreviewStage::default();
        mouse.tick(0.0, Trigger::Mouse, &typed, SIZE);
        assert!(mouse
            .pools()
            .d2
            .particles
            .iter()
            .all(|p| p.shape == crate::fx_particle::ShapeKind::Disc));
    }

    #[test]
    fn _3d_設定は_3d_プールに上がる() {
        let mut st = PreviewStage::default();
        let p = FxParams { render_mode: FxRenderMode::Effects3D, ..params() };
        st.tick(0.0, Trigger::Mouse, &p, SIZE);
        assert!(!st.pools().d3.is_empty());
        assert!(st.pools().d2.particles.is_empty());
    }

    #[test]
    fn その場で広がる物は枠の真ん中に出す() {
        let of = |slug: &str, render_mode| {
            emit_at(&FxParams { render_mode, material: FxMaterial::from_slug(slug).expect(slug), ..params() })
        };
        for slug in ["portal", "neon", "summon", "spark", "aura", "cloud", "blood"] {
            assert_eq!(of(slug, FxRenderMode::Effects3D), EMIT_CENTERED_AT, "{slug}");
        }
        for slug in ["glass", "crystal", "shield", "fire", "hanabi"] {
            assert_eq!(of(slug, FxRenderMode::Effects3D), EMIT_AT, "{slug}");
        }
        assert_eq!(of("portal", FxRenderMode::Particles2D), EMIT_AT, "2D の粒子は見た目によらない");
    }
}
