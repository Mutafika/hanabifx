#!/usr/bin/env bash
# hanabifx.app を組み立てる。
#
#   scripts/bundle.sh            # target/release/bundle/osx/hanabifx.app を作る
#   scripts/bundle.sh --install  # 作って ~/Applications に入れ、 起動し直す
#   scripts/bundle.sh --sandbox  # App Store と同じサンドボックス付きの、 確認用の別アプリを作る
#                                # (ID が違うので、 普段の設定や許可には触らない)
#
# なぜ .app か: 素の実行ファイルには bundle id も bundleURL も無く、
# matcha のような「メニューバーアプリ一覧」 を作る側から見えない。 入力監視
# の許可も起動元のターミナルに付いてしまう。
#
# 署名: SIGN_ID が無ければ keychain の Developer ID Application → Apple
# Development → ad-hoc の順に選ぶ。 証明書で署名すると designated requirement が
# bundle id + 証明書になり、 作り直しても入力監視の許可が残る。 ad-hoc は
# cdhash 縛りなので作り直すたびに許可が外れる。 Hardened Runtime は公証
# (notarization) に要るので最初から付けておく。 公証自体はまだしていない。
set -euo pipefail
cd "$(dirname "$0")/.."

NAME="hanabifx"
VERSION="$(grep -m1 '^version' Cargo.toml | sed -E 's/.*"(.*)".*/\1/')"
MODE="${1:-}"
APP="target/release/bundle/osx/$NAME.app"
INSTALL_DIR="$HOME/Applications"
SIGN_OPTS=(--force --options runtime --timestamp=none)
if [ "$MODE" = "--sandbox" ]; then
  APP="target/release/bundle/osx/$NAME-sandbox.app"
  SIGN_OPTS+=(--entitlements packaging/macos/sandbox.entitlements)
fi

cargo build --release

# 使っていなくても、 名前が入っているだけで App Store の審査に落ちる物。
# (winit が元。 Cargo.toml の [patch.crates-io] が外れると戻ってくる)
PRIVATE_APIS='^ *_?(CGS(MainConnection|SetWindow)|_(helpCursor|zoom(In|Out)Cursor|windowResize|wantsKeyDownForEvent)|busyButClickableCursor)'
if { nm -u "target/release/$NAME"; strings -a - "target/release/$NAME"; } | grep -E "$PRIVATE_APIS"; then
  echo "error: macOS の非公開 API が入っている (上の名前)" >&2
  exit 1
fi

rm -rf "$APP"
mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Resources"
cp "target/release/$NAME" "$APP/Contents/MacOS/$NAME"
cp "assets/icon/$NAME.icns" THIRD-PARTY-LICENSES.html "$APP/Contents/Resources/"
sed "s/@VERSION@/$VERSION/g" packaging/macos/Info.plist > "$APP/Contents/Info.plist"
if [ "$MODE" = "--sandbox" ]; then
  plutil -replace CFBundleIdentifier -string "com.mutafika.$NAME.sandbox" "$APP/Contents/Info.plist"
  plutil -replace CFBundleName -string "$NAME sandbox" "$APP/Contents/Info.plist"
  plutil -replace CFBundleDisplayName -string "$NAME sandbox" "$APP/Contents/Info.plist"
fi
plutil -lint "$APP/Contents/Info.plist" >/dev/null

pick_identity() {
  local kind
  for kind in "Developer ID Application" "Apple Development"; do
    security find-identity -v -p codesigning 2>/dev/null \
      | sed -nE "s/^ *[0-9]+\) ([0-9A-F]{40}) \"$kind:.*/\1/p" | head -1 | grep . && return
  done
  echo "-"
}
SIGN_ID="${SIGN_ID:-$(pick_identity)}"
codesign "${SIGN_OPTS[@]}" --sign "$SIGN_ID" "$APP"
codesign --verify --strict "$APP"
[ "$SIGN_ID" = "-" ] && echo "note: ad-hoc 署名 — 作り直すたびに入力監視の許可が外れる"
echo "Built $APP ($VERSION)"

if [ "$MODE" = "--install" ]; then
  pkill -x "$NAME" 2>/dev/null && sleep 1 || true
  mkdir -p "$INSTALL_DIR"
  rm -rf "${INSTALL_DIR:?}/$NAME.app"
  cp -R "$APP" "$INSTALL_DIR/"
  open "$INSTALL_DIR/$NAME.app"
  echo "Installed $INSTALL_DIR/$NAME.app"
fi
