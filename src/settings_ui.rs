//! 設定パネルの view + click handler。 4 トリガ (Mouse / Right / Double / Key)
//! をタブで切り替え、 各 trigger の param を編集する。
//!
//! 左右 2 列:
//! - 左: 有効/無効、 タブ、 2D/3D、 数値 param (+/- ボタン)
//! - 右: プレビュー枠と、 見た目の選択 (形 / マテリアル / パレット)。
//!   選択肢はアイコン付きのボタンを並べて直接選ぶ (matcha の FX タブから移植)
//!
//! プレビュー枠そのものは空の箱で、 花火は main.rs がこの枠の上に重ねる
//! click-through の窓 ([`preview_rect`]) に描く。 drag slider を実装しない
//! ので click だけで全機能完結する。
//!
//! View 関数は HanabiFx の view() から設定パネル表示中のみ呼ばれる。 click
//! handler は HanabiFx::on_click から id プレフィクスで dispatch される。

use sabitori::{div, text, Color, Element, Px};

use crate::config::{Config, FxPalette, FxParams, FxRenderMode, FxShape};
use crate::fx_particle;
use crate::material::FxMaterial;

/// 現在表示中の trigger タブ。 view 構築側が main 構造体に持つ。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Trigger {
    Mouse,
    Right,
    Double,
    Key,
}

impl Trigger {
    /// タブの並び順。
    pub const ALL: [Trigger; 4] = [Trigger::Mouse, Trigger::Right, Trigger::Double, Trigger::Key];

    fn from_slug(slug: &str) -> Option<Trigger> {
        Trigger::ALL.into_iter().find(|t| t.id_slug() == slug)
    }

    pub fn label(self) -> &'static str {
        match self {
            Trigger::Mouse => "Mouse",
            Trigger::Right => "Right",
            Trigger::Double => "Double",
            Trigger::Key => "Key",
        }
    }
    pub fn id_slug(self) -> &'static str {
        match self {
            Trigger::Mouse => "mouse",
            Trigger::Right => "right",
            Trigger::Double => "double",
            Trigger::Key => "key",
        }
    }
    pub fn params(self, cfg: &Config) -> &FxParams {
        match self {
            Trigger::Mouse => &cfg.mouse,
            Trigger::Right => &cfg.right,
            Trigger::Double => &cfg.double,
            Trigger::Key => &cfg.key,
        }
    }
    pub fn params_mut(self, cfg: &mut Config) -> &mut FxParams {
        match self {
            Trigger::Mouse => &mut cfg.mouse,
            Trigger::Right => &mut cfg.right,
            Trigger::Double => &mut cfg.double,
            Trigger::Key => &mut cfg.key,
        }
    }
}

// ─────────────────────────────── レイアウト ───────────────────────────────
//
// プレビュー枠の位置は main.rs が窓を重ねるのに使うので、 flex に任せず
// 定数から絶対配置で決める (view と preview_rect が同じ定数を見る)。

const PANEL_W: f32 = 640.0;
const PANEL_H: f32 = 600.0;
const PAD: f32 = 16.0;
const COL_GAP: f32 = 16.0;
const LEFT_W: f32 = 300.0;
const RIGHT_X: f32 = PAD + LEFT_W + COL_GAP;
const RIGHT_W: f32 = PANEL_W - RIGHT_X - PAD;
const SECTION_LABEL_H: f32 = 18.0;
const SECTION_GAP: f32 = 12.0;
const PREVIEW_Y: f32 = PAD + SECTION_LABEL_H + 6.0;
const PREVIEW_H: f32 = 220.0;
const PICKER_Y: f32 = PREVIEW_Y + PREVIEW_H + SECTION_GAP;

/// 選択肢ボタンの間隔。
const PILL_GAP: f32 = 4.0;
const SHAPE_PILL: (f32, f32) = (32.0, 32.0);
const PALETTE_PILL: (f32, f32) = (52.0, 30.0);
const MATERIAL_COLS: usize = 4;
const MATERIAL_PILL_H: f32 = 24.0;
/// 選択肢アイコンの描画枠。
const ICON_W: f32 = 22.0;
const ICON_H: f32 = 18.0;
const SWATCH_DOT: f32 = 5.0;

const BG: Color = Color { r: 0.10, g: 0.10, b: 0.12, a: 0.95 };
const PANEL_BG: Color = Color { r: 0.14, g: 0.14, b: 0.16, a: 1.0 };
/// プレビュー枠の地。 花火が映えるよう他より暗く。
const PREVIEW_BG: Color = Color { r: 0.03, g: 0.03, b: 0.05, a: 1.0 };
const PREVIEW_HOVER_BG: Color = Color { r: 0.06, g: 0.06, b: 0.09, a: 1.0 };
const TEXT: Color = Color { r: 0.92, g: 0.92, b: 0.94, a: 1.0 };
const MUTED: Color = Color { r: 0.55, g: 0.55, b: 0.60, a: 1.0 };
const BTN_BG: Color = Color { r: 0.22, g: 0.22, b: 0.25, a: 1.0 };
const BTN_ACTIVE_BG: Color = Color { r: 0.30, g: 0.65, b: 0.45, a: 1.0 };
const BTN_HOVER_BG: Color = Color { r: 0.30, g: 0.30, b: 0.34, a: 1.0 };
const BTN_DISABLED_BG: Color = Color { r: 0.16, g: 0.16, b: 0.18, a: 1.0 };

