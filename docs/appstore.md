# App Store に載せる内容

App Store Connect に入れる文章と設定の控え。文字数の上限は見出しに書いた。

## 共通

| 項目 | 値 |
|---|---|
| 名前 | hanabifx |
| Bundle ID | com.mutafika.hanabifx |
| 価格 | $4.99 (日本 ¥800)、買い切り |
| カテゴリ | エンターテインメント (副: ユーティリティ) |
| プライバシーポリシー | https://github.com/Mutafika/hanabifx/blob/master/PRIVACY.md |
| サポート | https://github.com/Mutafika/hanabifx/blob/master/SUPPORT.md |
| App のプライバシー | データを収集しない |
| 動く環境 | macOS 14 以降、Apple シリコン |
| スクリーンショット | 2560×1600 (1〜10 枚) |

## 日本語

### サブタイトル (30)

打鍵とクリックに、小さな花火を

### プロモーション用テキスト (170)

キーを叩くたび、クリックするたび、カーソルの位置で光がはじけます。いつもの作業が、少しだけ楽しくなります。

### キーワード (100)

花火,キーボード,タイピング,クリック,エフェクト,パーティクル,カーソル,演出,デスクトップ,メニューバー,3D

### 説明 (4000)

キーを叩くと、花火が上がる。

hanabifx は、キー入力とクリックに合わせて、カーソルの位置に光の演出を出すメニューバーアプリです。どのアプリを使っていても動き、演出は一瞬で消えるので、作業の邪魔をしません。

■ 選べる演出
・火花、稲妻、花火、爆発、炎、ガラス、氷、水、シャボン玉など、16 種類の 3D 演出
・丸、星、ハートなどが飛び散る、軽い 2D 演出
・左クリック、右クリック、ダブルクリック、キー入力に、それぞれ別の演出

■ 好みに調整
・大きさ、勢い、長さ、広がりなどを自由に変更
・変えた結果は、設定画面のプレビューですぐに確認

■ じゃまをしない
・演出の上からでも、いつもどおりクリックできます
・複数のディスプレイに対応
・メニューバーからいつでも一時停止

■ プライバシー
・どのキーが押されたかは読みません
・通信をせず、情報を集めません

キー入力の演出には、macOS の「入力監視」の許可が必要です。クリックの演出は、許可がなくても動きます。

※ 光が短く点滅する演出があります。光の刺激に敏感な方はご注意ください。

## English

### Subtitle (30)

Fireworks for every keystroke

### Promotional text (170)

Every key you press and every click you make bursts into light right at your cursor. A little more fun in everything you do.

### Keywords (100)

keyboard,typing,click,effects,particles,cursor,mouse,desktop,menu bar,sparks,overlay,3D,fun

### Description (4000)

Press a key. Get fireworks.

hanabifx is a menu bar app that sets off a burst of light at your cursor whenever you type or click. It works in every app, and each effect is gone in a flash, so it stays out of your way.

CHOOSE YOUR EFFECT
• 16 3D effects, including sparks, lightning, fireworks, explosions, fire, glass, ice, water and bubbles
• Lightweight 2D bursts of dots, stars, hearts and more
• A different effect for left click, right click, double click and key press

MAKE IT YOURS
• Adjust size, speed, duration, spread and more
• See every change right away in the live preview

STAYS OUT OF YOUR WAY
• Click straight through the effects
• Works across multiple displays
• Pause anytime from the menu bar

PRIVATE BY DESIGN
• Never reads which key you pressed
• No network connections, no data collection

Key press effects need the macOS Input Monitoring permission. Click effects work without it.

Note: Some effects flash briefly. Please take care if you are sensitive to flashing lights.

## 審査への説明 (App Review Notes)

hanabifx is a menu bar app with no Dock icon. After launch, look for the sparkle icon in the menu bar.

Why Input Monitoring is needed: hanabifx draws a visual effect at the cursor each time a key is pressed in any app. It uses a listen-only event tap (CGEventTap, key down events only) solely to know that a key press happened. It does not read which key was pressed, and it does not store, log or transmit any input. The app has no network entitlement.

How to test:
1. Launch the app and click anywhere. An effect appears at the cursor. No permission is needed for this.
2. Allow hanabifx in System Settings > Privacy & Security > Input Monitoring, then relaunch if macOS asks.
3. Type in any app. An effect appears at the cursor for each key press.
4. Choose the settings item in the menu bar menu to change effects, or pause.

No account or sign-in is required.
