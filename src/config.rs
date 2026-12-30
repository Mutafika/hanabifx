//! hanabifx の永続設定 + 各 fx event の motion/shape/palette。
//!
//! 設定は `~/Library/Application Support/hanabifx/config.toml` に置く (`dirs::config_dir()`、 macOS ではここ)。
//! ファイルが無ければ Default を書き出して起動する。 編集後の live 反映は
//! v0 未対応 — 再起動で読み直す。 各トリガは `render_mode` で 2D 粒子か
//! 3D (murakumo マテリアル) かを選べる。 3D 用フィールドは matcha の
//! `[fx]` と同じ名前・既定値なので、 matcha の設定をそのまま移せる。

use crate::material::FxMaterial;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

/// トリガ別 motion + shape + palette。 各トリガが独立な FxParams を持つので
/// 「クリックは Mono の Disc、 キーは 3D の Bubble」 のように混在可能。
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct FxParams {
    /// 1 burst あたりの粒子数。 1..=50。
    #[serde(default = "default_count")]
    pub count: u32,
    /// 初速の大きさ (px/s)。 50..=800。
    #[serde(default = "default_speed")]
    pub speed: f32,
    /// spawn 方向の cone 幅 (度)。 0 = 全粒子が同方向 (真上)、 360 = 円周方向に散る。
    #[serde(default = "default_spread")]
    pub spread: f32,
    /// 重力加速度 (px/s²)。 負 = bubble、 0 = drift、 正 = fall。 -500..=1500。
    #[serde(default = "default_gravity")]
    pub gravity: f32,
    /// 寿命 (秒)。 0.2..=3.0。
    #[serde(default = "default_lifetime")]
    pub lifetime: f32,
    /// 基本半径 (px)。 spawn 時に jitter が乗るので単一値でも variation が出る。 2..=18。
    #[serde(default = "default_radius")]
    pub radius: f32,
    /// 線形 fade に sin alpha pulse を重ねる。 true で sparkle 風になる。
    #[serde(default)]
    pub twinkle: bool,
    /// 粒子形状 override。
    #[serde(default)]
    pub shape: FxShape,
    /// パレット override。
    #[serde(default)]
    pub palette: FxPalette,
    /// 2D 粒子か 3D マテリアルか。 トリガごとに独立。
    #[serde(default)]
    pub render_mode: FxRenderMode,
    /// 3D のみ: 見た目の名前 ("hanabi" / "bubble" / "boom" …)。 昔の
    /// `material_index = <番号>` も読む (matcha の設定もこの形)。
    #[serde(default, alias = "material_index")]
    pub material: FxMaterial,
    /// 3D のみ: 全体の大きさ (1 = 等倍)。 出した所を中心に、 広がりも太さもまとめて変わる。
    #[serde(default = "default_size_3d")]
    pub size_3d: f32,
    /// 3D のみ: burst の alpha 倍率 (0.1..=3.0)。 Bubble / Glass のような
    /// 半透明マテリアルを背景に負けないよう持ち上げる用。
    #[serde(default = "default_opacity_3d")]
    pub opacity_3d: f32,
    /// 3D のみ: マテリアルの Hue param (0..=1)。 Hue を持たない
    /// マテリアルでは無視される。
    #[serde(default = "default_hue_3d")]
    pub hue_3d: f32,
    /// 花火のみ: 光の周りのにじみ (0 = なし、 1 = 既定)。
    #[serde(default = "default_glow_3d")]
    pub glow_3d: f32,
    /// 花火のみ: 強い光がどれだけ白く飛ぶか (0 = 色のまま、 1 = 写真のように白い)。
    #[serde(default = "default_white_3d")]
    pub white_3d: f32,
}

fn default_count() -> u32 {
    12
}
fn default_speed() -> f32 {
    350.0
}
fn default_spread() -> f32 {
    360.0
}
fn default_gravity() -> f32 {
    900.0
}
/// 次の一打までに消える短さ。
fn default_lifetime() -> f32 {
    0.4
}
fn default_radius() -> f32 {
    6.0
}
fn default_size_3d() -> f32 {
    1.0
}
fn default_opacity_3d() -> f32 {
    1.8
}
fn default_hue_3d() -> f32 {
    0.6
}
fn default_glow_3d() -> f32 {
    1.0
}
fn default_white_3d() -> f32 {
    0.3
}

impl Default for FxParams {
    fn default() -> Self {
        Self {
            count: default_count(),
            speed: default_speed(),
            spread: default_spread(),
            gravity: default_gravity(),
            lifetime: default_lifetime(),
            radius: default_radius(),
            twinkle: false,
            shape: FxShape::default(),
            palette: FxPalette::default(),
            render_mode: FxRenderMode::default(),
            material: FxMaterial::default(),
            size_3d: default_size_3d(),
            opacity_3d: default_opacity_3d(),
            hue_3d: default_hue_3d(),
            glow_3d: default_glow_3d(),
            white_3d: default_white_3d(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "kebab-case")]
pub enum FxRenderMode {
    #[default]
    Particles2D,
    Effects3D,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "kebab-case")]
pub enum FxShape {
    #[default]
    Default,
    Disc,
    Square,
    Ring,
    Triangle,
    Star,
    Heart,
    /// Key burst 用 — 押された文字をグリフ粒子としてばら撒く。 マウスは
    /// 文字を持たないので fallback して Disc になる。 `app-store` 版では選べず、
    /// 設定ファイルに書いても文字を読まないので Disc になる。
    Typed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "kebab-case")]
