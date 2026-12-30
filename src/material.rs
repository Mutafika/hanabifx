//! 3D モードで選べる見た目 1 つ。
//!
//! murakumo のマテリアルと、 hanabifx が自前で組む複合 (花火 / Boom) を同じ
//! 一覧で扱う。 設定ファイルには**名前**で書く — 番号だと、 murakumo に
//! マテリアルが増えた時に自前の分とぶつかって、 保存済みの設定が別の物に化ける。

use murakumo::{MATERIAL_NAMES, PARAMS_PER_MATERIAL};
use serde::{Deserialize, Deserializer, Serialize, Serializer};

use crate::config::FxParams;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum FxMaterial {
    /// 打ち上がって開く花火 (`hanabi.rs`)。
    Hanabi,
    /// murakumo の `MATERIAL_NAMES` の番号。
    Murakumo(usize),
    /// その場で起きる爆発 (`explosion.rs`)。
    Boom,
    /// 押した所の周りを走る電気 (`thunder/runner.rs`)。
    #[default]
    Spark,
}

const HANABI_NAME: &str = "Hanabi";
const BOOM_NAME: &str = "Boom";
const SPARK_NAME: &str = "Spark";
/// Boom の別名 (murakumo の Explosion)。
const BOOM_ALIAS: &str = "Explosion";
/// 名前で書くようになる前の設定ファイルで Boom が使っていた番号。
const LEGACY_BOOM_INDEX: u64 = 27;
/// murakumo の `ParamSpec` のうち、 hanabifx の Hue スライダーで動かす物の名前。
const HUE_PARAM_NAME: &str = "Hue";

/// 選んだ時に当てる動き。 単位は `FxParams` と同じ (px/s, px/s², s)。
#[derive(Clone, Copy)]
struct Motion {
    speed: f32,
    gravity: f32,
    /// 叩いた手応えになる短さ。 音ゲーの打鍵の光のように、 次の一打までに消える。
    lifetime: f32,
    /// 見た目を作り込んだ時の長さ。 `lifetime` がこれより短い分は早回しになる (`look::paced`)。
    full_s: f32,
}

const fn motion(speed: f32, gravity: f32, lifetime: f32, full_s: f32) -> Motion {
    Motion { speed, gravity, lifetime, full_s }
}

/// 選べる見た目と、 その動き。 設定パネルにはこの順に並ぶ。
///
/// 載せるのは、 叩いた瞬間に形が出て、 短くても何か分かる物だけ。 murakumo にあっても、
/// 漂うだけの物 (煙・雲など) や、 短いと止まって見える物は載せない。
const LINEUP: [(FxMaterial, Motion); 17] = [
    // 火花の飛び方
    (FxMaterial::Spark, motion(420.0, 900.0, 0.25, 0.5)),
    (FxMaterial::LIGHTNING, motion(520.0, 900.0, 0.30, 0.55)),
    // 開く速さ、 星の垂れ方
    (FxMaterial::Hanabi, motion(520.0, 160.0, 0.45, 1.5)),
    // 火の玉の大きさと破片の勢い、 破片の落ち方
    (FxMaterial::Boom, motion(520.0, 520.0, 0.45, 1.5)),
    // 高さ、 火の粉の舞い上がり
    (FxMaterial::FIRE, motion(320.0, -260.0, 0.40, 1.4)),
    (FxMaterial::AURA, motion(320.0, -200.0, 0.40, 1.7)),
    // その場で光る
    (FxMaterial::NEON, motion(80.0, 0.0, 0.35, 0.8)),
    (FxMaterial::SLASH, motion(600.0, 0.0, 0.25, 0.45)),
    (FxMaterial::SUMMON, motion(80.0, 0.0, 0.45, 1.8)),
    (FxMaterial::SHIELD, motion(60.0, 0.0, 0.40, 1.3)),
    (FxMaterial::GRID, motion(80.0, 0.0, 0.45, 1.6)),
    (FxMaterial::CRYSTAL, motion(340.0, 0.0, 0.45, 1.4)),
    // 飛び散る勢い、 落ちる速さ
    (FxMaterial::GLASS, motion(260.0, 900.0, 0.45, 1.2)),
    (FxMaterial::ICE, motion(380.0, 1000.0, 0.45, 1.0)),
    (FxMaterial::WATER, motion(380.0, 800.0, 0.40, 1.1)),
    (FxMaterial::BLOOD, motion(340.0, 700.0, 0.50, 1.8)),
    // 吹き出す勢い、 昇る速さ
    (FxMaterial::BUBBLE, motion(150.0, -120.0, 0.40, 2.0)),
];