/// プレビュー枠のクリック id。
pub const PREVIEW_ID: &str = "preview";

/// 数値 param 1 つぶんの仕様。 行の描画 (min/max でボタンを灰色にする、
/// 値を整形する) と [`handle_click`] の増減が同じ値を見るように 1 箇所へ
/// まとめてある — min/max/step が view 側と handler 側に散ると必ずズレる。
pub struct ParamSpec {
    /// 行ラベル。
    label: &'static str,
    /// ボタン id に埋める識別子 (`p-<trigger>-<field>-inc` など)。
    field: &'static str,
    min: f32,
    max: f32,
    step: f32,
    /// 表示桁数。 count だけ整数表示。
    decimals: usize,
}

/// 3D モードでだけ出す数値 param。
const PARAM_SPECS_3D: [ParamSpec; 5] = [
    ParamSpec { label: "Size", field: "size", min: 0.3, max: 3.0, step: 0.1, decimals: 1 },
    ParamSpec { label: "Opacity", field: "opacity", min: 0.1, max: 3.0, step: 0.1, decimals: 1 },
    ParamSpec { label: "Hue", field: "hue", min: 0.0, max: 1.0, step: 0.05, decimals: 2 },
    ParamSpec { label: "Glow", field: "glow", min: 0.0, max: 3.0, step: 0.1, decimals: 1 },
    ParamSpec { label: "White", field: "white", min: 0.0, max: 1.0, step: 0.1, decimals: 1 },
];

/// 表示順 = この配列の順。
const PARAM_SPECS: [ParamSpec; 6] = [
    ParamSpec { label: "Count", field: "count", min: 1.0, max: 50.0, step: 1.0, decimals: 0 },
    ParamSpec { label: "Speed", field: "speed", min: 50.0, max: 800.0, step: 25.0, decimals: 1 },
    ParamSpec { label: "Spread", field: "spread", min: 0.0, max: 360.0, step: 15.0, decimals: 1 },
    ParamSpec { label: "Gravity", field: "gravity", min: -500.0, max: 1500.0, step: 50.0, decimals: 1 },
    ParamSpec { label: "Lifetime", field: "lifetime", min: 0.1, max: 2.0, step: 0.05, decimals: 2 },
    ParamSpec { label: "Radius", field: "radius", min: 2.0, max: 18.0, step: 0.5, decimals: 1 },
];

/// 端に着いたかの判定に使う許容誤差。 step の積み重ねで min/max ぴったりに
/// ならない (0.2 + 0.1 * n) ので、 この幅で「もう端」 とみなす。
const EDGE_EPSILON: f32 = 1e-3;

impl ParamSpec {
    fn find(field: &str) -> Option<&'static ParamSpec> {
        PARAM_SPECS.iter().chain(PARAM_SPECS_3D.iter()).find(|s| s.field == field)
    }

    /// この見た目に効く項目か。 効かない行は出さない。
    fn applies_to(&self, material: FxMaterial) -> bool {
        match self.field {
            "hue" => material.hue_slot().is_some(),
            "glow" => material.glows(),
            "white" => material.shines(),
            _ => true,
        }
    }

    fn value(&self, p: &FxParams) -> f32 {
        match self.field {
            "count" => p.count as f32,
            "speed" => p.speed,
            "spread" => p.spread,
            "gravity" => p.gravity,
            "lifetime" => p.lifetime,
            "radius" => p.radius,
            "size" => p.size_3d,
            "opacity" => p.opacity_3d,
            "hue" => p.hue_3d,
            "glow" => p.glow_3d,
            "white" => p.white_3d,
            _ => 0.0,
        }
    }

    /// 行に出す文字列。 count だけ整数、 他は小数 1 桁。
    fn format(&self, value: f32) -> String {
        format!("{value:.*}", self.decimals)
    }

    /// `dir` (±1) 段ぶん動かして範囲内に丸める。
    fn nudge(&self, p: &mut FxParams, dir: f32) {
        let v = (self.value(p) + dir * self.step).clamp(self.min, self.max);
        match self.field {
            "count" => p.count = v.round() as u32,
            "speed" => p.speed = v,
            "spread" => p.spread = v,
            "gravity" => p.gravity = v,
            "lifetime" => p.lifetime = v,
            "radius" => p.radius = v,
            "size" => p.size_3d = v,
            "opacity" => p.opacity_3d = v,
            "hue" => p.hue_3d = v,
            "glow" => p.glow_3d = v,
            "white" => p.white_3d = v,
            _ => {}
        }
    }
}

pub fn panel_size() -> (f32, f32) {
    (PANEL_W, PANEL_H)
}