pub enum FxPalette {
    #[default]
    Default,
    /// 全粒子白。 どんな背景でもうっすら光る。
    Mono,
    /// くすんだパステル 5 色。
    Pastel,
    /// 飽和した electric neon 5 色。
    Neon,
    /// 粒子 index で hue がスライドする虹色。
    Rainbow,
}

/// トップレベル設定。 4 つのトリガ (mouse / right / double / key) が
/// それぞれ独立な FxParams を持つ。
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Config {
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default)]
    pub mouse: FxParams,
    #[serde(default = "default_right_params")]
    pub right: FxParams,
    #[serde(default = "default_double_params")]
    pub double: FxParams,
    #[serde(default = "default_key_params")]
    pub key: FxParams,
}

fn default_true() -> bool {
    true
}

/// 右クリック用デフォルト: motion は左クリックと同じで palette だけ neon。
fn default_right_params() -> FxParams {
    FxParams {
        palette: FxPalette::Neon,
        ..FxParams::default()
    }
}

/// ダブルクリック用デフォルト: 単発より派手に (数・初速・粒を増やして twinkle)。
fn default_double_params() -> FxParams {
    FxParams {
        count: 20,
        speed: 500.0,
        radius: 8.0,
        twinkle: true,
        ..FxParams::default()
    }
}

/// Key 用デフォルト: 3D の Spark を小さめに。 押した文字を画面に出す Typed は
/// 打鍵内容 (パスワード等) が映り得るので既定にはせず、 ユーザが選んだ時だけ。
fn default_key_params() -> FxParams {
    let mut p = FxParams {
        count: 4,
        size_3d: 0.5,
        render_mode: FxRenderMode::Effects3D,
        ..FxParams::default()
    };
    p.material.apply_motion(&mut p);
    p
}

impl Default for Config {
    fn default() -> Self {
        Self {
            enabled: default_true(),
            mouse: FxParams::default(),
            right: default_right_params(),
            double: default_double_params(),
            key: default_key_params(),
        }
    }
}

impl Config {
    /// `~/Library/Application Support/hanabifx/config.toml` を読む。 存在しなければ Default を
    /// 書き出してそれを返す。 パース失敗は eprintln してデフォルトに fall back。
    pub fn load_or_create() -> Self {
        let path = Self::config_path();
        match std::fs::read_to_string(&path) {
            Ok(s) => match Self::parse(&s) {
                Ok(cfg) => cfg,
                Err(e) => {
                    eprintln!("[hanabifx] config parse error ({path:?}): {e} — using defaults");
                    Config::default()
                }
            },
            Err(_) => {
                let cfg = Config::default();
                if let Some(parent) = path.parent() {
                    let _ = std::fs::create_dir_all(parent);
                }
                if let Ok(s) = toml::to_string_pretty(&cfg) {
                    let _ = std::fs::write(&path, s);
                }
                cfg
            }
        }
    }

    /// なくした見た目が書かれていたら、 代わりの見た目に合った動きも当てる (元の動きは
    /// 見た目に合わせた長さなので、 残すと間延びする)。
    fn parse(s: &str) -> Result<Self, toml::de::Error> {
        let mut cfg: Config = toml::from_str(s)?;
        let raw: toml::Table = toml::from_str(s)?;
        let Config { mouse, right, double, key, .. } = &mut cfg;
        for (name, params) in [("mouse", mouse), ("right", right), ("double", double), ("key", key)] {
            let written = raw.get(name).and_then(|t| t.get("material").or_else(|| t.get("material_index")));
            if written.is_some_and(|m| FxMaterial::from_toml(m).is_none()) {
                params.material.apply_motion(params);
            }
        }
        Ok(cfg)
    }

    fn config_path() -> PathBuf {
        dirs::config_dir()
            .unwrap_or_else(|| PathBuf::from("."))
            .join("hanabifx")
            .join("config.toml")
    }
}