const AURA_HUE: f32 = 0.58;

impl FxMaterial {
    pub const BUBBLE: FxMaterial = FxMaterial::Murakumo(0);
    pub const GLASS: FxMaterial = FxMaterial::Murakumo(1);
    pub const GRID: FxMaterial = FxMaterial::Murakumo(3);
    pub const WATER: FxMaterial = FxMaterial::Murakumo(4);
    pub const FIRE: FxMaterial = FxMaterial::Murakumo(5);
    pub const CRYSTAL: FxMaterial = FxMaterial::Murakumo(9);
    pub const NEON: FxMaterial = FxMaterial::Murakumo(11);
    pub const SHIELD: FxMaterial = FxMaterial::Murakumo(12);
    pub const LIGHTNING: FxMaterial = FxMaterial::Murakumo(14);
    pub const ICE: FxMaterial = FxMaterial::Murakumo(16);
    pub const SLASH: FxMaterial = FxMaterial::Murakumo(23);
    pub const BLOOD: FxMaterial = FxMaterial::Murakumo(24);
    pub const SUMMON: FxMaterial = FxMaterial::Murakumo(25);
    pub const AURA: FxMaterial = FxMaterial::Murakumo(26);

    /// 設定パネルに並べる順。
    pub fn all() -> impl Iterator<Item = FxMaterial> {
        LINEUP.iter().map(|(m, _)| *m).filter(|m| m.offered())
    }

