//! 花火の種類ごとの性格と配色。 長さは論理 px、 色は linear。

type Vec3 = [f32; 3];

/// 火の粉の性格。
pub struct Ember {
    /// 1 秒にこぼす数と、 一番長く残る粒の寿命 (秒)。
    pub rate: f32,
    pub life: f32,
    pub width_px: f32,
    pub brightness: f32,
    /// 散る勢い / 落ちる速さ (px/s) と、 風で揺れる幅 (px)。
    pub scatter: f32,
    pub fall: f32,
    pub sway: f32,
    /// またたきの強さ (0..1)。
    pub glitter: f32,
    /// 星と同じ色で光る (false なら炭の金色で、 冷めると赤く沈む)。
    pub tinted: bool,
}

/// 倍率は `FxParams` の値に掛ける。
pub struct Style {
    pub speed: f32,
    pub gravity: f32,
    pub life: f32,
    /// 空気抵抗 (1/s)。 大きいほど勢いよく開いてぴたりと止まる。
    pub drag: f32,
    /// 星の数の倍率。
    pub stars: f32,
    /// 星の頭の太さと明るさ。
    pub width_px: f32,
    pub head: f32,
    /// 頭が自分の色で引く光の筋の長さ (秒)。
    pub streak_s: f32,
    pub ember: Ember,
    /// 火の粉をこぼすのをやめる所 (寿命に対する比)。 その後は頭の色だけが残る。
    pub shed_until: f32,
    /// 色を持たず、 金色のまま燃える。
    pub gold: bool,
    /// 内側にもう 1 重の輪。
    pub has_core: bool,
    /// 燃え際にちらつく。
    pub twinkle: bool,
    /// 燃え尽きた所でもう一度開く。
    pub blooms_again: bool,
}

/// 木炭と鉄粉の金色。 尾と錦冠はどの配色でもこの色で燃える。
pub const GOLD: Vec3 = [1.0, 0.56, 0.20];
/// 開いた直後の、 まだ色の出ていない炎。
pub const IGNITION: Vec3 = [1.0, 0.86, 0.62];

/// 炎色反応の色。
const RED: Vec3 = [1.0, 0.035, 0.03];
const GREEN: Vec3 = [0.10, 1.0, 0.13];
const BLUE: Vec3 = [0.04, 0.12, 1.0];
const PURPLE: Vec3 = [0.50, 0.07, 1.0];
const LEMON: Vec3 = [1.0, 0.58, 0.05];
const SILVER: Vec3 = [1.0, 0.86, 0.70];
const AMBER: Vec3 = [1.0, 0.30, 0.04];

/// 既定のパレットの配色 (外側の前半、 外側の後半、 芯)。 実際の玉のように、 1 発を
/// 2〜3 色に絞る。 銀は芯だけに使う (外側に使うと花火全体が白っぽくなる)。
pub static COMBOS: [[Vec3; 3]; 6] = [
    [AMBER, RED, SILVER],
    [LEMON, BLUE, RED],
    [LEMON, GREEN, SILVER],
    [RED, PURPLE, LEMON],
    [RED, GREEN, LEMON],
    [PURPLE, LEMON, GREEN],
];
/// 千輪の小花の色。
pub static FLORETS: [Vec3; 5] = [RED, GREEN, LEMON, BLUE, PURPLE];

/// 打ち上げの玉がこぼす火の粉。
pub static ROCKET_EMBER: Ember =
    Ember { rate: 420.0, life: 0.55, width_px: 1.3, brightness: 1.1, scatter: 26.0, fall: 34.0, sway: 5.0, glitter: 0.5, tinted: false };

/// 上げる順。 1 発ごとに次の種類へ進む。
pub static STYLES: [Style; 4] = [
    // 菊: 細かい火の粉の尾を引いて丸く開き、 先の色が変わる。
    Style {
        speed: 1.55, gravity: 0.75, life: 1.05, drag: 3.3, stars: 1.0, width_px: 3.0, head: 9.0, streak_s: 0.06,
        ember: Ember { rate: 460.0, life: 1.0, width_px: 1.0, brightness: 1.15, scatter: 13.0, fall: 30.0, sway: 9.0, glitter: 0.45, tinted: false },
        shed_until: 0.6,
        gold: false, has_core: true, twinkle: false, blooms_again: false,
    },
    // 牡丹: 火の粉を散らさず、 色の付いた光の筋を引く。
    Style {
        speed: 1.6, gravity: 0.75, life: 1.05, drag: 3.4, stars: 1.75, width_px: 3.1, head: 11.0, streak_s: 0.18,
        ember: Ember { rate: 130.0, life: 0.30, width_px: 1.0, brightness: 0.7, scatter: 9.0, fall: 22.0, sway: 4.0, glitter: 0.3, tinted: true },
        shed_until: 0.7,
        gold: false, has_core: true, twinkle: true, blooms_again: false,
    },
    // 錦冠: きらめく金の火の粉が、 長く垂れながら残る。
    Style {
        speed: 1.45, gravity: 1.35, life: 1.65, drag: 3.0, stars: 0.95, width_px: 2.0, head: 5.0, streak_s: 0.05,
        ember: Ember { rate: 420.0, life: 1.6, width_px: 1.0, brightness: 1.25, scatter: 12.0, fall: 40.0, sway: 13.0, glitter: 0.85, tinted: false },
        shed_until: 0.95,
        gold: true, has_core: false, twinkle: true, blooms_again: false,
    },
    // 千輪: 散った先で、 色違いの小さな花が次々に開く。
    Style {
        speed: 1.5, gravity: 0.5, life: 0.55, drag: 3.1, stars: 0.2, width_px: 1.6, head: 2.2, streak_s: 0.05,
        ember: Ember { rate: 260.0, life: 0.4, width_px: 1.0, brightness: 0.8, scatter: 8.0, fall: 20.0, sway: 4.0, glitter: 0.4, tinted: false },
        shed_until: 0.95,
        gold: true, has_core: false, twinkle: false, blooms_again: true,
    },
];

/// 千輪の小花。 星の数・速さ・寿命は親に対する比。
pub struct Floret {
    pub stars: usize,
    pub speed: f32,
    pub life: f32,
    pub drag: f32,
    pub width_px: f32,
    pub head: f32,
    pub streak_s: f32,
    pub ember: Ember,
    pub shed_until: f32,
}

pub static FLORET: Floret = Floret {
    stars: 26, speed: 0.36, life: 1.15, drag: 4.2, width_px: 2.4, head: 9.0, streak_s: 0.14,
    ember: Ember { rate: 90.0, life: 0.3, width_px: 1.1, brightness: 0.6, scatter: 7.0, fall: 20.0, sway: 4.0, glitter: 0.4, tinted: true },
    shed_until: 0.7,
};