/// プレビュー枠の位置と大きさ (パネル左上からの論理 px)。 `(x, y, w, h)`。
pub fn preview_rect() -> (f32, f32, f32, f32) {
    (RIGHT_X, PREVIEW_Y, RIGHT_W, PREVIEW_H)
}

pub fn view(cfg: &Config, active: Trigger) -> Element {
    let p = active.params(cfg);
    div()
        .w(Px(PANEL_W))
        .h(Px(PANEL_H))
        .bg(BG)
        .children([
            left_column(cfg, active).pos(PAD, PAD),
            preview_header().pos(RIGHT_X, PAD),
            div()
                .id(PREVIEW_ID)
                .pos(RIGHT_X, PREVIEW_Y)
                .w(Px(RIGHT_W))
                .h(Px(PREVIEW_H))
                .bg(PREVIEW_BG)
                .rounded_px(8.0)
                .pressable(PREVIEW_HOVER_BG),
            pickers(p, active).pos(RIGHT_X, PICKER_Y),
        ])
}

fn left_column(cfg: &Config, active: Trigger) -> Element {
    let p = active.params(cfg);
    let slug = active.id_slug();
    let is_3d = p.render_mode == FxRenderMode::Effects3D;

    let tabs = div().flex_row().gap(4.0).children(
        Trigger::ALL.into_iter().map(|t| tab_button(t, t == active)).collect::<Vec<_>>(),
    );

    let mut rows: Vec<Element> = vec![labeled_row(
        "Mode",
        div().flex_row().gap(PILL_GAP).children(
            MODE_ORDER
                .into_iter()
                .map(|m| {
                    text_pill(
                        &format!("p-{slug}-mode-{}", mode_slug(m)),
                        mode_label(m),
                        p.render_mode == m,
                    )
                })
                .collect::<Vec<_>>(),
        ),
    )];
    // 粒の大きさ (radius) は 2D だけ。 3D は全体の大きさ (size) で変える。
    rows.extend(
        PARAM_SPECS
            .iter()
            .filter(|spec| !(is_3d && spec.field == "radius"))
            .map(|spec| param_row(spec, p, active)),
    );
    if is_3d {
        rows.extend(
            PARAM_SPECS_3D
                .iter()
                .filter(|spec| spec.applies_to(p.material))
                .map(|spec| param_row(spec, p, active)),
        );
    } else {
        rows.push(labeled_row("Twinkle", toggle_button(&format!("p-{slug}-twinkle"), p.twinkle)));
    }

    let footer = div().flex_row().gap(6.0).mt(Px(8.0)).children([
        action_button("reset", "Reset trigger"),
        action_button("done", "Done"),
        action_button("quit", "Quit"),
    ]);

    div().w(Px(LEFT_W)).flex_col().gap(10.0).children([
        text("hanabifx").font_size(18.0).color(TEXT),
        text("changes apply instantly").font_size(11.0).color(MUTED),
        labeled_row("Enabled", toggle_button("enabled", cfg.enabled)),
        tabs,
        div()
            .w_full()
            .bg(PANEL_BG)
            .rounded_px(8.0)
            .pl(Px(12.0))
            .pr(Px(12.0))
            .py(Px(12.0))
            .flex_col()
            .gap(8.0)
            .children(rows),
        footer,
    ])
}

fn preview_header() -> Element {
    div()
        .w(Px(RIGHT_W))
        .h(Px(SECTION_LABEL_H))
        .flex_row()
        .items_center()
        .justify_between()
        .children([
            text("Preview").font_size(13.0).color(TEXT),
            text("click to replay").font_size(11.0).color(MUTED),
        ])
}

/// プレビューの下に並べる見た目の選択。 2D は形、 3D はマテリアル。
/// パレットはどちらでも効く。
fn pickers(p: &FxParams, active: Trigger) -> Element {
    let slug = active.id_slug();
    let main_picker = match p.render_mode {
        FxRenderMode::Particles2D => section(
            "Shape",
            pill_row(SHAPE_ORDER.iter().map(|&s| {
                icon_pill(
                    &format!("p-{slug}-shape-{}", shape_slug(s)),
                    SHAPE_PILL,
                    p.shape == s,
                    shape_icon(s),
                )
            })),
        ),
        FxRenderMode::Effects3D => section("Material", material_grid(p.material, slug)),
    };
    let palette = section(
        "Palette",
        pill_row(PALETTE_ORDER.into_iter().map(|pal| {
            icon_pill(
                &format!("p-{slug}-palette-{}", palette_slug(pal)),
                PALETTE_PILL,
                p.palette == pal,
                palette_icon(pal),
            )
        })),
    );
    div().w(Px(RIGHT_W)).flex_col().gap(SECTION_GAP).children([main_picker, palette])
}

fn section(label: &str, body: Element) -> Element {
    div().w_full().flex_col().gap(6.0).children([
        text(label.to_string()).font_size(13.0).color(MUTED),
        body,
    ])
}