#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn デフォルトは_toml_往復で変わらない() {
        let cfg = Config::default();
        let s = toml::to_string_pretty(&cfg).expect("serialize");
        let back: Config = toml::from_str(&s).expect("deserialize");
        assert_eq!(cfg, back);
    }

    #[test]
    fn 空の_toml_はデフォルトになる() {
        let cfg: Config = toml::from_str("").expect("deserialize");
        assert_eq!(cfg, Config::default());
    }

    #[test]
    fn セクションを省いた_toml_は_トリガ固有の既定で埋まる() {
        // `#[serde(default)]` を素で使うと right/double が 「共通の既定」 に
        // 落ちて、 初回書き出しの内容と食い違う。
        let cfg: Config = toml::from_str("enabled = true").expect("deserialize");
        assert_eq!(cfg, Config::default());
        assert_eq!(cfg.right.palette, FxPalette::Neon);
        assert_eq!(cfg.double.count, 20);
        assert!(cfg.double.twinkle);
    }

    #[test]
    fn 一部だけ書いた_toml_は残りがデフォルトで埋まる() {
        // ユーザーが手で書く config.toml は大抵こういう形 — 触った所だけ。
        let cfg: Config = toml::from_str(
            r#"
            [mouse]
            count = 30
            palette = "neon"
            "#,
        )
        .expect("deserialize");
        assert_eq!(cfg.mouse.count, 30);
        assert_eq!(cfg.mouse.palette, FxPalette::Neon);
        assert_eq!(cfg.mouse.speed, default_speed(), "書かれていない項目は既定値");
        assert!(cfg.enabled, "トップレベルの既定も効く");
        assert_eq!(cfg.key, default_key_params(), "書かれていない trigger 丸ごと既定");
    }

    #[test]
    fn enum_は_kebab_case_で読み書きする() {
        let cfg: Config = toml::from_str(
            r#"
            [key]
            shape = "typed"
            palette = "rainbow"
            "#,
        )
        .expect("deserialize");
        assert_eq!(cfg.key.shape, FxShape::Typed);
        assert_eq!(cfg.key.palette, FxPalette::Rainbow);

        let s = toml::to_string_pretty(&cfg).expect("serialize");
        assert!(s.contains("shape = \"typed\""), "{s}");
    }

    #[test]
    fn matcha_の_fx_セクションの_3d_項目をそのまま読める() {
        // matcha の `[fx.mouse]` を移した形。 名前と綴りが一致していること。
        let cfg: Config = toml::from_str(
            r#"
            [mouse]
            render_mode = "effects3-d"
            material_index = 27
            opacity_3d = 2.5
            hue_3d = 0.1
            "#,
        )
        .expect("deserialize");
        assert_eq!(cfg.mouse.render_mode, FxRenderMode::Effects3D);
        assert_eq!(cfg.mouse.material, FxMaterial::Boom);
        assert_eq!(cfg.mouse.opacity_3d, 2.5);
        assert_eq!(cfg.mouse.hue_3d, 0.1);
    }

    #[test]
    fn 昔の番号で書かれた設定は_名前で書き直される() {
        let cfg: Config = toml::from_str("[key]\nmaterial_index = 27\nspeed = 123.0").expect("deserialize");
        let s = toml::to_string_pretty(&cfg).expect("serialize");
        assert!(s.contains("material = \"boom\"") && !s.contains("material_index"), "{s}");
        assert_eq!(toml::from_str::<Config>(&s).expect("deserialize"), cfg);
    }

    #[test]
    fn 既定はマウス系が_2d_キーが_3d_spark() {
        let cfg = Config::default();
        for p in [cfg.mouse, cfg.right, cfg.double] {
            assert_eq!(p.render_mode, FxRenderMode::Particles2D);
        }
        assert_eq!(cfg.key.render_mode, FxRenderMode::Effects3D);
        assert_eq!(cfg.key.material, FxMaterial::Spark);
        let mut spark = cfg.key;
        FxMaterial::Spark.apply_motion(&mut spark);
        assert_eq!(cfg.key, spark, "motion は Spark の値");
    }

    #[test]
    fn なくした見た目は_代わりの見た目と動きになる() {
        // なくした見た目で書き出された設定。
        let cfg = Config::parse("[key]\nmaterial = \"cloud\"\nspeed = 150.0\ngravity = -120.0\nlifetime = 2.0\ncount = 10").expect("parse");
        let mut expected = FxParams { count: 10, ..cfg.key };
        FxMaterial::default().apply_motion(&mut expected);
        assert_eq!(cfg.key, expected);
        // 今もある見た目の動きは、 書かれたまま。
        let kept = Config::parse("[mouse]\nmaterial = \"boom\"\nlifetime = 2.0").expect("parse").mouse;
        assert_eq!((kept.material, kept.lifetime), (FxMaterial::Boom, 2.0));
    }

    #[test]
    fn 既定ではどのトリガも打った文字を出さない() {
        let cfg = Config::default();
        for p in [cfg.mouse, cfg.right, cfg.double, cfg.key] {
            assert_ne!(p.shape, FxShape::Typed);
        }
    }

    #[test]
    fn トリガごとに既定が違う() {
        let cfg = Config::default();
        assert_eq!(cfg.right.palette, FxPalette::Neon);
        assert!(cfg.double.twinkle);
        assert_eq!(cfg.mouse.shape, FxShape::Default);
    }
}
