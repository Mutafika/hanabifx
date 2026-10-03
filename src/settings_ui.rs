//! 設定パネルの view + click handler。 4 トリガ (Mouse / Right / Double / Key)
//! を タブで切り替え、 各 trigger の 9 param を +/- ボタン (数値) や ◀▶ ボタン
//! (enum) で編集する。 drag slider を実装しないので click だけで全機能完結する
//! 構造。 派手さは無いが配線が極端に単純。
//!
//! View 関数は HanabiFx の view() から `--edit` モード時のみ呼ばれる。 click
//! handler は HanabiFx::on_click から id プレフィクスで dispatch される。

use sabitori::{div, text, Color, Element, Px};

use crate::config::{Config, FxPalette, FxParams, FxRenderMode, FxShape};
use crate::fx_3d;

/// 現在表示中の trigger タブ。 view 構築側が main 構造体に持つ。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Trigger {
    Mouse,
    Right,
    Double,
    Key,
}

impl Trigger {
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

const PANEL_W: f32 = 360.0;
const PANEL_H: f32 = 600.0;
const BG: Color = Color { r: 0.10, g: 0.10, b: 0.12, a: 0.95 };
const PANEL_BG: Color = Color { r: 0.14, g: 0.14, b: 0.16, a: 1.0 };
const TEXT: Color = Color { r: 0.92, g: 0.92, b: 0.94, a: 1.0 };
const MUTED: Color = Color { r: 0.55, g: 0.55, b: 0.60, a: 1.0 };
const ACCENT: Color = Color { r: 0.45, g: 0.85, b: 0.55, a: 1.0 };
const BTN_BG: Color = Color { r: 0.22, g: 0.22, b: 0.25, a: 1.0 };
const BTN_ACTIVE_BG: Color = Color { r: 0.30, g: 0.65, b: 0.45, a: 1.0 };
const BTN_HOVER_BG: Color = Color { r: 0.30, g: 0.30, b: 0.34, a: 1.0 };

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
const PARAM_SPECS_3D: [ParamSpec; 2] = [
    ParamSpec { label: "Opacity", field: "opacity", min: 0.1, max: 3.0, step: 0.1, decimals: 1 },
    ParamSpec { label: "Hue", field: "hue", min: 0.0, max: 1.0, step: 0.05, decimals: 2 },
];

/// 表示順 = この配列の順。
const PARAM_SPECS: [ParamSpec; 6] = [
    ParamSpec { label: "Count", field: "count", min: 1.0, max: 50.0, step: 1.0, decimals: 0 },
    ParamSpec { label: "Speed", field: "speed", min: 50.0, max: 800.0, step: 25.0, decimals: 1 },
    ParamSpec { label: "Spread", field: "spread", min: 0.0, max: 360.0, step: 15.0, decimals: 1 },
    ParamSpec { label: "Gravity", field: "gravity", min: -500.0, max: 1500.0, step: 50.0, decimals: 1 },
    ParamSpec { label: "Lifetime", field: "lifetime", min: 0.2, max: 3.0, step: 0.1, decimals: 1 },
    ParamSpec { label: "Radius", field: "radius", min: 2.0, max: 18.0, step: 0.5, decimals: 1 },
];

/// 端に着いたかの判定に使う許容誤差。 step の積み重ねで min/max ぴったりに
/// ならない (0.2 + 0.1 * n) ので、 この幅で「もう端」 とみなす。
const EDGE_EPSILON: f32 = 1e-3;

impl ParamSpec {
    fn find(field: &str) -> Option<&'static ParamSpec> {
        PARAM_SPECS.iter().chain(PARAM_SPECS_3D.iter()).find(|s| s.field == field)
    }

    fn value(&self, p: &FxParams) -> f32 {
        match self.field {
            "count" => p.count as f32,
            "speed" => p.speed,
            "spread" => p.spread,
            "gravity" => p.gravity,
            "lifetime" => p.lifetime,
            "radius" => p.radius,
            "opacity" => p.opacity_3d,
            "hue" => p.hue_3d,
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
            "opacity" => p.opacity_3d = v,
            "hue" => p.hue_3d = v,
            _ => {}
        }
    }
}

pub fn panel_size() -> (f32, f32) {
    (PANEL_W, PANEL_H)
}