fn pill_row(pills: impl Iterator<Item = Element>) -> Element {
    div().flex_row().gap(PILL_GAP).children(pills.collect::<Vec<_>>())
}

/// 選べる 3D の見た目を MATERIAL_COLS 列の格子で。
fn material_grid(current: FxMaterial, slug: &str) -> Element {
    let pill_w = (RIGHT_W - PILL_GAP * (MATERIAL_COLS - 1) as f32) / MATERIAL_COLS as f32;
    let materials: Vec<FxMaterial> = FxMaterial::all().collect();
    let rows: Vec<Element> = materials
        .chunks(MATERIAL_COLS)
        .map(|chunk| {
            pill_row(chunk.iter().map(|&m| {
                div()
                    .id(format!("p-{slug}-material-{}", m.slug()))
                    .w(Px(pill_w))
                    .h(Px(MATERIAL_PILL_H))
                    .bg(if m == current { BTN_ACTIVE_BG } else { BTN_BG })
                    .rounded_px(5.0)
                    .flex_row()
                    .items_center()
                    .justify_center()
                    .child(text(m.label()).font_size(11.0).color(TEXT))
                    .pressable(BTN_HOVER_BG)
            }))
        })
        .collect();
    div().flex_col().gap(PILL_GAP).children(rows)
}

fn tab_button(t: Trigger, active: bool) -> Element {
    text_pill(&format!("tab-{}", t.id_slug()), t.label(), active)
}

/// 文字だけの選択ボタン (タブ / 2D・3D)。
fn text_pill(id: &str, label: &str, active: bool) -> Element {
    div()
        .id(id.to_string())
        .h(Px(28.0))
        .pl(Px(12.0))
        .pr(Px(12.0))
        .bg(if active { BTN_ACTIVE_BG } else { BTN_BG })
        .rounded_px(6.0)
        .flex_row()
        .items_center()
        .justify_center()
        .child(text(label.to_string()).font_size(12.0).color(TEXT))
        .pressable(BTN_HOVER_BG)
}

/// アイコン入りの選択ボタン (形 / パレット)。
fn icon_pill(id: &str, size: (f32, f32), active: bool, icon: Element) -> Element {
    div()
        .id(id.to_string())
        .w(Px(size.0))
        .h(Px(size.1))
        .bg(if active { BTN_ACTIVE_BG } else { BTN_BG })
        .rounded_px(6.0)
        .flex_row()
        .items_center()
        .justify_center()
        .child(icon)
        .pressable(BTN_HOVER_BG)
}

fn labeled_row(label: &str, control: Element) -> Element {
    div().flex_row().items_center().gap(8.0).children([
        text(label.to_string()).font_size(13.0).color(MUTED).w(Px(80.0)),
        control,
    ])
}

fn param_row(spec: &ParamSpec, p: &FxParams, active: Trigger) -> Element {
    let value = spec.value(p);
    let id_base = format!("p-{}-{}", active.id_slug(), spec.field);
    labeled_row(
        spec.label,
        div().flex_row().items_center().gap(8.0).children([
            small_button(&format!("{id_base}-dec"), "−", value > spec.min + EDGE_EPSILON),
            div()
                .w(Px(72.0))
                .flex_row()
                .justify_center()
                .child(text(spec.format(value)).font_size(13.0).color(TEXT)),
            small_button(&format!("{id_base}-inc"), "+", value < spec.max - EDGE_EPSILON),
        ]),
    )
}

fn small_button(id: &str, label: &str, enabled: bool) -> Element {
    let mut el = div()
        .id(id.to_string())
        .w(Px(28.0))
        .h(Px(24.0))
        .bg(if enabled { BTN_BG } else { BTN_DISABLED_BG })
        .rounded_px(5.0)
        .flex_row()
        .items_center()
        .justify_center()
        .child(text(label.to_string()).font_size(14.0).color(if enabled { TEXT } else { MUTED }));
    if enabled {
        el = el.pressable(BTN_HOVER_BG);
    }
    el
}

fn action_button(id: &str, label: &str) -> Element {
    text_pill(id, label, false)
}

fn toggle_button(id: &str, value: bool) -> Element {
    div()
        .id(id.to_string())
        .h(Px(24.0))
        .pl(Px(10.0))
        .pr(Px(10.0))
        .bg(if value { BTN_ACTIVE_BG } else { BTN_BG })
        .rounded_px(5.0)
        .flex_row()
        .items_center()
        .justify_center()
        .child(text(if value { "ON" } else { "OFF" }).font_size(12.0).color(TEXT))
        .pressable(BTN_HOVER_BG)
}

// ───────────────────────────── 選択肢のアイコン ─────────────────────────────
//
// 押す前に「何が起きるか」 が見えるよう、 各ボタンに小さな見本を焼く
// (matcha の FX タブから移植)。 形は実際の図形、 パレットは色の並び。

