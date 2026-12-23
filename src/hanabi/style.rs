//! 花火の種類ごとの性格。

use super::embers::Ember;

/// 倍率は `FxParams` の値に掛ける。
pub struct Style {
    pub speed: f32,
    pub gravity: f32,
    pub life: f32,
    /// 空気抵抗 (1/s)。 大きいほど勢いよく開いてぴたりと止まる。
    pub drag: f32,
    /// 星の頭の太さと、 動きのぶれとして引く長さ (秒)。
    pub width_px: f32,
    pub blur_s: f32,
    /// 星の頭の明るさ。
    pub head: f32,
    pub embers: Option<Ember>,
    /// 尾と頭が金色。
    pub gold: bool,
    /// 内側にもう 1 重の輪。
    pub has_core: bool,
    /// 燃える途中で芯の色に変わる。
    pub changes_color: bool,
    /// 燃え際にちらつく。
    pub twinkle: bool,
    /// 燃え尽きた所でもう一度開く。
    pub blooms_again: bool,
}

/// 打ち上げの玉がこぼす火の粉。
pub static ROCKET_EMBERS: Ember =
    Ember { rate: 260.0, life: 0.5, width_px: 3.2, brightness: 0.9, drift: 20.0, fall: 40.0, glitter: 0.6 };

/// 上げる順。 1 発ごとに次の種類へ進む。
pub static STYLES: [Style; 4] = [
    // 菊: 火の粉の尾を引いて丸く開き、 先の色が変わる。
    Style {
        speed: 1.35, gravity: 0.7, life: 0.95, drag: 2.9, width_px: 9.0, blur_s: 0.045, head: 1.5,
        embers: Some(Ember { rate: 120.0, life: 0.6, width_px: 3.0, brightness: 0.75, drift: 9.0, fall: 34.0, glitter: 0.6 }),
        gold: false, has_core: true, changes_color: true, twinkle: false, blooms_again: false,
    },
    // 牡丹: 尾を引かない光の玉。 途中で色が変わる。
    Style {
        speed: 1.4, gravity: 0.7, life: 0.95, drag: 3.0, width_px: 13.0, blur_s: 0.04, head: 1.9,
        embers: None,
        gold: false, has_core: true, changes_color: true, twinkle: true, blooms_again: false,
    },
    // 錦冠 (柳): きらめく金の火の粉が、 長く垂れながら残る。
    Style {
        speed: 1.25, gravity: 1.5, life: 1.35, drag: 2.7, width_px: 6.0, blur_s: 0.03, head: 1.0,
        embers: Some(Ember { rate: 95.0, life: 1.2, width_px: 3.0, brightness: 0.95, drift: 9.0, fall: 46.0, glitter: 0.95 }),
        gold: true, has_core: false, changes_color: false, twinkle: true, blooms_again: false,
    },
    // 千輪: 散った先で、 色違いの小さな花が次々に開く。
    Style {
        speed: 1.3, gravity: 0.5, life: 0.5, drag: 2.8, width_px: 5.0, blur_s: 0.05, head: 0.5,
        embers: Some(Ember { rate: 70.0, life: 0.3, width_px: 2.8, brightness: 0.5, drift: 8.0, fall: 20.0, glitter: 0.5 }),
        gold: true, has_core: false, changes_color: false, twinkle: false, blooms_again: true,
    },
];
