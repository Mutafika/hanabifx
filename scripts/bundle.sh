#!/usr/bin/env bash
# hanabifx.app を組み立てる。
#
#   scripts/bundle.sh            # target/release/bundle/osx/hanabifx.app を作る
#   scripts/bundle.sh --install  # 作って ~/Applications に入れ、 起動し直す
#   scripts/bundle.sh --sandbox  # App Store と同じサンドボックス付きの、 確認用の別アプリを作る
#                                # (ID が違うので、 普段の設定や許可には触らない)
#   scripts/bundle.sh --appstore # App Store に上げる hanabifx.pkg を作る (上げはしない)。
#                                # 要る物が足りなければ、 最後に並べて失敗で終わる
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
BUILD="$VERSION"
CARGO_OPTS=(--release --locked)
SIGN_OPTS=(--force --options runtime --timestamp=none)
SIGN_KINDS=("Developer ID Application" "Apple Development")
ENTITLEMENTS="target/release/bundle/osx/$NAME.entitlements"
case "$MODE" in
  "" | --install) ;;
  --sandbox | --appstore)
    APP="target/release/bundle/osx/$NAME-${MODE#--}.app"
    CARGO_OPTS+=(--features app-store)
    SIGN_OPTS+=(--entitlements "$ENTITLEMENTS")
    mkdir -p "$(dirname "$ENTITLEMENTS")"
    cp packaging/macos/sandbox.entitlements "$ENTITLEMENTS"
    ;;
  *) echo "error: 知らない指定: $MODE" >&2; exit 1 ;;
esac
if [ "$MODE" = "--appstore" ]; then
  SIGN_KINDS=("Apple Distribution")
  # pkg に入れた時の名前のまま /Applications に入るので、 フォルダで分ける。
  APP="target/release/bundle/osx/appstore/$NAME.app"
  # 上げるたびに増えていないと受け付けてもらえない。
  BUILD="${BUILD_NUMBER:-$(git rev-list --count HEAD)}"
fi

cargo build "${CARGO_OPTS[@]}"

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
sed "s/@VERSION@/$VERSION/g; s/@BUILD@/$BUILD/g" packaging/macos/Info.plist > "$APP/Contents/Info.plist"
if [ "$MODE" = "--sandbox" ]; then
  plutil -replace CFBundleIdentifier -string "com.mutafika.$NAME.sandbox" "$APP/Contents/Info.plist"
  plutil -replace CFBundleName -string "$NAME sandbox" "$APP/Contents/Info.plist"
  plutil -replace CFBundleDisplayName -string "$NAME sandbox" "$APP/Contents/Info.plist"
fi
plutil -lint "$APP/Contents/Info.plist" >/dev/null

# 渡した種類の順に、 keychain にある最初の証明書。 無ければ "-"。
pick_identity() {
  local kind
  for kind in "$@"; do
    security find-identity -v 2>/dev/null \
      | sed -nE "s/^ *[0-9]+\) ([0-9A-F]{40}) \"$kind:.*/\1/p" | head -1 | grep . && return
  done
  echo "-"
}
SIGN_ID="${SIGN_ID:-$(pick_identity "${SIGN_KINDS[@]}")}"

MISSING=()
if [ "$MODE" = "--appstore" ]; then
  [ "$SIGN_ID" = "-" ] && MISSING+=("証明書 Apple Distribution")
  PROFILE="${PROFILE:-packaging/macos/appstore.provisionprofile}"
  BUNDLE_ID="$(plutil -extract CFBundleIdentifier raw "$APP/Contents/Info.plist")"
  APP_ID=""
  if [ -f "$PROFILE" ]; then
    INFO="$(security cms -D -i "$PROFILE")"
    from_profile() { plutil -extract "Entitlements.$1" raw -o - - <<<"$INFO"; }
    APP_ID="$(from_profile 'com\.apple\.application-identifier' || true)"
  fi
  if [ -n "$APP_ID" ] && [ "${APP_ID#*.}" = "$BUNDLE_ID" ]; then
    # 落とした時に付く目印 (quarantine) が残っていると、 審査に出す前に弾かれる。
    cp -X "$PROFILE" "$APP/Contents/embedded.provisionprofile"
    xattr -c "$APP/Contents/embedded.provisionprofile"
    plutil -insert 'com\.apple\.application-identifier' -string "$APP_ID" "$ENTITLEMENTS"
    plutil -insert 'com\.apple\.developer\.team-identifier' -string "${APP_ID%%.*}" "$ENTITLEMENTS"
  else
    MISSING+=("$BUNDLE_ID の Mac App Store 用プロファイル ($PROFILE)")
  fi
fi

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

if [ "$MODE" = "--appstore" ]; then
  PKG="target/release/bundle/osx/$NAME.pkg"
  PKG_OPTS=(--component "$APP" /Applications)
  INSTALLER_ID="$(pick_identity "3rd Party Mac Developer Installer")"
  if [ "$INSTALLER_ID" = "-" ]; then
    MISSING+=("証明書 Mac Installer Distribution")
  else
    PKG_OPTS+=(--sign "$INSTALLER_ID")
  fi
  productbuild "${PKG_OPTS[@]}" "$PKG"
  echo "Built $PKG ($VERSION, build $BUILD)"
  if [ "${#MISSING[@]}" -gt 0 ]; then
    echo "error: 足りない物があるので、 この pkg は App Store に上げられない:" >&2
    printf '  - %s\n' "${MISSING[@]}" >&2
    exit 1
  fi
fi
