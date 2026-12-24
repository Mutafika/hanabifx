//! 3D モードで選べる見た目 1 つ。
//!
//! murakumo のマテリアルと、 hanabifx が自前で組む複合 (花火 / Boom) を同じ
//! 一覧で扱う。 設定ファイルには**名前**で書く — 番号だと、 murakumo に
//! マテリアルが増えた時に自前の分とぶつかって、 保存済みの設定が別の物に化ける。

use murakumo::{MATERIAL_COUNT, MATERIAL_NAMES, PARAMS_PER_MATERIAL};
use serde::{Deserialize, Deserializer, Serialize, Serializer};

use crate::config::FxParams;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FxMaterial {
    /// 打ち上がって開く花火 (`hanabi.rs`)。
    Hanabi,
    /// murakumo の `MATERIAL_NAMES` の番号。
    Murakumo(usize),
    /// その場で起きる爆発 (`explosion.rs`)。
    Boom,
    /// 押した所の周りを走る電気 (`thunder/runner.rs`)。
    Spark,
}

const HANABI_NAME: &str = "Hanabi";
const BOOM_NAME: &str = "Boom";
const SPARK_NAME: &str = "Spark";
/// 名前で書くようになる前の設定ファイルで Boom が使っていた番号。
const LEGACY_BOOM_INDEX: u64 = 27;
/// murakumo の `ParamSpec` のうち、 hanabifx の Hue スライダーで動かす物の名前。
const HUE_PARAM_NAME: &str = "Hue";

/// 選んだ時に当てる動き `(speed, gravity, lifetime)`。 単位は `FxParams` と
/// 同じ (px/s, px/s², s)。
type Motion = (f32, f32, f32);

/// マテリアルごとの動き。 見た目の物理に合わせる — 炎 / 煙 / 泡は昇り、
/// 水 / 血 / 岩は速く落ち、 稲妻 / 斬撃はその場で消える。 並びは murakumo の
/// `MATERIAL_NAMES` (数が合わなければコンパイルで止まる)。
const MURAKUMO_MOTION: [Motion; MATERIAL_COUNT] = [
    /*  0 Bubble    */ (150.0, -120.0, 2.0),
    /*  1 Glass     */ (260.0,  900.0, 1.2),
    /*  2 Portal    */ (100.0,    0.0, 1.8),
    /*  3 Grid      */ ( 80.0,    0.0, 1.6),
    /*  4 Water     */ (380.0,  800.0, 1.1), // しぶきの高さ、 落ちる速さ、 粒の寿命
    /*  5 Fire      */ (320.0, -260.0, 1.4), // 高さ、 火の粉の舞い上がり、 消えるまで
    /*  6 Smoke     */ (170.0, -150.0, 2.6), // 昇る勢い、 浮き方、 消えるまで
    /*  7 Aurora    */ (100.0,    0.0, 2.8),
    /*  8 Hologram  */ (120.0,    0.0, 1.8),
    /*  9 Crystal   */ (340.0,    0.0, 1.4),
    /* 10 Metal     */ (420.0, 1000.0, 1.1),
    /* 11 Neon      */ ( 80.0,    0.0, 0.8),
    /* 12 Shield    */ ( 60.0,    0.0, 1.3),
    /* 13 Dissolve  */ ( 90.0,    0.0, 1.5),
    /* 14 Lightning */ (520.0,  900.0, 0.55), // 火花の勢い、 火花の重さ、 光る長さ
    /* 15 Lava      */ (420.0,  900.0, 1.3),
    /* 16 Ice       */ (380.0, 1000.0, 1.0),
    /* 17 Cloud     */ (110.0, -100.0, 2.8), // 大きさ、 浮き方、 消えるまで
    /* 18 Explosion */ BOOM_MOTION,
    /* 19 Tornado   */ (420.0,  700.0, 2.6), // 回る速さ、 放り出された破片の落ち方、 消えるまで
    /* 20 Skin      */ (170.0,  -90.0, 1.6),
    /* 21 Rock      */ (400.0, 1100.0, 1.1),
    /* 22 Field     */ ( 60.0,    0.0, 1.4),
    /* 23 Slash     */ (600.0,    0.0, 0.45),
    /* 24 Blood     */ (340.0,  700.0, 1.8), // 飛び散る長さ、 垂れ方、 消えるまで
    /* 25 Summon    */ ( 80.0,    0.0, 1.8),
    /* 26 Aura      */ (320.0, -200.0, 1.7), // 高さ、 光の粒の舞い上がり、 消えるまで
];