pub fn view(cfg: &Config, active: Trigger) -> Element {
    let p = active.params(cfg);

    let tabs = div().flex_row().gap(4.0).children(
        [Trigger::Mouse, Trigger::Right, Trigger::Double, Trigger::Key]
            .into_iter()
            .map(|t| tab_button(t, t == active))
            .collect::<Vec<_>>(),
    );

    let enabled_row = div()
        .flex_row()
        .items_center()
        .gap(8.0)
        .children([
            text("Enabled").font_size(13.0).color(MUTED).w(Px(70.0)),
            toggle_button("enabled", cfg.enabled),
        ]);

    let is_3d = p.render_mode == FxRenderMode::Effects3D;
    let mut rows: Vec<Element> = vec![enum_row(
        "Mode",
        mode_label(p.render_mode),
        &format!("p-{}-mode", active.id_slug()),
    )];
    if is_3d {
        rows.push(enum_row(
            "Material",
            material_label(p.material_index),
            &format!("p-{}-material", active.id_slug()),
        ));
    }
    // 3D は radius を使わない (unit sphere 固定)。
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
                .filter(|spec| spec.field != "hue" || fx_3d::material_has_hue(p.material_index))
                .map(|spec| param_row(spec, p, active)),
        );
    } else {
        rows.push(twinkle_row(p.twinkle, active));
        rows.push(shape_row(p.shape, active));
    }
    rows.push(palette_row(p.palette, active));

    let footer = div()
        .flex_row()
        .gap(6.0)
        .mt(Px(8.0))
        .children([
            action_button("reset", "Reset trigger"),
            action_button("done", "Done"),
            action_button("quit", "Quit"),
        ]);

    div()
        .w(Px(PANEL_W))
        .h(Px(PANEL_H))
        .bg(BG)
        .child(
            div()
                .w_full()
                .h_full()
                .pl(Px(16.0)).pr(Px(16.0))
                .py(Px(16.0))
                .flex_col()
                .gap(10.0)
                .children([
                    text("hanabifx").font_size(18.0).color(TEXT),
                    text("press keys / click to preview")
                        .font_size(11.0)
                        .color(MUTED),
                    enabled_row,
                    tabs,
                    div()
                        .w_full()
                        .bg(PANEL_BG)
                        .rounded_px(8.0)
                        .pl(Px(12.0)).pr(Px(12.0))
                        .py(Px(12.0))
                        .flex_col()
                        .gap(8.0)
                        .children(rows),
                    footer,
                ]),
        )
}

fn tab_button(t: Trigger, active: bool) -> Element {
    let bg = if active { BTN_ACTIVE_BG } else { BTN_BG };
    div()
        .id(format!("tab-{}", t.id_slug()))
        .h(Px(28.0))
        .pl(Px(12.0)).pr(Px(12.0))
        .bg(bg)
        .rounded_px(6.0)
        .flex_row()
        .items_center()
        .justify_center()
        .child(text(t.label()).font_size(12.0).color(TEXT))
        .pressable(BTN_HOVER_BG)
}

fn param_row(spec: &ParamSpec, p: &FxParams, active: Trigger) -> Element {
    let value = spec.value(p);
    let id_base = format!("p-{}-{}", active.id_slug(), spec.field);
    row_layout(
        spec.label,
        spec.format(value),
        value > spec.min + EDGE_EPSILON,
        value < spec.max - EDGE_EPSILON,
        &id_base,
    )
}

fn row_layout(
    label: &str,
    value_str: String,
    can_dec: bool,
    can_inc: bool,
    id_base: &str,
) -> Element {
    div()
        .flex_row()
        .items_center()
        .gap(8.0)
        .children([
            text(label.to_string()).font_size(13.0).color(MUTED).w(Px(80.0)),
            small_button(&format!("{id_base}-dec"), "−", can_dec),
            div()
                .w(Px(72.0))
                .flex_row()
                .justify_center()
                .child(text(value_str).font_size(13.0).color(TEXT)),
            small_button(&format!("{id_base}-inc"), "+", can_inc),
        ])
}

fn twinkle_row(value: bool, active: Trigger) -> Element {
    div()
        .flex_row()
        .items_center()
        .gap(8.0)
        .children([
            text("Twinkle").font_size(13.0).color(MUTED).w(Px(80.0)),
            toggle_button(&format!("p-{}-twinkle", active.id_slug()), value),
        ])
}

fn shape_row(value: FxShape, active: Trigger) -> Element {
    let id_base = format!("p-{}-shape", active.id_slug());
    enum_row(
        "Shape",
        shape_label(value),
        &id_base,
    )
}

fn palette_row(value: FxPalette, active: Trigger) -> Element {
    let id_base = format!("p-{}-palette", active.id_slug());
    enum_row(
        "Palette",
        palette_label(value),
        &id_base,
    )
}

fn enum_row(label: &str, value_label: &'static str, id_base: &str) -> Element {
    div()
        .flex_row()
        .items_center()
        .gap(8.0)
        .children([
            text(label.to_string()).font_size(13.0).color(MUTED).w(Px(80.0)),
            small_button(&format!("{id_base}-prev"), "◀", true),
            div()
                .w(Px(80.0))
                .flex_row()
                .justify_center()
                .child(text(value_label).font_size(12.0).color(ACCENT)),
            small_button(&format!("{id_base}-next"), "▶", true),
        ])
}

