# hanabifx

## 版管理は sinfo (`sf`)

保存は git commit ではなく `sf vup <module> -c "何をしたか"` (日本語)。書式は `sf <cmd> --help` が正。
git (GitHub) は配布用。出すときだけ反映する。

| module | 中身 |
|---|---|
| `fx` | 粒子・3D マテリアル・花火・シャボン玉・稲妻・爆発・水しぶき・竜巻・炎・煙・血の動きと描画 (`src/fx_*.rs`・`src/bubble.rs`・`src/hanabi.rs`・`src/hanabi/`・`src/thunder.rs`・`src/thunder/`・`src/explosion.rs`・`src/splash.rs`・`src/tornado.rs`・`src/blaze.rs`・`src/vapor.rs`・`src/blood.rs`・`src/look.rs`・`src/figure.rs`・`src/shape.rs`・`src/math.rs`・`src/material.rs`・`src/palette.rs`・`src/rng.rs`) |
| `app` | 起動・窓・入力・メニューバー・設定ファイル (`src/main.rs`・`src/fx_input_tap.rs`・`src/status_menu.rs`・`src/permission.rs`・`src/config.rs`) |
| `settings` | 設定パネルとプレビュー (`src/settings_ui.rs`・`src/preview.rs`) |
| `packaging` | `.app` の組み立てとアイコン (`packaging/`・`scripts/`・`assets/`) |
| `workspace` | Cargo・lock・README・ライセンス・配布設定 |

- 並行して作業するときは `sf ws create <名前>` の作業場所で編集・ビルド・vup する
- ファイルを足したら `sf status -c` で漏れを見て `sf module paths add <module> <path>`

## 確認

- `cargo test` には実 GPU に描いて画素を見るテストが入っている (GPU が無ければ飛ばす)
- 花火と全マテリアルの見た目は `HANABIFX_SNAPSHOT_DIR=<dir> cargo test -- --ignored 見た目を書き出す` で書き出して見る
- デバッグ版を起動すると、はみ出した要素に黄色と黒の縞が出る (sabitori の開発用表示)。
  画面に出して確かめるときはリリース版を使う