/// 花火: speed = 開く速さ、 gravity = 星の垂れ方、 lifetime = 星が燃える時間。
const HANABI_MOTION: Motion = (520.0, 160.0, 1.5);
/// 爆発: speed = 火の玉の大きさと破片の勢い、 gravity = 破片の落ち方、 lifetime = 煙が
/// 消えるまで。
const BOOM_MOTION: Motion = (520.0, 520.0, 1.5);
/// 周りを走る電気: speed / gravity = 火花の飛び方、 lifetime = 走り終わるまで。
const SPARK_MOTION: Motion = (420.0, 900.0, 0.8);
const AURA_HUE: f32 = 0.58;

impl FxMaterial {
    pub const BUBBLE: FxMaterial = FxMaterial::Murakumo(0);
    pub const WATER: FxMaterial = FxMaterial::Murakumo(4);
    pub const FIRE: FxMaterial = FxMaterial::Murakumo(5);
    pub const SMOKE: FxMaterial = FxMaterial::Murakumo(6);
    pub const LIGHTNING: FxMaterial = FxMaterial::Murakumo(14);
    pub const CLOUD: FxMaterial = FxMaterial::Murakumo(17);
    pub const EXPLOSION: FxMaterial = FxMaterial::Murakumo(18);
    pub const TORNADO: FxMaterial = FxMaterial::Murakumo(19);
    pub const BLOOD: FxMaterial = FxMaterial::Murakumo(24);
    pub const AURA: FxMaterial = FxMaterial::Murakumo(26);

    /// 設定パネルに並べる順。
    pub fn all() -> impl Iterator<Item = FxMaterial> {
        std::iter::once(FxMaterial::Hanabi)
            .chain((0..MATERIAL_COUNT).map(FxMaterial::Murakumo))
            .chain([FxMaterial::Boom, FxMaterial::Spark])
    }

    /// 画面に出す名前。
    pub fn label(self) -> &'static str {
        match self {
            FxMaterial::Hanabi => HANABI_NAME,
            FxMaterial::Murakumo(k) => MATERIAL_NAMES.get(k).copied().unwrap_or("?"),
            FxMaterial::Boom => BOOM_NAME,
            FxMaterial::Spark => SPARK_NAME,
        }
    }

    /// 設定ファイルとボタン id に使う名前。
    pub fn slug(self) -> String {
        self.label().to_lowercase()
    }

    pub fn from_slug(slug: &str) -> Option<FxMaterial> {
        Self::all().find(|m| m.label().eq_ignore_ascii_case(slug))
    }

    fn from_legacy_index(index: u64) -> Option<FxMaterial> {
        if index == LEGACY_BOOM_INDEX {
            return Some(FxMaterial::Boom);
        }
        // 当時の murakumo は 27 種なので、 Boom より後ろの番号は存在しない。
        (index < LEGACY_BOOM_INDEX).then_some(FxMaterial::Murakumo(index as usize))
    }

    fn motion(self) -> Motion {
        match self {
            FxMaterial::Hanabi => HANABI_MOTION,
            FxMaterial::Murakumo(k) => MURAKUMO_MOTION[k],
            FxMaterial::Boom => BOOM_MOTION,
            FxMaterial::Spark => SPARK_MOTION,
        }
    }

    /// 動きと色相のスライダーをこの見た目に合った値へ揃える。 count / spread /
    /// size / palette は見た目と独立なので触らない。
    pub fn apply_motion(self, params: &mut FxParams) {
        (params.speed, params.gravity, params.lifetime) = self.motion();
        if let (Some(k), Some(slot)) = (self.shader(), self.hue_slot()) {
            // オーラの元の色は炎と同じなので、 見分けがつく青から始める。
            params.hue_3d = if self == Self::AURA { AURA_HUE } else { murakumo::material_params(k)[slot].default };
        }
    }

    /// 色相の決め方を借りる murakumo のマテリアル。
    fn shader(self) -> Option<usize> {
        match self {
            FxMaterial::Murakumo(k) => Some(k),
            FxMaterial::Spark => FxMaterial::LIGHTNING.shader(),
            FxMaterial::Hanabi | FxMaterial::Boom => None,
        }
    }

    /// Hue スライダーが動かす murakumo のパラメータ番号。 色相を持たない
    /// 見た目では `None` (行ごと出さない)。
    pub fn hue_slot(self) -> Option<usize> {
        murakumo::material_params(self.shader()?).iter().position(|spec| spec.name == HUE_PARAM_NAME)
    }

    /// 光を貯めて現像する見た目 (白飛びの設定が効く) か。
    pub fn shines(self) -> bool {
        self.glows() || matches!(self, Self::Boom | Self::EXPLOSION | Self::FIRE | Self::AURA)
    }

    /// 周りがにじむ見た目 (にじみの設定が効く) か。 爆発と炎は周りを光らせない。
    pub fn glows(self) -> bool {
        matches!(self, Self::Hanabi | Self::LIGHTNING | Self::Spark)
    }

    /// 1 個ぶんのシェーダのパラメータ。 色相だけを差し替えた既定値で、 色相を
    /// 持たない見た目では `None` (マテリアル共通の値を使う)。
    pub fn shader_params(self, hue: f32) -> Option<[f32; PARAMS_PER_MATERIAL]> {
        let (k, slot) = (self.shader()?, self.hue_slot()?);
        let mut params = murakumo::default_values(k);
        params[slot] = hue;
        Some(params)
    }
}