fn shape_icon(shape: FxShape) -> Element {
    let centered = |el: Element, w: f32, h: f32| {
        div().w(Px(ICON_W)).h(Px(ICON_H)).child(el.pos((ICON_W - w) / 2.0, (ICON_H - h) / 2.0))
    };
    let glyph = |ch: &str| {
        div()
            .w(Px(ICON_W))
            .h(Px(ICON_H))
            .flex_row()
            .items_center()
            .justify_center()
            .child(text(ch.to_string()).font_size(14.0).color(TEXT))
    };
    match shape {
        FxShape::Default => glyph("·"),
        FxShape::Disc => centered(div().w(Px(12.0)).h(Px(12.0)).rounded_px(6.0).bg(TEXT), 12.0, 12.0),
        FxShape::Square => centered(div().w(Px(11.0)).h(Px(11.0)).rounded_px(1.0).bg(TEXT), 11.0, 11.0),
        FxShape::Ring => centered(div().w(Px(12.0)).h(Px(12.0)).rounded_px(6.0).border(1.6, TEXT), 12.0, 12.0),
        FxShape::Triangle => glyph("▲"),
        FxShape::Star => glyph("★"),
        FxShape::Heart => glyph("♥"),
        // 「打った文字が飛ぶ」。 Aa だとラテン文字のラベルと紛れるので漢字。
        FxShape::Typed => glyph("字"),
    }
}

fn palette_icon(palette: FxPalette) -> Element {
    let dots: Vec<Element> = fx_particle::palette_swatch(palette)
        .into_iter()
        .map(|c| div().w(Px(SWATCH_DOT)).h(Px(SWATCH_DOT)).rounded_px(SWATCH_DOT / 2.0).bg(c))
        .collect();
    div()
        .w(Px(ICON_W))
        .h(Px(ICON_H))
        .flex_row()
        .items_center()
        .justify_center()
        .gap(2.0)
        .children(dots)
}

// ───────────────────────────── enum ⇔ id slug ─────────────────────────────
//
// ボタン id に enum の値を slug で埋める。 作る側 (view) と読む側
// (handle_click) が同じ順序表と slug 関数を見る。

const MODE_ORDER: [FxRenderMode; 2] = [FxRenderMode::Particles2D, FxRenderMode::Effects3D];

const SHAPE_ORDER: &[FxShape] = &[
    FxShape::Default,
    FxShape::Disc,
    FxShape::Square,
    FxShape::Ring,
    FxShape::Triangle,
    FxShape::Star,
    FxShape::Heart,
    #[cfg(not(feature = "app-store"))]
    FxShape::Typed,
];

const PALETTE_ORDER: [FxPalette; 5] = [
    FxPalette::Default,
    FxPalette::Mono,
    FxPalette::Pastel,
    FxPalette::Neon,
    FxPalette::Rainbow,
];

fn mode_slug(m: FxRenderMode) -> &'static str {
    match m {
        FxRenderMode::Particles2D => "2d",
        FxRenderMode::Effects3D => "3d",
    }
}

fn mode_label(m: FxRenderMode) -> &'static str {
    match m {
        FxRenderMode::Particles2D => "2D",
        FxRenderMode::Effects3D => "3D",
    }
}

fn shape_slug(s: FxShape) -> &'static str {
    match s {
        FxShape::Default => "default",
        FxShape::Disc => "disc",
        FxShape::Square => "square",
        FxShape::Ring => "ring",
        FxShape::Triangle => "triangle",
        FxShape::Star => "star",
        FxShape::Heart => "heart",
        FxShape::Typed => "typed",
    }
}

fn palette_slug(p: FxPalette) -> &'static str {
    match p {
        FxPalette::Default => "default",
        FxPalette::Mono => "mono",
        FxPalette::Pastel => "pastel",
        FxPalette::Neon => "neon",
        FxPalette::Rainbow => "rainbow",
    }
}

/// `order` の中から `slug_of(x) == slug` のものを探す。
fn find_by_slug<T: Copy>(order: &[T], slug: &str, slug_of: fn(T) -> &'static str) -> Option<T> {
    order.iter().copied().find(|x| slug_of(*x) == slug)
}