fn small_button(id: &str, label: &str, enabled: bool) -> Element {
    let bg = if enabled { BTN_BG } else { Color { r: 0.16, g: 0.16, b: 0.18, a: 1.0 } };
    let fg = if enabled { TEXT } else { MUTED };
    let mut el = div()
        .id(id.to_string())
        .w(Px(28.0))
        .h(Px(24.0))
        .bg(bg)
        .rounded_px(5.0)
        .flex_row()
        .items_center()
        .justify_center()
        .child(text(label.to_string()).font_size(14.0).color(fg));
    if enabled {
        el = el.pressable(BTN_HOVER_BG);
    }
    el
}

fn action_button(id: &str, label: &str) -> Element {
    div()
        .id(id.to_string())
        .h(Px(28.0))
        .pl(Px(12.0)).pr(Px(12.0))
        .bg(BTN_BG)
        .rounded_px(6.0)
        .flex_row()
        .items_center()
        .justify_center()
        .child(text(label.to_string()).font_size(12.0).color(TEXT))
        .pressable(BTN_HOVER_BG)
}

fn toggle_button(id: &str, value: bool) -> Element {
    let bg = if value { BTN_ACTIVE_BG } else { BTN_BG };
    let label = if value { "ON" } else { "OFF" };
    div()
        .id(id.to_string())
        .h(Px(24.0))
        .pl(Px(10.0)).pr(Px(10.0))
        .bg(bg)
        .rounded_px(5.0)
        .flex_row()
        .items_center()
        .justify_center()
        .child(text(label.to_string()).font_size(12.0).color(TEXT))
        .pressable(BTN_HOVER_BG)
}

fn shape_label(s: FxShape) -> &'static str {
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

fn mode_label(m: FxRenderMode) -> &'static str {
    match m {
        FxRenderMode::Particles2D => "2D",
        FxRenderMode::Effects3D => "3D",
    }
}

/// murakumo のマテリアル名。 最後の 1 枠は hanabifx 側の複合 Boom。
fn material_label(idx: u32) -> &'static str {
    let i = idx as usize;
    if i == fx_3d::COMBO_BOOM {
        fx_3d::COMBO_BOOM_NAME
    } else {
        murakumo::MATERIAL_NAMES.get(i).copied().unwrap_or("?")
    }
}

/// 選べるマテリアル数 (murakumo 全部 + Boom)。
const MATERIAL_CHOICES: u32 = fx_3d::COMBO_BOOM as u32 + 1;

const MODE_ORDER: [FxRenderMode; 2] = [FxRenderMode::Particles2D, FxRenderMode::Effects3D];

fn palette_label(p: FxPalette) -> &'static str {
    match p {
        FxPalette::Default => "default",
        FxPalette::Mono => "mono",
        FxPalette::Pastel => "pastel",
        FxPalette::Neon => "neon",
        FxPalette::Rainbow => "rainbow",
    }
}

const SHAPE_ORDER: [FxShape; 8] = [
    FxShape::Default,
    FxShape::Disc,
    FxShape::Square,
    FxShape::Ring,
    FxShape::Triangle,
    FxShape::Star,
    FxShape::Heart,
    FxShape::Typed,
];

const PALETTE_ORDER: [FxPalette; 5] = [
    FxPalette::Default,
    FxPalette::Mono,
    FxPalette::Pastel,
    FxPalette::Neon,
    FxPalette::Rainbow,
];

fn cycle<T: Copy + PartialEq>(order: &[T], current: T, dir: i32) -> T {
    let n = order.len() as i32;
    let idx = order.iter().position(|x| *x == current).unwrap_or(0) as i32;
    let next = (idx + dir).rem_euclid(n) as usize;
    order[next]
}