impl Serialize for FxMaterial {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(&self.slug())
    }
}

/// 名前でも、 昔の番号でも読む。 知らない値は既定に落とす — ここで失敗にすると
/// 設定ファイル全体が既定値に戻ってしまう。
impl<'de> Deserialize<'de> for FxMaterial {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        #[serde(untagged)]
        enum Raw {
            Index(u64),
            Name(String),
        }
        let raw = Raw::deserialize(d)?;
        let found = match &raw {
            Raw::Index(i) => Self::from_legacy_index(*i),
            Raw::Name(name) => Self::from_slug(name),
        };
        Ok(found.unwrap_or_else(|| {
            let shown = match raw {
                Raw::Index(i) => i.to_string(),
                Raw::Name(name) => name,
            };
            eprintln!("[hanabifx] unknown material {shown:?} — using {}", FxMaterial::LIGHTNING.label());
            FxMaterial::LIGHTNING
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Debug, PartialEq, Serialize, Deserialize)]
    struct Doc {
        m: FxMaterial,
    }

    fn read(s: &str) -> FxMaterial {
        toml::from_str::<Doc>(s).expect("deserialize").m
    }

    #[test]
    fn 全部の見た目が名前で往復する() {
        for m in FxMaterial::all() {
            let s = toml::to_string(&Doc { m }).expect("serialize");
            assert_eq!(read(&s), m, "{s}");
        }
    }

    #[test]
    fn 名前は重ならない() {
        let mut slugs: Vec<String> = FxMaterial::all().map(FxMaterial::slug).collect();
        let n = slugs.len();
        slugs.sort();
        slugs.dedup();
        assert_eq!(slugs.len(), n);
        assert_eq!(n, MATERIAL_COUNT + 3, "murakumo 全部 + Hanabi + Boom + Spark");
    }

    #[test]
    fn 昔の番号も読める() {
        assert_eq!(read("m = 0"), FxMaterial::BUBBLE);
        assert_eq!(read("m = 14"), FxMaterial::LIGHTNING);
        assert_eq!(read("m = 26").label(), "Aura");
        assert_eq!(read("m = 27"), FxMaterial::Boom);
    }

    #[test]
    fn 知らない値は既定に落ちる() {
        assert_eq!(read("m = 99"), FxMaterial::LIGHTNING);
        assert_eq!(read("m = \"nope\""), FxMaterial::LIGHTNING);
    }

    #[test]
    fn 名前と番号の対応が合っている() {
        assert_eq!(FxMaterial::BUBBLE.label(), "Bubble");
        assert_eq!(FxMaterial::LIGHTNING.label(), "Lightning");
    }

    #[test]
    fn hue_は_murakumo_の名前で引く() {
        assert_eq!(FxMaterial::from_slug("fire").unwrap().hue_slot(), Some(6));
        assert_eq!(FxMaterial::from_slug("slash").unwrap().hue_slot(), Some(0));
        assert_eq!(FxMaterial::Spark.hue_slot(), FxMaterial::LIGHTNING.hue_slot(), "稲妻と同じ色相");
        for name in ["bubble", "water", "smoke", "lava", "cloud", "explosion", "tornado", "hanabi", "boom"] {
            let m = FxMaterial::from_slug(name).unwrap();
            assert_eq!((m.hue_slot(), m.shader_params(0.3)), (None, None), "{name}");
        }
    }

    #[test]
    fn 色相だけを差し替える() {
        let params = FxMaterial::Murakumo(5).shader_params(0.3).expect("Fire は色相を持つ");
        let mut expected = murakumo::default_values(5);
        expected[6] = 0.3;
        assert_eq!(params, expected);
    }
}