/// クリックされたボタン id を解釈して cfg を直接書き換え、 呼び出し側が
/// 引き受ける後始末を [`ClickEffect`] で返す。 id の形は
/// `tab-<trigger>` / `p-<trigger>-<field>[-<action>]` / `enabled` /
/// `preview` / `reset` / `done` / `quit` で、 知らない id は
/// [`ClickEffect::None`]。
pub fn handle_click(id: &str, cfg: &mut Config, active: Trigger) -> ClickEffect {
    if let Some(slug) = id.strip_prefix("tab-") {
        return Trigger::from_slug(slug).map_or(ClickEffect::None, ClickEffect::SwitchTab);
    }
    match id {
        "enabled" => {
            cfg.enabled = !cfg.enabled;
            return ClickEffect::Changed;
        }
        PREVIEW_ID => return ClickEffect::ReplayPreview,
        "quit" => return ClickEffect::Quit,
        "done" => return ClickEffect::HideSettings,
        "reset" => {
            *active.params_mut(cfg) = FxParams::default();
            return ClickEffect::Changed;
        }
        _ => {}
    }
    let Some(rest) = id.strip_prefix("p-") else {
        return ClickEffect::None;
    };
    // 形式: p-<trigger>-<field>-<action>
    // action は数値 param なら dec / inc、 選択肢なら選んだ値の slug。
    // 例: p-mouse-speed-inc / p-key-shape-star
    let mut parts = rest.splitn(3, '-');
    let trig = parts.next().and_then(Trigger::from_slug);
    let field = parts.next().unwrap_or("");
    let action = parts.next().unwrap_or("");
    let Some(trig) = trig else {
        return ClickEffect::None;
    };
    let p = trig.params_mut(cfg);
    match field {
        // twinkle だけは action を持たない ON/OFF トグル。
        "twinkle" => p.twinkle = !p.twinkle,
        "mode" => match find_by_slug(&MODE_ORDER, action, mode_slug) {
            Some(m) => p.render_mode = m,
            None => return ClickEffect::None,
        },
        "shape" => match find_by_slug(SHAPE_ORDER, action, shape_slug) {
            Some(s) => p.shape = s,
            None => return ClickEffect::None,
        },
        "palette" => match find_by_slug(&PALETTE_ORDER, action, palette_slug) {
            Some(pal) => p.palette = pal,
            None => return ClickEffect::None,
        },
        "material" => match FxMaterial::from_slug(action) {
            Some(m) => {
                // マテリアルの物理 (炎は昇る、 岩は落ちる…) に motion を
                // 合わせる。 同じものを押し直しただけなら、 手で詰めた
                // motion を消さないよう触らない。
                if p.material != m {
                    p.material = m;
                    m.apply_motion(p);
                }
            }
            None => return ClickEffect::None,
        },
        _ => {
            let dir = match action {
                "dec" => -1.0,
                "inc" => 1.0,
                _ => return ClickEffect::None,
            };
            match ParamSpec::find(field) {
                Some(spec) => spec.nudge(p, dir),
                None => return ClickEffect::None,
            }
        }
    }
    ClickEffect::Changed
}

#[must_use]
#[derive(Debug, PartialEq, Eq)]
pub enum ClickEffect {
    None,
    Changed,
    SwitchTab(Trigger),
    /// プレビューを今の設定で上げ直す。
    ReplayPreview,
    /// パネルを 1x1 click-through window に畳んで fx だけ走らせ続ける
    /// (実装の経緯は `HanabiFx::hide_settings_window` のコメント)。 再表示は
    /// メニューバーの花火アイコンから。
    HideSettings,
    Quit,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cfg() -> Config {
        Config::default()
    }

    #[test]
    fn タブ切替は_cfg_を触らずに_trigger_だけ返す() {
        let mut c = cfg();
        let before = c;
        assert_eq!(
            handle_click("tab-key", &mut c, Trigger::Mouse),
            ClickEffect::SwitchTab(Trigger::Key)
        );
        assert_eq!(c, before);
    }

    #[test]
    fn twinkle_トグルが効く() {
        // `p-<trigger>-twinkle` は action 部分を持たない id。 増減ボタンと
        // 同じ経路で弾かれていた (トグルが無反応だった) ことがある。
        let mut c = cfg();
        assert!(!c.mouse.twinkle);
        assert_eq!(
            handle_click("p-mouse-twinkle", &mut c, Trigger::Mouse),
            ClickEffect::Changed
        );
        assert!(c.mouse.twinkle);
        let _ = handle_click("p-mouse-twinkle", &mut c, Trigger::Mouse);
        assert!(!c.mouse.twinkle);
    }

    #[test]
    fn enabled_トグルが効く() {
        let mut c = cfg();
        assert!(c.enabled);
        assert_eq!(handle_click("enabled", &mut c, Trigger::Mouse), ClickEffect::Changed);
        assert!(!c.enabled);
    }

    #[test]
    fn 数値は_step_ぶん動いて範囲で止まる() {
        let mut c = cfg();
        let start = c.mouse.speed;
        let _ = handle_click("p-mouse-speed-inc", &mut c, Trigger::Mouse);
        assert_eq!(c.mouse.speed, start + 25.0);
        let _ = handle_click("p-mouse-speed-dec", &mut c, Trigger::Mouse);
        assert_eq!(c.mouse.speed, start);

        // 下限まで叩き切っても min を割らない。
        for _ in 0..100 {
            let _ = handle_click("p-mouse-count-dec", &mut c, Trigger::Mouse);
        }
        assert_eq!(c.mouse.count, 1);
        for _ in 0..100 {
            let _ = handle_click("p-mouse-count-inc", &mut c, Trigger::Mouse);
        }
        assert_eq!(c.mouse.count, 50);
    }

    #[test]
    fn id_の_trigger_が対象で_active_タブではない() {
        // タブは Mouse のまま key の行を叩く id を渡す → key 側が動く。
        let mut c = cfg();
        let (mouse_before, key_before) = (c.mouse, c.key);
        let _ = handle_click("p-key-radius-inc", &mut c, Trigger::Mouse);
        assert_eq!(c.mouse, mouse_before);
        assert_eq!(c.key.radius, key_before.radius + 0.5);
    }