/// クリックされたボタン id を解釈して cfg を直接書き換え、 呼び出し側が
/// 引き受ける後始末を [`ClickEffect`] で返す。 id の形は
/// `tab-<trigger>` / `p-<trigger>-<field>[-<action>]` / `enabled` /
/// `reset` / `done` / `quit` の 6 種で、 知らない id は
/// [`ClickEffect::None`]。
pub fn handle_click(id: &str, cfg: &mut Config, active: Trigger) -> ClickEffect {
    // タブ切替
    if let Some(slug) = id.strip_prefix("tab-") {
        let t = match slug {
            "mouse" => Trigger::Mouse,
            "right" => Trigger::Right,
            "double" => Trigger::Double,
            "key" => Trigger::Key,
            _ => return ClickEffect::None,
        };
        return ClickEffect::SwitchTab(t);
    }
    if id == "enabled" {
        cfg.enabled = !cfg.enabled;
        return ClickEffect::Changed;
    }
    if id == "quit" {
        return ClickEffect::Quit;
    }
    if id == "done" {
        return ClickEffect::HideSettings;
    }
    if id == "reset" {
        *active.params_mut(cfg) = FxParams::default();
        return ClickEffect::Changed;
    }
    if let Some(rest) = id.strip_prefix("p-") {
        // 形式: p-<trigger>-<field>-<dec|inc|prev|next>
        // 例: p-mouse-speed-inc
        let mut parts = rest.splitn(3, '-');
        let trig_slug = parts.next().unwrap_or("");
        let field = parts.next().unwrap_or("");
        let action = parts.next().unwrap_or("");
        let trig = match trig_slug {
            "mouse" => Trigger::Mouse,
            "right" => Trigger::Right,
            "double" => Trigger::Double,
            "key" => Trigger::Key,
            _ => return ClickEffect::None,
        };
        let p = trig.params_mut(cfg);
        // twinkle だけは増減ではなく ON/OFF トグルで、 id も
        // `p-<trigger>-twinkle` で終わる (action 部分を持たない)。
        if field == "twinkle" {
            p.twinkle = !p.twinkle;
            return ClickEffect::Changed;
        }
        let dir: f32 = match action {
            "dec" | "prev" => -1.0,
            "inc" | "next" => 1.0,
            _ => return ClickEffect::None,
        };
        match field {
            "mode" => p.render_mode = cycle(&MODE_ORDER, p.render_mode, dir as i32),
            "material" => {
                let next = (p.material_index as i32 + dir as i32).rem_euclid(MATERIAL_CHOICES as i32) as u32;
                p.material_index = next;
                // マテリアルの物理 (炎は昇る、 岩は落ちる…) に motion を合わせる。
                fx_3d::apply_material_preset(p, next as usize);
            }
            "shape" => p.shape = cycle(&SHAPE_ORDER, p.shape, dir as i32),
            "palette" => p.palette = cycle(&PALETTE_ORDER, p.palette, dir as i32),
            _ => match ParamSpec::find(field) {
                Some(spec) => spec.nudge(p, dir),
                None => return ClickEffect::None,
            },
        }
        return ClickEffect::Changed;
    }
    ClickEffect::None
}

#[must_use]
#[derive(Debug, PartialEq, Eq)]
pub enum ClickEffect {
    None,
    Changed,
    SwitchTab(Trigger),
    /// パネルを 1x1 click-through window に畳んで fx だけ走らせ続ける
    /// (実装の経緯は `HanabiFx::hide_settings_window` のコメント)。 再表示の
    /// UI は持たないので、 また編集したい時は Quit → `--edit` で再起動。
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
        let mouse_before = c.mouse;
        let _ = handle_click("p-key-radius-inc", &mut c, Trigger::Mouse);
        assert_eq!(c.mouse, mouse_before);
        assert_eq!(c.key.radius, 7.5);
    }

    #[test]
    fn shape_と_palette_は巡回する() {
        let mut c = cfg();
        let _ = handle_click("p-mouse-shape-prev", &mut c, Trigger::Mouse);
        assert_eq!(c.mouse.shape, *SHAPE_ORDER.last().unwrap(), "先頭から prev で末尾へ回る");
        let _ = handle_click("p-mouse-shape-next", &mut c, Trigger::Mouse);
        assert_eq!(c.mouse.shape, SHAPE_ORDER[0]);
        let _ = handle_click("p-mouse-palette-next", &mut c, Trigger::Mouse);
        assert_eq!(c.mouse.palette, PALETTE_ORDER[1]);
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
    fn mode_は_2d_と_3d_を行き来する() {
        let mut c = cfg();
        let _ = handle_click("p-mouse-mode-next", &mut c, Trigger::Mouse);
        assert_eq!(c.mouse.render_mode, FxRenderMode::Effects3D);
        let _ = handle_click("p-mouse-mode-next", &mut c, Trigger::Mouse);
        assert_eq!(c.mouse.render_mode, FxRenderMode::Particles2D);
    }

    #[test]
    fn material_は_boom_込みで巡回して_preset_を当てる() {
        let mut c = cfg();
        c.mouse.material_index = 0;
        let _ = handle_click("p-mouse-material-prev", &mut c, Trigger::Mouse);
        assert_eq!(c.mouse.material_index as usize, fx_3d::COMBO_BOOM, "先頭から prev で Boom へ");
        assert_eq!(material_label(c.mouse.material_index), "Boom");
        let _ = handle_click("p-mouse-material-next", &mut c, Trigger::Mouse);
        assert_eq!(c.mouse.material_index, 0);
        let (speed, gravity, lifetime) = fx_3d::MATERIAL_PRESETS[0];
        assert_eq!((c.mouse.speed, c.mouse.gravity, c.mouse.lifetime), (speed, gravity, lifetime));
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
