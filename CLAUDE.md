# hanabifx

## 版管理は sinfo (`sf`)

保存は git commit ではなく `sf vup <module> -c "何をしたか"` (日本語)。書式は `sf <cmd> --help` が正。
git (GitHub) は配布用。出すときだけ反映する。

| module | 中身 |
|---|---|
| `fx` | 粒子・3D マテリアル・花火・稲妻・爆発・水しぶき・炎・血・シャボン玉の動きと描画 (`src/fx_*.rs`・`src/hanabi.rs`・`src/hanabi/`・`src/thunder.rs`・`src/thunder/`・`src/explosion.rs`・`src/splash.rs`・`src/blaze.rs`・`src/blood.rs`・`src/bubble.rs`・`src/look.rs`・`src/figure.rs`・`src/shape.rs`・`src/math.rs`・`src/material.rs`・`src/palette.rs`・`src/rng.rs`) |
| `app` | 起動・窓・入力・メニューバー・設定ファイル (`src/main.rs`・`src/displays.rs`・`src/fx_input_tap.rs`・`src/status_menu.rs`・`src/permission.rs`・`src/config.rs`) |
| `settings` | 設定パネルとプレビュー (`src/settings_ui.rs`・`src/preview.rs`) |
| `packaging` | `.app` の組み立てとアイコン (`packaging/`・`scripts/`・`assets/`) |
| `workspace` | Cargo・lock・README・ライセンス・配布設定 |

- 並行して作業するときは `sf ws create <名前>` の作業場所で編集・ビルド・vup する
- ファイルを足したら `sf status -c` で漏れを見て `sf module paths add <module> <path>`

## 確認

- `cargo test` には実 GPU に描いて画素を見るテストが入っている (GPU が無ければ飛ばす)
- App Store 版 (`--features app-store`) は `typed` と Blood が無く、何のキーかを読まない。
  入力や形を触ったら `cargo test --features app-store` も通す
- 3D の見た目は音ゲーの打鍵の光が手本: 叩いた瞬間に出て、0.5 秒前後で消える。長く漂う物は足さない
  (一覧と長さは `src/material.rs` の `LINEUP`、早回しは `src/look.rs` の `paced`)
- 花火と全マテリアルの見た目は `HANABIFX_SNAPSHOT_DIR=<dir> cargo test -- --ignored 見た目を書き出す` で書き出して見る
- デバッグ版を起動すると、はみ出した要素に黄色と黒の縞が出る (sabitori の開発用表示)。
  画面に出して確かめるときはリリース版を使う