    #[test]
    fn shape_と_palette_はボタンの値を直接選ぶ() {
        let mut c = cfg();
        assert_eq!(handle_click("p-mouse-shape-star", &mut c, Trigger::Mouse), ClickEffect::Changed);
        assert_eq!(c.mouse.shape, FxShape::Star);
        let _ = handle_click("p-mouse-palette-neon", &mut c, Trigger::Mouse);
        assert_eq!(c.mouse.palette, FxPalette::Neon);
    }

    #[test]
    fn 全選択肢の_slug_が往復する() {
        // view が作る id を handler が必ず読めること。
        for &s in SHAPE_ORDER {
            assert_eq!(find_by_slug(SHAPE_ORDER, shape_slug(s), shape_slug), Some(s));
        }
        for p in PALETTE_ORDER {
            assert_eq!(find_by_slug(&PALETTE_ORDER, palette_slug(p), palette_slug), Some(p));
        }
        for m in MODE_ORDER {
            assert_eq!(find_by_slug(&MODE_ORDER, mode_slug(m), mode_slug), Some(m));
        }
        for t in Trigger::ALL {
            assert_eq!(Trigger::from_slug(t.id_slug()), Some(t));
        }
    }

    #[test]
    fn reset_は_active_タブの_trigger_だけ戻す() {
        let mut c = cfg();
        let key_before = c.key;
        let _ = handle_click("p-mouse-speed-inc", &mut c, Trigger::Mouse);
        assert_ne!(c.mouse, FxParams::default());
        assert_eq!(handle_click("reset", &mut c, Trigger::Mouse), ClickEffect::Changed);
        assert_eq!(c.mouse, FxParams::default());
        assert_eq!(c.key, key_before, "他 trigger は巻き込まない");
    }

    #[test]
    fn 知らない_id_は何もしない() {
        let mut c = cfg();
        let before = c;
        for id in ["", "nope", "tab-nope", "p-nope-speed-inc", "p-mouse-nope-inc", "p-mouse-speed-sideways"] {
            assert_eq!(handle_click(id, &mut c, Trigger::Mouse), ClickEffect::None, "id={id}");
        }
        assert_eq!(c, before);
    }

    #[test]
    fn done_と_quit_は_cfg_を触らない() {
        let mut c = cfg();
        let before = c;
        assert_eq!(handle_click("done", &mut c, Trigger::Mouse), ClickEffect::HideSettings);
        assert_eq!(handle_click("quit", &mut c, Trigger::Mouse), ClickEffect::Quit);
        assert_eq!(c, before);
    }

    #[test]
    fn mode_は_2d_と_3d_を選ぶ() {
        let mut c = cfg();
        let _ = handle_click("p-mouse-mode-3d", &mut c, Trigger::Mouse);
        assert_eq!(c.mouse.render_mode, FxRenderMode::Effects3D);
        let _ = handle_click("p-mouse-mode-2d", &mut c, Trigger::Mouse);
        assert_eq!(c.mouse.render_mode, FxRenderMode::Particles2D);
    }

    #[test]
    fn material_は全部選べて動きも揃う() {
        for m in FxMaterial::all() {
            let mut c = cfg();
            // 今と同じ物を押しても変わらないので、 別の物から始める。
            c.mouse.material = if m == FxMaterial::Boom { FxMaterial::Spark } else { FxMaterial::Boom };
            let _ = handle_click(&format!("p-mouse-material-{}", m.slug()), &mut c, Trigger::Mouse);
            assert_eq!(c.mouse.material, m);
            let mut expected = c.mouse;
            m.apply_motion(&mut expected);
            assert_eq!(c.mouse, expected, "{}", m.label());
        }
    }

    #[test]
    fn 同じ_material_を押し直しても手で詰めた_motion_は残す() {
        let mut c = cfg();
        let _ = handle_click("p-mouse-material-boom", &mut c, Trigger::Mouse);
        let _ = handle_click("p-mouse-speed-inc", &mut c, Trigger::Mouse);
        let tuned = c.mouse.speed;
        let _ = handle_click("p-mouse-material-boom", &mut c, Trigger::Mouse);
        assert_eq!(c.mouse.speed, tuned);
    }

    #[test]
    fn 知らない選択肢は無視する() {
        let mut c = cfg();
        let before = c;
        for id in ["p-mouse-material-", "p-mouse-material-27", "p-mouse-material-x", "p-mouse-shape-nope", "p-mouse-mode-4d"] {
            assert_eq!(handle_click(id, &mut c, Trigger::Mouse), ClickEffect::None, "id={id}");
        }
        assert_eq!(c, before);
    }

    #[test]
    fn プレビュー枠のクリックは上げ直し() {
        let mut c = cfg();
        let before = c;
        assert_eq!(handle_click(PREVIEW_ID, &mut c, Trigger::Mouse), ClickEffect::ReplayPreview);
        assert_eq!(c, before);
    }