    /// 選べるか。 血しぶきは年齢区分が上がり得るので、 `app-store` 版には出さない。
    fn offered(self) -> bool {
        !(cfg!(feature = "app-store") && self == Self::BLOOD)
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

    /// 一覧に無い名前なら `None`。
    pub fn from_slug(slug: &str) -> Option<FxMaterial> {
        let slug = if slug.eq_ignore_ascii_case(BOOM_ALIAS) { BOOM_NAME } else { slug };
        Self::all().find(|m| m.label().eq_ignore_ascii_case(slug))
    }

    fn from_legacy_index(index: u64) -> Option<FxMaterial> {
        // 当時の murakumo は 27 種なので、 Boom より後ろの番号は存在しない。
        match index {
            LEGACY_BOOM_INDEX => Some(FxMaterial::Boom),
            0..LEGACY_BOOM_INDEX => Self::from_slug(MATERIAL_NAMES.get(index as usize)?),
            _ => None,
        }
    }

    /// 設定ファイルの値 (名前か昔の番号) から。 一覧に無ければ `None`。
    pub fn from_toml(value: &toml::Value) -> Option<FxMaterial> {
        match value {
            toml::Value::String(name) => Self::from_slug(name),
            toml::Value::Integer(index) => Self::from_legacy_index(u64::try_from(*index).ok()?),
            _ => None,
        }
    }

    fn motion(self) -> Motion {
        LINEUP.iter().find(|(m, _)| *m == self).map_or(LINEUP[0].1, |(_, motion)| *motion)
    }

    /// 見た目を作り込んだ時の長さ (秒)。
    pub fn full_s(self) -> f32 {
        self.motion().full_s
    }

    /// 動きと色相のスライダーをこの見た目に合った値へ揃える。 count / spread /
    /// size / palette は見た目と独立なので触らない。
    pub fn apply_motion(self, params: &mut FxParams) {
        let Motion { speed, gravity, lifetime, .. } = self.motion();
        (params.speed, params.gravity, params.lifetime) = (speed, gravity, lifetime);
        if let (Some(k), Some(slot)) = (self.shader(), self.hue_slot()) {
            // オーラの元の色は炎と同じなので、 見分けがつく青から始める。
            params.hue_3d = if self == Self::AURA { AURA_HUE } else { murakumo::material_params(k)[slot].default };
        }
    }

    /// 早回しも引き延ばしもしない、 作り込んだままの設定。 秒数で動きを確かめるテスト用。
    #[cfg(test)]
    pub fn natural(self) -> FxParams {
        let mut params = FxParams { material: self, count: 12, spread: 360.0, ..FxParams::default() };
        self.apply_motion(&mut params);
        params.lifetime = self.full_s();
        params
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
        self.glows() || matches!(self, Self::Boom | Self::FIRE | Self::AURA)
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

/// 名前でも、 昔の番号でも読む。 知らない値やなくした見た目は既定に落とす — ここで
/// 失敗にすると、 設定ファイル全体が既定値に戻ってしまう。
impl<'de> Deserialize<'de> for FxMaterial {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let raw = toml::Value::deserialize(d)?;
        Ok(Self::from_toml(&raw).unwrap_or_else(|| {
            eprintln!("[hanabifx] unknown material {raw} — using {}", Self::default().label());
            Self::default()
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
    }

    #[test]
    fn 昔の番号も読める() {
        assert_eq!(read("m = 0"), FxMaterial::BUBBLE);
        assert_eq!(read("m = 1"), FxMaterial::GLASS);
        assert_eq!(read("m = 18"), FxMaterial::Boom, "Explosion は Boom と同じ物");
        assert_eq!(read("m = 14"), FxMaterial::LIGHTNING);
        assert_eq!(read("m = 26").label(), "Aura");
        assert_eq!(read("m = 27"), FxMaterial::Boom);
    }

    #[test]
    fn 知らない値となくした見た目は既定に落ちる() {
        for m in ["99", "-1", "2", "1.5", "\"nope\"", "\"smoke\"", "\"tornado\""] {
            assert_eq!(read(&format!("m = {m}")), FxMaterial::default(), "{m}");
        }
        assert_eq!(read("m = \"explosion\""), FxMaterial::Boom);
    }

    #[test]
    fn 名前と番号の対応が合っている() {
        use FxMaterial as M;
        let named = [
            (M::BUBBLE, "Bubble"), (M::GLASS, "Glass"), (M::GRID, "Grid"), (M::WATER, "Water"), (M::FIRE, "Fire"), (M::CRYSTAL, "Crystal"),
            (M::NEON, "Neon"), (M::SHIELD, "Shield"), (M::LIGHTNING, "Lightning"), (M::ICE, "Ice"), (M::SLASH, "Slash"),
            (M::BLOOD, "Blood"), (M::SUMMON, "Summon"), (M::AURA, "Aura"),
        ];
        for (material, name) in named {
            assert_eq!(material.label(), name);
        }
    }

    #[test]
    fn 血しぶきは_app_store_版だけ選べない() {
        let app_store = cfg!(feature = "app-store");
        assert_eq!(FxMaterial::all().any(|m| m == FxMaterial::BLOOD), !app_store);
        assert_eq!(FxMaterial::from_slug("blood").is_none(), app_store);
        assert_eq!(FxMaterial::all().count(), LINEUP.len() - app_store as usize);
    }

    #[test]
    fn 選んだ直後はどれも短く_作り込んだ長さより速い() {
        for (m, motion) in LINEUP {
            assert!((0.2..=0.5).contains(&motion.lifetime), "{}: {}", m.label(), motion.lifetime);
            assert!(motion.full_s > motion.lifetime, "{}", m.label());
        }
    }

    #[test]
    fn hue_は_murakumo_の名前で引く() {
        assert_eq!(FxMaterial::from_slug("fire").unwrap().hue_slot(), Some(6));
        assert_eq!(FxMaterial::from_slug("slash").unwrap().hue_slot(), Some(0));
        assert_eq!(FxMaterial::Spark.hue_slot(), FxMaterial::LIGHTNING.hue_slot(), "稲妻と同じ色相");
        for name in ["bubble", "water", "hanabi", "boom"] {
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
