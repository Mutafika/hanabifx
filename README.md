# hanabifx (花火 fx)

> 押すと花火。 macOS で キー入力 / クリックに反応して全画面に粒子が飛ぶ常駐オーバーレイ。

タイピング中の画面が「無反応」 で退屈なのを直すために作った。 透明な
全画面 NSWindow を画面ごとに 1 枚ずつ張って、 グローバル NSEvent モニタで
キーボード / マウス入力を拾い、 カーソル位置から sabitori 描画の粒子が
散る。 入力は保存も送信もしない。 ただし shape を `typed` にした時だけ、
押したキーの文字を 1 文字ずつ粒子として画面に描く (既定では off。
パスワードや画面共有中の打鍵が映るので、 使うかは自分で選ぶ)。

[matcha](https://github.com/Mugendesk/matcha) の fx 機能を独立アプリとして
切り出したもの。 matcha は menu bar / dock / launcher と event loop を
共有していて fx の cadence と他機能の cadence が衝突していたので、
fx 専用のプロセスに分離した。 結果として 120Hz / vsync 整列が制約なく
できるようになり、 fx の動きが滑らかになっている。

## 動作要件

- macOS (Apple Silicon 推奨)
- Rust 1.88+ (edition 2024 / sabitori の rust-version に追従)
- 「入力監視」 の許可 (キー入力を聞くのに要る。 クリックは無くても動く)。 無ければ起動時に
  macOS の確認が出て、 許可するまで ✨ メニューにも表示される。 他のアプリを操作できる
  「アクセシビリティ」 の許可は使わない (前の版で付けた許可は外してよい)

## ビルド & 起動

```bash
git clone https://github.com/Mutafika/hanabifx.git
cd hanabifx
cargo run --release          # fx オーバーレイだけ常駐
cargo run --release -- --edit # 設定 GUI を出す
cargo test                    # 粒子・設定・入力判定のユニットテスト
scripts/bundle.sh --install   # hanabifx.app を作って ~/Applications に入れて起動
scripts/bundle.sh --sandbox   # App Store 版と同じ条件で動かす、 確認用の別アプリを作る
scripts/bundle.sh --appstore  # App Store に上げる hanabifx.pkg を作る
```

常駐中はメニューバーの ✨ から「設定を開く…」「一時停止」「終了」を選べる。

設定画面は左に数値、 右にプレビューと見た目の選択 (形 / マテリアル / パレット)。
プレビュー枠では選んでいるタブの設定で花火が繰り返し上がり、 値を変えると
その場で上げ直す (枠のクリックでも上げ直す)。 3D のマテリアルもそのまま映る。
`.app` で使う場合、 入力監視の許可は hanabifx.app 自身に付ける
(`cargo run` で動かした時はターミナル側に付く)。

初回起動時に `~/Library/Application Support/hanabifx/config.toml` がデフォルト値で書き出される。
編集後の live 反映は v0 では未対応 — 再起動で読み直す。

## 設定

`~/Library/Application Support/hanabifx/config.toml`:

```toml
enabled = true

[mouse]   # 左クリック
count = 12
speed = 350.0
spread = 360.0
gravity = 900.0
lifetime = 0.4        # 秒。 3D は、 短くするほど全体が早回しになる
radius = 6.0
twinkle = false
shape = "default"     # default / disc / square / ring / triangle / star / heart / typed
palette = "default"   # default / mono / pastel / neon / rainbow

[right]   # 右クリック
# 既定: パレット neon、 他は mouse と同じ

[double]  # ダブルクリック
# 既定: count 20、 speed 500、 radius 8、 twinkle true

[key]     # キー入力
# 既定: 3D の Spark が小さく走る
count = 4
render_mode = "effects3-d"   # particles2-d / effects3-d
material = "spark"           # 下の一覧から
size_3d = 0.5                # 3D 全体の大きさ (0.3〜3.0)
# shape = "typed"            # 2D で押した文字を散らす (打鍵内容が画面に映る)
```

3D の見た目は、 音ゲーの打鍵の光のように、 叩いた瞬間に出て次の一打までに消える。 選んだ直後の
`lifetime` は 0.25〜0.5 秒。 短くすると形と大きさはそのままで全体が早回しになり、 元の長さより
長くすると余韻だけが伸びる。

`material = "bubble"` はシャボン玉。 続けて吹き出され、 揺れながら昇り、 膜が薄くなって
割れる。 `count` は個数、 `gravity` は昇る速さ (負で上)、 `opacity_3d` は濃さ、 `palette` を
default 以外にすると膜に色が乗る。

`material = "hanabi"` は打ち上がって開く花火 (菊 → 牡丹 → 錦冠 → 千輪の順に回る)。
菊と錦冠は金の火の粉をこぼし、 牡丹と千輪の小花は自分の色の光の筋を引く。 菊と牡丹は
途中で一斉に色が変わる。 光は明るさの上限なしで足し合わせてから写真のように現像するので、
重なった所は白く飛び、 強い光は周りににじむ。
`speed` が開く速さ、 `count` が星の数、 `lifetime` が燃える時間、 `gravity` が垂れ方。

`material = "lightning"` は空から落ちる稲妻。 枝分かれして 3 回またたき、 落ちた所に火花が散る。
`count` が枝と火花の数、 `lifetime` が残る長さ。
`material = "spark"` は稲妻を落とさず、 押した所の周りを電気が走る。 `count` が走る数、 `lifetime` が
走り終わるまでの長さ、 `spread` が床を這う広さ。
`material = "boom"` (`"explosion"` も同じ) は爆発。 火の玉が膨らみ、 煤になって煙が千切れていく。
周りは光らせない。 `speed` が火の玉の大きさと破片の勢い、 `count` が破片の数、 `spread` を狭めると破片が上へ飛ぶ。
`material = "water"` は水しぶき。 王冠の形に跳ね、 糸が千切れて玉になり、 真ん中から水柱が上がって
波紋が広がる。 `speed` が高さ、 `spread` が横への広がり、 `count` がしぶきの数。
`material = "fire"` は炎。 押した所から何本かの舌が燃え上がり、 揺れて千切れ、 根元から消える。
`material = "aura"` は押した所を囲む輪から立ち上る気。 どちらも `speed` が高さ、 `spread` が太さ、
`count` が火の粉の数。 周りは光らせない。
`material = "blood"` は血しぶき (App Store 版には無い)。 叩きつけた染みから筋と粒が飛び散り、 下へ垂れる。 `speed` が
飛び散る広さ、 `count` が粒の数。

ほかの見た目も、 それぞれの形と出方を持つ。

| 出方 | `material` |
|---|---|
| 飛び散る | `glass` (破片)・`ice` (氷の塊) |
| 地面から生える | `crystal` (結晶) |
| その場で光る | `neon` (広がる輪)・`slash` (斬撃)・`summon` (魔法陣)・`shield` (半球のバリア)・`grid` (光る床) |

`size_3d` は、 どの見た目でも全体の大きさ。 出した所を中心に、 広がりも太さもまとめて変わる
(設定パネルでは Size。 2D の粒の大きさは `radius`)。
`count` は飛び散る物と生える物の数、 `hue_3d` は色相 (見た目を選び直すと本来の色に戻る)。

光る物 (花火・稲妻・爆発) の白っぽさは `white_3d` (0 = 色のまま、 1 = 真っ白に飛ぶ。 既定 0.3)、
にじみは `glow_3d` (0 = なし、 既定 1。 爆発には効かない)、 全体の明るさは `opacity_3d`。 設定パネルでは
White / Glow / Opacity。
昔の `material_index = <番号>` もそのまま読める (次に保存した時に名前へ書き換わる)。
なくした見た目 (`smoke`・`cloud`・`tornado` など) が書かれていたら、 `spark` に置き換える。

トリガごとの完全な FxParams は [`src/config.rs`](./src/config.rs) を参照。

## 依存

- [sabitori](https://github.com/Mutafika/sabitori) `v0.67.0` — wgpu の declarative UI ランタイム
  (tag 固定。 branch 追従だと上流の破壊的変更が `cargo update` で降ってくるため)
- [winit](https://github.com/rust-windowing/winit) 0.30 (macOS の非公開 API を外した
  [winit-fork](https://github.com/Mutafika/winit-fork) を使う) / [wgpu](https://github.com/gfx-rs/wgpu) 30 — ウィンドウとレンダラ
- [objc2](https://github.com/madsmtm/objc2) 0.6 / objc2-app-kit 0.3 — NSEvent / NSWindow への型付きブリッジ

配布物の帰属は [THIRD-PARTY-LICENSES.html](./THIRD-PARTY-LICENSES.html) (macOS ターゲットの
依存のみ、 `cargo about generate about.hbs` で再生成)。 監査は `cargo deny check`。

## ステータス

v0 段階。 つながっている画面すべてで動き、 演出はカーソルのある画面に出る (抜き差しにも
付いていく)。 2D 粒子 / 3D マテリアル / 花火 (murakumo) をトリガごとに選べる。
live config reload は v0.1+ で予定。

2D 粒子は 1 個 = sabitori の Element 1 個なので、 同時表示は 512 個が上限
(`fx_particle::PARTICLE_CAP`)。 花火の星は 4096 個 (`hanabi::MAX_STARS`) まで。
火の粉は murakumo の `EmberPass` が GPU で作り、 合わせて 12 万粒を超えそうなら間引く。

## License

Licensed under either of

 * Apache License, Version 2.0 ([LICENSE-APACHE](LICENSE-APACHE) or <http://www.apache.org/licenses/LICENSE-2.0>)
 * MIT license ([LICENSE-MIT](LICENSE-MIT) or <http://opensource.org/licenses/MIT>)

at your option.

### Contribution

Unless you explicitly state otherwise, any contribution intentionally submitted for inclusion in the work by you, as defined in the Apache-2.0 license, shall be dual licensed as above, without any additional terms or conditions.