    /// id 付き要素の `(id, x, y, w, h)`。 2D / 3D 両方の画面で。
    fn laid_out_ids() -> Vec<(String, f32, f32, f32, f32)> {
        let mut c = cfg();
        let mut out = Vec::new();
        for mode in MODE_ORDER {
            // 3D は稲妻で (行数が一番多い)。
            c.mouse.render_mode = mode;
            c.mouse.material = FxMaterial::LIGHTNING;
            let built = sabitori::testing::layout(&view(&c, Trigger::Mouse), PANEL_W, PANEL_H);
            out.extend(built.hit_regions.iter().filter_map(|r| {
                let id = r.id.clone()?;
                Some((id, r.rect.origin.x, r.rect.origin.y, r.rect.size.width, r.rect.size.height))
            }));
        }
        out
    }

    #[test]
    fn プレビュー枠は_preview_rect_の位置に出る() {
        // main.rs はこの矩形に窓を重ねる。 view とずれると花火が枠の外に出る。
        let (x, y, w, h) = preview_rect();
        let ids = laid_out_ids();
        let found = ids.iter().find(|(id, ..)| id == PREVIEW_ID).expect("preview 枠がある");
        assert_eq!((found.1, found.2, found.3, found.4), (x, y, w, h));
    }

    #[test]
    fn 全ボタンがパネルの内側に収まる() {
        for (id, x, y, w, h) in laid_out_ids() {
            assert!(x >= 0.0 && y >= 0.0, "{id} が左上にはみ出す");
            assert!(x + w <= PANEL_W + EDGE_EPSILON, "{id} が右にはみ出す ({})", x + w);
            assert!(y + h <= PANEL_H + EDGE_EPSILON, "{id} が下にはみ出す ({})", y + h);
        }
    }

    #[test]
    fn 左右の列は重ならない() {
        for (id, x, _, w, _) in laid_out_ids() {
            let in_left = x + w <= PAD + LEFT_W + EDGE_EPSILON;
            let in_right = x >= RIGHT_X - EDGE_EPSILON;
            assert!(in_left || in_right, "{id} が列の境目をまたぐ");
        }
    }

    #[test]
    fn マテリアルは全部ボタンになる() {
        let ids = laid_out_ids();
        for m in FxMaterial::all() {
            let id = format!("p-mouse-material-{}", m.slug());
            assert!(ids.iter().any(|(x, ..)| *x == id), "{id}");
        }
    }

    #[test]
    fn その見た目に効く項目だけ行を出す() {
        let rows = |material| {
            let mut c = cfg();
            c.key.render_mode = FxRenderMode::Effects3D;
            c.key.material = material;
            let built = sabitori::testing::layout(&view(&c, Trigger::Key), PANEL_W, PANEL_H);
            let ids: Vec<String> = built.hit_regions.iter().filter_map(|r| r.id.clone()).collect();
            ["size", "opacity", "hue", "glow", "white"].map(|f| ids.contains(&format!("p-key-{f}-inc")))
        };
        assert_eq!(rows(FxMaterial::Hanabi), [true, true, false, true, true]);
        assert_eq!(rows(FxMaterial::LIGHTNING), [true; 5]);
        assert_eq!(rows(FxMaterial::Spark), [true; 5]);
        assert_eq!(rows(FxMaterial::Boom), [true, true, false, false, true]);
        assert_eq!(rows(FxMaterial::WATER), [true, true, false, false, false]);
    }

    #[test]
    fn _3d_の数値も範囲で止まる() {
        let mut c = cfg();
        for _ in 0..100 {
            let _ = handle_click("p-mouse-hue-inc", &mut c, Trigger::Mouse);
            let _ = handle_click("p-mouse-opacity-dec", &mut c, Trigger::Mouse);
        }
        assert_eq!(c.mouse.hue_3d, 1.0);
        assert!((c.mouse.opacity_3d - 0.1).abs() < 1e-4);
    }

    #[test]
    fn 表示は_count_だけ整数で他は小数1桁() {
        let count = ParamSpec::find("count").unwrap();
        let speed = ParamSpec::find("speed").unwrap();
        assert_eq!(count.format(12.0), "12");
        assert_eq!(speed.format(350.0), "350.0");
        assert_eq!(speed.format(0.85), "0.9");
    }

    #[test]
    fn 全_param_spec_が_view_の行と_handler_の両方から引ける() {
        for spec in PARAM_SPECS.iter().chain(PARAM_SPECS_3D.iter()) {
            assert!(ParamSpec::find(spec.field).is_some(), "{}", spec.field);
            let mut p = FxParams::default();
            // min/max の内側にある値から 1 段動かせば必ず値が変わる。
            spec.nudge(&mut p, 1.0);
            spec.nudge(&mut p, -1.0);
            assert!(spec.value(&p) >= spec.min && spec.value(&p) <= spec.max, "{}", spec.field);
        }
    }
}
