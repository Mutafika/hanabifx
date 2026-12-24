//! hanabifx — press keys / clicks, get fireworks.
//!
//! 全画面の click-through 透明 NSWindow を 1 枚張って、 sabitori で
//! 2D パーティクルと 3D マテリアル (murakumo) を描く単機能アプリ。 入力は
//! addGlobalMonitorForEventsMatchingMask で他アプリ宛イベントもフックして
//! burst を spawn する。
//!
//! fx 全画面は常に sabitori の extra window (`scene_3d = true`) に描く。
//! 3D を差し込めるのが extra だけなので。 primary は設定パネルを出している
//! 間はパネル、 そうでなければ (0, 0) の 1x1 click-through 窓 (event loop を
//! 回すためだけに居る — 経緯は `hide_settings_window`)。 設定パネルは
//! `--edit` 起動か、 メニューバーの花火アイコン ([`status_menu`]) から開く。
//!
//! スコープ:
//! - 単一ディスプレイ (primary)。 multi-display は未対応
//! - 設定 GUI: +/- ボタン (drag slider 無し) で各 param を編集、 変更は
//!   即時 fx 反映 + TOML 永続化

mod blaze;
mod blood;
mod bubble;
mod config;
mod explosion;
mod figure;
mod fx_3d;
mod fx_3d_render;
mod fx_input_tap;
mod fx_particle;
mod fx_pool;
mod hanabi;
mod look;
mod material;
mod math;
mod palette;
mod permission;
mod preview;
mod rng;
mod settings_ui;
mod shape;
mod splash;
mod status_menu;
mod thunder;
mod tornado;
mod vapor;

use std::sync::{Arc, Mutex};

use sabitori::{div, BackdropBlur, DeclarativeApp, Element, ExtraWindow, ViewContext};
use settings_ui::Trigger;

#[cfg(target_os = "macos")]
use objc2::{rc::Retained, AnyThread, MainThreadMarker};
#[cfg(target_os = "macos")]
use objc2_app_kit::{
    NSAppearance, NSAppearanceCustomization, NSAppearanceNameDarkAqua, NSApplication,
    NSApplicationActivationPolicy, NSColor, NSFloatingWindowLevel, NSImage, NSScreen, NSView,
    NSWindow, NSWindowCollectionBehavior,
};
#[cfg(target_os = "macos")]
use objc2_foundation::NSData;
#[cfg(target_os = "macos")]
use raw_window_handle::{HasWindowHandle, RawWindowHandle};

/// オーバーレイ / 設定パネル共通の collection behavior。 全 Space に出し
/// (CanJoinAllSpaces)、 Space 切り替えで付いて回らず (Stationary)、 ⌘` の
/// ウィンドウ巡回にも Mission Control にも載せない (IgnoresCycle)。
#[cfg(target_os = "macos")]
const OVERLAY_COLLECTION_BEHAVIOR: NSWindowCollectionBehavior =
    NSWindowCollectionBehavior::CanJoinAllSpaces
        .union(NSWindowCollectionBehavior::Stationary)
        .union(NSWindowCollectionBehavior::IgnoresCycle);

/// 設定パネルの window level。 fx オーバーレイ (floating = 3) より上、
/// menu bar (25) より下。 ユーザーがメニューバーを操作できる高さに留める。
#[cfg(target_os = "macos")]
const SETTINGS_WINDOW_LEVEL: isize = NSFloatingWindowLevel + 1;

/// プレビュー窓の level。 設定パネルのすぐ上に重ねる。
#[cfg(target_os = "macos")]
const PREVIEW_WINDOW_LEVEL: isize = SETTINGS_WINDOW_LEVEL + 1;

/// 粒子が飛んでいる間の tick/描画間隔 (≈120Hz)。 ProMotion で native、
/// 60Hz でも vsync に綺麗に載る。
const FRAME_INTERVAL_ACTIVE: std::time::Duration = std::time::Duration::from_millis(8);
/// 粒子が居ない間の間隔 (≈60Hz)。 どのみち描かないので刻みを緩める。
const FRAME_INTERVAL_IDLE: std::time::Duration = std::time::Duration::from_millis(16);

/// fx を描く extra window の key。
const FX_WINDOW_KEY: &str = "fx";
/// 設定パネルのプレビュー枠に重ねる extra window の key。 パネル表示中だけ居る。
const PREVIEW_WINDOW_KEY: &str = "preview";
/// 設定パネルを出さない時の primary window の大きさ (論理 px)。
const HIDDEN_PRIMARY_SIZE: (f32, f32) = (1.0, 1.0);

/// プライマリ NSScreen の論理サイズ (top-left origin)。 NSScreen が
/// 存在しないヘッドレス環境では 1920x1080 にフォールバック。
#[cfg(target_os = "macos")]
fn primary_screen_size() -> (f32, f32) {
    let mtm = match MainThreadMarker::new() {
        Some(m) => m,
        None => return (1920.0, 1080.0),
    };
    let Some(primary) = NSScreen::screens(mtm).firstObject() else {
        return (1920.0, 1080.0);
    };
    let frame = primary.frame();
    (frame.size.width as f32, frame.size.height as f32)
}

#[cfg(not(target_os = "macos"))]
fn primary_screen_size() -> (f32, f32) {
    (1920.0, 1080.0)
}

/// メニュー操作 1 回分の結果。
struct MenuOutcome {
    redraw: bool,
    config_changed: bool,
}

struct HanabiFx {
    /// 全画面 fx のプール。 入力タップと共有する。
    fx: Arc<Mutex<fx_pool::FxPools>>,
    /// 全画面 fx window の 3D。
    fx_scene: fx_3d_render::SceneSlot,
    /// 設定パネルのプレビュー (全画面 fx とは別のプール)。
    preview: preview::PreviewStage,
    /// プレビュー窓の 3D。 窓を閉じたら手放す。
    preview_scene: fx_3d_render::SceneSlot,
    /// extra window の組み直し (プレビュー窓の出し入れ) 待ち。
    /// `take_window_reconcile` で 1 回だけ立てて返す。
    window_reconcile: bool,
    /// キー入力の許可待ち。 許可されたら監視を付け直す。
    key_access: permission::KeyAccess,
    cfg: Arc<Mutex<config::Config>>,
    /// プライマリディスプレイの論理サイズ。 `Arc<Mutex<...>>` で共有してる
    /// のは、 macOS のディスプレイ構成変更 (`NSApplicationDidChangeScreen-
    /// ParametersNotification` — スリープ復帰 / モニタ抜き差し / 解像度変更)
    /// を `register_display_change_observer` が監視して、 ここの値を生かし
    /// たまま入れ替えるため。 起動時に 1 回だけキャプチャしてた頃は、
    /// 復帰後に Y 反転と window 矩形がずれて花火が見当違いの位置に出る
    /// バグになっていた。 `fx_input_tap::start` も同じ Arc を持っていて、
    /// 各イベントで `.1` を読み直すことで Y 反転が自動追従する。
    screen_size: Arc<Mutex<(f32, f32)>>,
    edit_mode: bool,
    active_trigger: Trigger,
    /// Primary window への参照。 set_window コールバックで埋まる。
    /// `Done` ボタンで primary を 1x1 click-through 化する時に必要。
    primary_window: Option<Arc<winit::window::Window>>,
    /// fx extra window を AppKit の display-change observer にも見せるための
    /// 共有スロット。 observer は `main()` で `sabitori::run_declarative`
    /// より前に登録するので、 `set_extra_window` で後から埋める。
    fx_window_slot: Arc<Mutex<Option<Arc<winit::window::Window>>>>,
    /// 設定パネルで「Done」 を押された後の状態。 view() を空 div に
    /// 切り替えて余計な layout コストも避ける。
    settings_hidden: bool,
    /// 前フレームで粒子が居たかどうか。 粒子が「居る → 全消滅」 の遷移を
    /// 検知して、 消滅した最終フレームを 1 回余分に redraw するために使う。
    /// これが無いと poll_dirty が一足早く false を返してしまい、 直前
    /// フレームに描いた粒子が画面に焼き付いたまま残る (mouse 単発クリックで
    /// 顕在化、 連打する keyboard では新粒子が来るので気付きにくい)。
    had_particles_last_frame: bool,
}

impl HanabiFx {
    /// 設定パネル (primary window) を 1x1 click-through window 化して
    /// 「画面の隅に超小さく見えない状態」 で alive にする。
    ///
    /// 試行錯誤の経緯:
    /// - `[NSWindow orderOut:]` → 一瞬のフリーズ (macOS の hide 遷移)
    /// - winit `set_visible(false)` → mouse fx が止まる (loop pump 異常)
    /// - 画面外 `(−10000, −10000)` 移動 → particle tick 自体が止まる
    ///   (off-screen window は AppKit の active set から外れて run loop が
    ///   throttle される模様)
    ///
    /// 1x1 click-through を (0, 0) に置くだけなら winit/AppKit はそれを
    /// 正規の active window として扱い続けるので fx extra の redraw cadence
    /// が維持される。 view 側で `settings_hidden` フラグを見て空 div を返す
    /// ようにしてるので 1px の中身は空 = 完全に視認不能。
    #[cfg(target_os = "macos")]
    fn hide_settings_window(&mut self) {
        use winit::dpi::{LogicalPosition, LogicalSize};
        if let Some(window) = self.primary_window.as_ref() {
            let _ = window.request_inner_size(LogicalSize::new(1.0, 1.0));
            window.set_outer_position(LogicalPosition::new(0.0, 0.0));
            // click-through + 透明 (元の primary 透明設定を維持) + level 3 に
            // することで「もし 1px が見えても」 黒点が出ないようにする。
            configure_fx_window(window);
        }
        set_dock_visible(false);
        self.settings_hidden = true;
        self.on_settings_visibility_changed();
    }

    #[cfg(not(target_os = "macos"))]
    fn hide_settings_window(&mut self) {
        self.settings_hidden = true;
        self.on_settings_visibility_changed();
    }

    /// 設定パネルが見えているか (= プレビューを回すか)。
    fn settings_visible(&self) -> bool {
        self.edit_mode && !self.settings_hidden
    }

    /// パネルの出し入れに合わせてプレビュー窓を出し入れする。 閉じる時は
    /// プレビューの粒子と GPU 資源も捨てる。
    fn on_settings_visibility_changed(&mut self) {
        self.window_reconcile = true;
        if !self.settings_visible() {
            self.preview.reset();
            self.preview_scene.release();
        }
    }

    /// `hide_settings_window` の逆: 1x1 の primary を設定パネルの大きさに
    /// 戻して画面中央に出す。 常駐 (`--edit` なし) 起動でもメニューバーから
    /// 開けるよう、 ここで edit モードに入る。
    #[cfg(target_os = "macos")]
    fn show_settings_window(&mut self) {
        use winit::dpi::{LogicalPosition, LogicalSize};
        self.edit_mode = true;
        self.settings_hidden = false;
        set_dock_visible(true);
        if let Some(window) = self.primary_window.as_ref() {
            let (pw, ph) = settings_ui::panel_size();
            let (x, y) = self.settings_position();
            let _ = window.request_inner_size(LogicalSize::new(pw, ph));
            window.set_outer_position(LogicalPosition::new(x, y));
            configure_settings_window(window);
            window.focus_window();
            window.request_redraw();
        }
        self.on_settings_visibility_changed();
    }

    #[cfg(not(target_os = "macos"))]
    fn show_settings_window(&mut self) {
        self.edit_mode = true;
        self.settings_hidden = false;
        self.on_settings_visibility_changed();
    }

    /// 設定パネルを置く位置 (画面中央)。 fx の live preview は cursor 周りに
    /// 散るので、 パネル自体に隠れる範囲は妥協してもらう前提。
    fn settings_position(&self) -> (f32, f32) {
        let (pw, ph) = settings_ui::panel_size();
        let (sw, sh) = self.screen_size_now();
        ((sw - pw) * 0.5, (sh - ph) * 0.5)
    }

    /// プレビュー窓の画面上の位置と大きさ。 パネルの位置 + 枠のオフセット。
    fn preview_window_frame(&self) -> ((f32, f32), (f32, f32)) {
        let (px, py) = self.settings_position();
        let (x, y, w, h) = settings_ui::preview_rect();
        ((px + x, py + y), (w, h))
    }

    fn preview_size(&self) -> (f32, f32) {
        self.preview_window_frame().1
    }

    /// extra window の key に対応する 3D の置き場。
    fn scene_slot(&mut self, key: &str) -> Option<&mut fx_3d_render::SceneSlot> {
        match key {
            FX_WINDOW_KEY => Some(&mut self.fx_scene),
            PREVIEW_WINDOW_KEY => Some(&mut self.preview_scene),
            _ => None,
        }
    }

    /// メニューバーから来た操作で状態を変える。 保存は呼び出し側
    /// ([`Self::poll_dirty`]) が [`MenuOutcome::config_changed`] を見て行う
    /// (テストで本物の設定ファイルに書かないため)。
    fn handle_menu_command(&mut self, cmd: status_menu::MenuCommand) -> MenuOutcome {
        use status_menu::MenuCommand;
        match cmd {
            MenuCommand::GrantKeyAccess => {
                permission::open_settings();
                MenuOutcome { redraw: false, config_changed: false }
            }
            MenuCommand::OpenSettings => {
                self.show_settings_window();
                MenuOutcome { redraw: true, config_changed: false }
            }
            MenuCommand::TogglePause => {
                if let Ok(mut cfg) = self.cfg.lock() {
                    cfg.enabled = !cfg.enabled;
                }
                // 設定パネルが出ていれば enabled トグルの表示も変わる。
                MenuOutcome { redraw: self.edit_mode && !self.settings_hidden, config_changed: true }
            }
            MenuCommand::Quit => std::process::exit(0),
        }
    }

    /// 生きている粒子が 1 つでもあるか。 lock 失敗時は false (毒された
    /// Mutex で描画を回し続けるより止める方が安全)。
    fn particles_alive(&self) -> bool {
        self.fx.lock().map(|s| !s.is_empty()).unwrap_or(false)
    }

    /// 共有された `screen_size` を 1 回読んで返すヘルパー。 lock 失敗時は
    /// `primary_screen_size` フォールバック値 (1920x1080) を返す。 ロックは
    /// メインスレッドからしか触られないので衝突はしないが、 poison だけは
    /// 念のため握り潰す。
    fn screen_size_now(&self) -> (f32, f32) {
        match self.screen_size.lock() {
            Ok(g) => *g,
            Err(_) => (1920.0, 1080.0),
        }
    }

    /// 設定変更を TOML に永続化。 失敗してもログだけ吐いて続行 (起動後に
    /// 書けない理由は通常 permission / disk full 系で、 fatal にしない方が
    /// アプリとして親切)。
    fn persist_config(&self) {
        let snapshot = match self.cfg.lock() {
            Ok(g) => *g,
            Err(_) => return,
        };
        status_menu::set_paused(!snapshot.enabled);
        if let Err(e) = save_config(&snapshot) {
            eprintln!("[hanabifx] config persist failed: {e}");
        }
    }

    fn fx_overlay_view(&self) -> Element {
        self.fx.lock().map(|s| s.view_2d()).unwrap_or_else(|_| div())
    }
}

impl DeclarativeApp for HanabiFx {
    fn title(&self) -> &str {
        "hanabifx"
    }

    fn size(&self) -> (f32, f32) {
        if self.edit_mode {
            settings_ui::panel_size()
        } else {
            HIDDEN_PRIMARY_SIZE
        }
    }

    fn position(&self) -> Option<(f32, f32)> {
        if self.edit_mode {
            Some(self.settings_position())
        } else {
            Some((0.0, 0.0))
        }
    }

    fn min_size(&self) -> (f32, f32) {
        (1.0, 1.0)
    }

    fn decorations(&self) -> bool {
        false
    }

    fn transparent(&self) -> bool {
        // 常に透明。 edit モードの settings パネル本体は自前で .bg(BG) を
        // 95% alpha で塗ってるので透明 NSWindow でも見た目は崩れない。
        // 透明にしておくと Done 後に primary を 1x1 click-through 化して
        // 「実質非表示・event loop は alive」 状態にできる (winit/AppKit に
        // window 不在を悟られないので fx tick が止まらない)。
        true
    }

    fn backdrop_blur(&self) -> Option<BackdropBlur> {
        None
    }

    /// Primary window の NSWindow 設定。 edit モード時は通常 panel、 そうで
    /// なければ fx click-through オーバーレイ。
    #[cfg(target_os = "macos")]
    fn macos_configure_window(&self, window: &winit::window::Window) {
        if self.edit_mode {
            configure_settings_window(window);
        } else {
            configure_fx_window(window);
        }
    }

    fn extra_windows(&self) -> Vec<ExtraWindow> {
        let overlay = |key: &str, size, position| ExtraWindow {
            key: key.to_string(),
            title: format!("hanabifx-{key}"),
            size,
            position: Some(position),
            min_size: (1.0, 1.0),
            transparent: true,
            decorations: false,
            backdrop_blur: None,
            backdrop_blur_top_strip_height: None,
            scene_3d: true,
            // 花火の窓は作業中のアプリから焦点を奪わない。
            active: false,
            ..ExtraWindow::default()
        };
        // fx: 起動時点の画面サイズ。 ディスプレイ構成が変わったら
        // `register_display_change_observer` が `set_extra_window` で
        // 受け取った実 window を resize する。
        let mut windows = vec![overlay(FX_WINDOW_KEY, self.screen_size_now(), (0.0, 0.0))];
        if self.settings_visible() {
            let (position, size) = self.preview_window_frame();
            windows.push(overlay(PREVIEW_WINDOW_KEY, size, position));
        }
        windows
    }

    fn take_window_reconcile(&mut self) -> bool {
        std::mem::take(&mut self.window_reconcile)
    }

    #[cfg(target_os = "macos")]
    fn macos_configure_extra_window(&self, key: &str, window: &winit::window::Window) {
        match key {
            FX_WINDOW_KEY => configure_fx_window(window),
            PREVIEW_WINDOW_KEY => configure_click_through_window(window, PREVIEW_WINDOW_LEVEL),
            _ => {}
        }
    }

    fn view_for(&self, key: &str, _ctx: &ViewContext) -> Element {
        match key {
            FX_WINDOW_KEY => self.fx_overlay_view(),
            PREVIEW_WINDOW_KEY => self.preview.pools().view_2d(),
            _ => div(),
        }
    }

    fn setup_extra_scene(&mut self, key: &str, ctx: &sabitori::GpuContext) {
        if let Some(scene) = self.scene_slot(key) {
            scene.setup(ctx);
        }
    }

    fn on_resize_extra_scene(&mut self, key: &str, ctx: &sabitori::GpuContext) {
        if let Some(scene) = self.scene_slot(key) {
            scene.resize(ctx);
        }
    }

    fn render_extra_scene(&mut self, key: &str, ctx: &mut sabitori::SceneRenderContext) {
        match key {
            FX_WINDOW_KEY => {
                let Ok(state) = self.fx.lock() else { return };
                self.fx_scene.render(ctx, &state.d3);
            }
            PREVIEW_WINDOW_KEY => self.preview_scene.render(ctx, &self.preview.pools().d3),
            _ => {}
        }
    }

    fn view(&self, _ctx: &ViewContext) -> Element {
        if !self.edit_mode || self.settings_hidden {
            // primary は 1x1 click-through 窓 (event loop 駆動のためだけに
            // alive)。 fx は extra 側が描くので view 出力は空でいい。
            return div();
        }
        let cfg = match self.cfg.lock() {
            Ok(g) => *g,
            Err(_) => config::Config::default(),
        };
        settings_ui::view(&cfg, self.active_trigger)
    }

    fn on_click(&mut self, id: &str) {
        if !self.edit_mode {
            return;
        }
        let mut cfg_guard = match self.cfg.lock() {
            Ok(g) => g,
            Err(_) => return,
        };
        match settings_ui::handle_click(id, &mut cfg_guard, self.active_trigger) {
            settings_ui::ClickEffect::None => {}
            settings_ui::ClickEffect::Changed => {
                drop(cfg_guard);
                self.persist_config();
            }
            settings_ui::ClickEffect::SwitchTab(t) => {
                drop(cfg_guard);
                self.active_trigger = t;
            }
            settings_ui::ClickEffect::ReplayPreview => {
                drop(cfg_guard);
                self.preview.replay();
            }
            settings_ui::ClickEffect::HideSettings => {
                drop(cfg_guard);
                self.hide_settings_window();
            }
            settings_ui::ClickEffect::Quit => {
                std::process::exit(0);
            }
        }
    }

    fn set_window(&mut self, window: Arc<winit::window::Window>) {
        self.primary_window = Some(window);
        // NSApp が立ち上がった後 (= 最初の window ができた時) に出す。
        #[cfg(target_os = "macos")]
        if let Some(mtm) = MainThreadMarker::new() {
            let paused = self.cfg.lock().map(|c| !c.enabled).unwrap_or(false);
            if status_menu::install(mtm, paused) && !permission::request() {
                status_menu::set_key_access_missing(true);
                self.key_access.wait(std::time::Instant::now());
            }
        }
    }

    fn set_extra_window(&mut self, key: &str, window: Arc<winit::window::Window>) {
        if key != FX_WINDOW_KEY {
            return;
        }
        // poison は握り潰す — 今回のディスプレイ追従が効かないだけで、
        // 入力や描画は止まらない。
        if let Ok(mut slot) = self.fx_window_slot.lock() {
            *slot = Some(window);
        }
    }

    fn lazy_render(&self) -> bool {
        true
    }

    /// 粒子が生きている間は毎フレーム動く = sabitori 0.9+ の規約どおり
    /// `is_animating` で名乗る。 名乗らないと lazy_render がループを park して
    /// 次の入力まで粒子が止まる。
    fn is_animating(&self) -> bool {
        // 設定パネルが出ている間はプレビューが繰り返し上がり続ける。
        self.particles_alive() || self.settings_visible()
    }

    /// 粒子が「居る → 全消滅」 の遷移フレームだけ 1 回 true。 消滅した最終
    /// フレームを描かせて画面をクリアするための口で、 継続的な動きは
    /// [`Self::is_animating`] 側が持つ。 これを怠ると直前フレームに描いた
    /// 粒子が wgpu surface に焼き付いたまま残る (mouse 単発クリックで顕在化、
    /// 連打する keyboard では新粒子が来るので気付きにくい)。
    fn poll_dirty(&mut self) -> bool {
        // メニューバーの操作はここで拾う (待機中も 16ms 刻みで呼ばれる)。
        let mut redraw = false;
        let mut config_changed = false;
        if self.key_access.poll(std::time::Instant::now(), permission::granted) {
            fx_input_tap::reinstall_global();
            status_menu::set_key_access_missing(false);
        }
        for cmd in status_menu::drain() {
            let outcome = self.handle_menu_command(cmd);
            redraw |= outcome.redraw;
            config_changed |= outcome.config_changed;
        }
        if config_changed {
            self.persist_config();
        }
        if redraw {
            return true;
        }
        if self.particles_alive() {
            self.had_particles_last_frame = true;
            return false;
        }
        if self.had_particles_last_frame {
            self.had_particles_last_frame = false;
            return true;
        }
        false
    }

    fn target_frame_interval(&self) -> std::time::Duration {
        if self.is_animating() {
            FRAME_INTERVAL_ACTIVE
        } else {
            FRAME_INTERVAL_IDLE
        }
    }

    fn tick(&mut self, dt: f32) {
        if let Ok(mut s) = self.fx.lock() {
            s.tick(dt);
        }
        if self.settings_visible() {
            let params = self.cfg.lock().map(|c| *self.active_trigger.params(&c)).unwrap_or_default();
            let size = self.preview_size();
            self.preview.tick(dt, self.active_trigger, &params, size);
        }
    }
}

/// winit の window handle から NSWindow を取り出す。 AppKit 以外の handle
/// (ヘッドレス / 他プラットフォーム) と、 まだ window に載っていない view は
/// `None`。
#[cfg(target_os = "macos")]
fn ns_window(window: &winit::window::Window) -> Option<Retained<NSWindow>> {
    let handle = window.window_handle().ok()?;
    let RawWindowHandle::AppKit(appkit) = handle.as_raw() else {
        return None;
    };
    // SAFETY: winit は AppKit backend で有効な NSView を返す。 メインスレッド
    // 以外から呼ばれない (呼び出し元は全部 winit のコールバック内)。
    let view: &NSView = unsafe { appkit.ns_view.cast::<NSView>().as_ref() };
    view.window()
}

/// fx オーバーレイ NSWindow: click-through, floating level, all-spaces, 透明。
#[cfg(target_os = "macos")]
fn configure_fx_window(window: &winit::window::Window) {
    configure_click_through_window(window, NSFloatingWindowLevel);
}

/// 描くだけの透明 NSWindow (fx オーバーレイ / プレビュー): click-through、
/// 全 Space、 影なし、 動かせない。 `level` だけ用途で変える。
#[cfg(target_os = "macos")]
fn configure_click_through_window(window: &winit::window::Window, level: isize) {
    let Some(ns_window) = ns_window(window) else {
        return;
    };
    ns_window.setIgnoresMouseEvents(true);
    ns_window.setLevel(level);
    ns_window.setCollectionBehavior(OVERLAY_COLLECTION_BEHAVIOR);
    ns_window.setHasShadow(false);
    ns_window.setMovable(false);
    ns_window.setMovableByWindowBackground(false);
    ns_window.setOpaque(false);
    ns_window.setBackgroundColor(Some(&NSColor::clearColor()));
}

/// 設定パネル NSWindow: 通常の floating panel、 mouse 受け取る、 dark appearance。
#[cfg(target_os = "macos")]
fn configure_settings_window(window: &winit::window::Window) {
    let Some(ns_window) = ns_window(window) else {
        return;
    };
    // メニューバーから開いた時は fx 用の click-through 設定が残っているので戻す。
    ns_window.setIgnoresMouseEvents(false);
    ns_window.setLevel(SETTINGS_WINDOW_LEVEL);
    ns_window.setCollectionBehavior(OVERLAY_COLLECTION_BEHAVIOR);
    ns_window.setAcceptsMouseMovedEvents(true);
    ns_window.setHidesOnDeactivate(false);
    // SAFETY: AppKit の定数文字列を読むだけ。
    let dark = unsafe { NSAppearanceNameDarkAqua };
    if let Some(appearance) = NSAppearance::appearanceNamed(dark) {
        ns_window.setAppearance(Some(&appearance));
    }
}

/// バイナリ埋め込みの `hanabifx.icns` を `NSApplication.setApplicationIconImage:`
/// に渡して dock icon にする。 Accessory policy 下では dock icon 自体が出ない
/// のでこの呼び出しは noop に近い。 失敗 (NSImage init 失敗等) は黙ってスキップ。
#[cfg(target_os = "macos")]
fn set_dock_icon(mtm: MainThreadMarker) {
    const ICON_BYTES: &[u8] = include_bytes!("../assets/icon/hanabifx.icns");
    let data = NSData::with_bytes(ICON_BYTES);
    let Some(image) = NSImage::initWithData(NSImage::alloc(), &data) else {
        return;
    };
    // SAFETY: メインスレッド (mtm 保持) から、 有効な NSImage を渡している。
    unsafe { NSApplication::sharedApplication(mtm).setApplicationIconImage(Some(&image)) };
}

/// `NSApplicationDidChangeScreenParametersNotification` を NSNotificationCenter
/// に購読して、 ディスプレイ構成 (スリープ復帰 / モニタ抜き差し / 解像度
/// 変更 / 主モニタ切替) が変わるたびに以下を行う:
///
/// 1. `primary_screen_size()` を再取得して共有 `screen_size` を入れ替える。
///    入力タップの Y 反転は毎イベントこれを読むので即座に新解像度へ追従。
/// 2. fx を描く extra window (`--edit` の有無に関係なく常に extra) を
///    新しいサイズに resize し、 (0, 0) に再配置する。 これが無いと
///    NSWindow は古い矩形のまま残り、 中身は描けてるのに画面外
///    だったり位置がずれて見える。 3D の surface は winit の Resized →
///    `on_resize_extra_scene` で作り直される。
///
/// primary (1x1 の駆動窓 / 設定パネル) は画面サイズに依存しないので触らない。
///
/// observer の token は永続保持しない。 NSNotificationCenter が block を
/// 自前で retain するので、 ローカルの `RcBlock` がスコープを抜けても
/// AppKit 側のコピーは生き続ける。 アプリ終了まで購読し続ける想定なので、
/// `removeObserver:` を呼ぶ手段は今は要らない。
#[cfg(target_os = "macos")]
fn register_display_change_observer(
    screen_size: Arc<Mutex<(f32, f32)>>,
    fx_window: Arc<Mutex<Option<Arc<winit::window::Window>>>>,
) {
    use block2::RcBlock;
    use objc2_app_kit::NSApplicationDidChangeScreenParametersNotification;
    use objc2_foundation::{NSNotification, NSNotificationCenter, NSOperationQueue};
    use std::ptr::NonNull;
    use winit::dpi::{LogicalPosition, LogicalSize};

    let block = RcBlock::new(move |_note: NonNull<NSNotification>| {
        // mainQueue で呼ばれることを下の addObserver... で指定してるので、
        // ここはメインスレッド。 NSScreen を触っても安全。
        let new_size = primary_screen_size();
        if let Ok(mut g) = screen_size.lock() {
            *g = new_size;
        }
        let window = match fx_window.lock() {
            Ok(g) => g.clone(),
            Err(_) => return,
        };
        if let Some(window) = window {
            // request_inner_size の戻り値 (即時反映できた論理サイズ) は
            // ここでは見ない — winit が後続の Resized イベントで sabitori
            // に伝えて surface の reconfigure を走らせるのでそれに任せる。
            let _ = window.request_inner_size(LogicalSize::new(new_size.0, new_size.1));
            window.set_outer_position(LogicalPosition::new(0.0, 0.0));
        }
    });

    let center = NSNotificationCenter::defaultCenter();
    // SAFETY: AppKit の extern static を読むだけ。 block は main queue で
    // 呼ばれ、 引数の NSNotification は使わない。 返る token は捨てる
    // (購読はプロセス寿命、 NSNotificationCenter が block を retain する)。
    let _token = unsafe {
        center.addObserverForName_object_queue_usingBlock(
            Some(NSApplicationDidChangeScreenParametersNotification),
            None,
            Some(&NSOperationQueue::mainQueue()),
            &block,
        )
    };
}

/// 設定パネルを出している間だけ dock に出す (Regular)。 キー入力を受けて
/// アプリ切替の対象にするため。 常駐中は Accessory で dock から消す。
/// dock icon のセットも出す時だけ: Accessory では何も出ないのに icns
/// (1.3MB / 複数解像度) を NSImage が展開してしまい、 常駐側で CG image に
/// 8MB 積む + ImageIO 一式をロードするだけになるので。
#[cfg(target_os = "macos")]
fn set_dock_visible(visible: bool) {
    let Some(mtm) = MainThreadMarker::new() else { return };
    let app = NSApplication::sharedApplication(mtm);
    if visible {
        app.setActivationPolicy(NSApplicationActivationPolicy::Regular);
        set_dock_icon(mtm);
        app.activate();
    } else {
        app.setActivationPolicy(NSApplicationActivationPolicy::Accessory);
    }
}

#[cfg(not(target_os = "macos"))]
fn set_dock_visible(_visible: bool) {}

/// `Config::config_path` と同じ場所に書き戻す。 載っているフィールドだけ
/// pretty toml で出力。
fn save_config(cfg: &config::Config) -> std::io::Result<()> {
    let path = dirs::config_dir()
        .unwrap_or_else(|| std::path::PathBuf::from("."))
        .join("hanabifx")
        .join("config.toml");
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let serialized = toml::to_string_pretty(cfg).map_err(std::io::Error::other)?;
    std::fs::write(path, serialized)
}

fn main() {
    let edit_mode = std::env::args().any(|a| a == "--edit");

    set_dock_visible(edit_mode);

    let cfg = Arc::new(Mutex::new(config::Config::load_or_create()));
    let fx = Arc::new(Mutex::new(fx_pool::FxPools::default()));
    // 共有 screen_size。 起動後にディスプレイ構成が変わると
    // `register_display_change_observer` が中身を更新する。 入力タップと
    // `HanabiFx` の view メソッド群が同じ Arc を持って毎回 lock して読む。
    let screen_size: Arc<Mutex<(f32, f32)>> = Arc::new(Mutex::new(primary_screen_size()));
    // fx window の共有スロット。 observer は `run_declarative` より前に
    // 登録するので、 `set_extra_window` で後から埋まる Arc 経由で見せる。
    let fx_window_slot: Arc<Mutex<Option<Arc<winit::window::Window>>>> =
        Arc::new(Mutex::new(None));

    // ディスプレイ構成変更 (`NSApplicationDidChangeScreenParametersNotification`)
    // を購読して、 共有 `screen_size` を更新しつつ fx window を
    // 新しい解像度に合わせて resize / reposition する。 これが無いと
    // スリープ復帰 / モニタ抜き差し後に Y 反転と window 矩形が起動時の
    // 古い値で固まり続けて、 花火が縦方向にずれる / 画面外に描かれる
    // バグになる。
    #[cfg(target_os = "macos")]
    register_display_change_observer(
        screen_size.clone(),
        fx_window_slot.clone(),
    );

    // 入力タップ。
    let tap_fx = fx.clone();
    let tap_cfg = cfg.clone();
    fx_input_tap::start(screen_size.clone(), move |trigger, x, y, typed_label| {
        tap_cfg.clear_poison();
        tap_fx.clear_poison();
        let snapshot = match tap_cfg.lock() {
            Ok(g) => *g,
            Err(_) => return,
        };
        if !snapshot.enabled {
            return;
        }
        let params = match trigger {
            fx_input_tap::FxTrigger::Mouse => snapshot.mouse,
            fx_input_tap::FxTrigger::MouseRight => snapshot.right,
            fx_input_tap::FxTrigger::MouseDouble => snapshot.double,
            fx_input_tap::FxTrigger::Key => snapshot.key,
        };
        if let Ok(mut s) = tap_fx.lock() {
            s.burst(x, y, &params, typed_label.as_deref());
        }
    });

    let app = HanabiFx {
        fx,
        fx_scene: Default::default(),
        preview: Default::default(),
        preview_scene: Default::default(),
        window_reconcile: false,
        key_access: Default::default(),
        cfg,
        screen_size,
        edit_mode,
        active_trigger: Trigger::Mouse,
        primary_window: None,
        fx_window_slot,
        settings_hidden: false,
        had_particles_last_frame: false,
    };
    sabitori::run_declarative(app);
}


#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::FxParams;

    fn app() -> HanabiFx {
        HanabiFx {
            fx: Arc::new(Mutex::new(fx_pool::FxPools::default())),
            fx_scene: Default::default(),
            preview: Default::default(),
            preview_scene: Default::default(),
            window_reconcile: false,
            key_access: Default::default(),
            cfg: Arc::new(Mutex::new(config::Config::default())),
            screen_size: Arc::new(Mutex::new((1920.0, 1080.0))),
            edit_mode: false,
            active_trigger: Trigger::Mouse,
            primary_window: None,
            fx_window_slot: Arc::new(Mutex::new(None)),
            settings_hidden: false,
            had_particles_last_frame: false,
        }
    }

    fn burst(app: &HanabiFx, lifetime: f32) {
        app.fx.lock().unwrap().d2.burst(
            10.0,
            10.0,
            &FxParams { lifetime, count: 4, ..FxParams::default() },
            None,
        );
    }

    #[test]
    fn 粒子が飛んでいる間は_is_animating_を名乗る() {
        // sabitori 0.9+ は「連続して動くもの」 を is_animating で見る。
        // 名乗らないと lazy_render がループを park して、 次の入力まで
        // 粒子が止まったままになる。
        let mut a = app();
        assert!(!a.is_animating(), "粒子が居なければ静止");
        burst(&a, 1.0);
        assert!(a.is_animating());
        a.tick(2.0);
        assert!(!a.is_animating(), "寿命切れで静止に戻る");
    }

    #[test]
    fn 全消滅した最初のフレームだけ_poll_dirty_が立つ() {
        // 消滅フレームを 1 回描かせないと、 最後に描いた粒子が wgpu surface に
        // 焼き付いたまま残る (単発クリックで顕在化したバグ)。
        let mut a = app();
        burst(&a, 0.5);
        assert!(!a.poll_dirty(), "動いている間は is_animating の担当");
        a.tick(1.0);
        assert!(a.poll_dirty(), "消えた最初のフレームでクリアを要求");
        assert!(!a.poll_dirty(), "その次のフレームからは静止");
    }

    #[test]
    fn _3d_burst_も_is_animating_に数える() {
        let mut a = app();
        a.fx.lock().unwrap().d3.burst(10.0, 10.0, &FxParams { lifetime: 0.5, ..FxParams::default() });
        assert!(a.is_animating());
        assert!(!a.poll_dirty(), "動いている間は is_animating の担当");
        a.tick(1.0);
        assert!(!a.is_animating());
        assert!(a.poll_dirty(), "3D が消えた最初のフレームもクリアを要求");
    }

    #[test]
    fn fx_は常に_3d_付き_extra_window_に描く() {
        // 3D を差し込めるのは extra だけ。 fx-only 起動でも extra を出す。
        let a = app();
        let extras = a.extra_windows();
        assert_eq!(extras.len(), 1);
        assert_eq!(extras[0].key, FX_WINDOW_KEY);
        assert!(extras[0].scene_3d);
        assert_eq!(a.size(), HIDDEN_PRIMARY_SIZE, "primary は 1x1 の駆動用");
    }

    #[test]
    fn メニューの一時停止は_enabled_を反転する() {
        let mut a = app();
        assert!(a.cfg.lock().unwrap().enabled);
        let outcome = a.handle_menu_command(status_menu::MenuCommand::TogglePause);
        assert!(outcome.config_changed, "保存が要る");
        assert!(!outcome.redraw, "設定パネルが閉じていれば描き直し不要");
        assert!(!a.cfg.lock().unwrap().enabled);
        a.handle_menu_command(status_menu::MenuCommand::TogglePause);
        assert!(a.cfg.lock().unwrap().enabled);
    }

    #[test]
    fn メニューから設定を開くと_edit_モードに入る() {
        let mut a = app();
        let outcome = a.handle_menu_command(status_menu::MenuCommand::OpenSettings);
        assert!(outcome.redraw);
        assert!(!outcome.config_changed);
        assert!(a.edit_mode);
        assert!(!a.settings_hidden);
    }

    #[test]
    fn プレビュー窓は設定パネルが出ている間だけ居る() {
        let mut a = app();
        assert!(a.extra_windows().iter().all(|w| w.key != PREVIEW_WINDOW_KEY), "常駐中は無い");
        assert!(!a.take_window_reconcile());

        a.handle_menu_command(status_menu::MenuCommand::OpenSettings);
        assert!(a.take_window_reconcile(), "開いたら窓を組み直す");
        assert!(!a.take_window_reconcile(), "要求は 1 回きり");
        let extras = a.extra_windows();
        let preview = extras.iter().find(|w| w.key == PREVIEW_WINDOW_KEY).expect("プレビュー窓");
        // パネル左上 + 枠のオフセットにぴったり重なる。
        let (px, py) = a.settings_position();
        let (x, y, w, h) = settings_ui::preview_rect();
        assert_eq!(preview.position, Some((px + x, py + y)));
        assert_eq!(preview.size, (w, h));
        assert!(preview.scene_3d, "3D のマテリアルもプレビューする");

        a.hide_settings_window();
        assert!(a.take_window_reconcile(), "閉じたら窓を組み直す");
        assert!(a.extra_windows().iter().all(|w| w.key != PREVIEW_WINDOW_KEY));
    }

    #[test]
    fn パネル表示中はプレビューが回り続ける() {
        let mut a = app();
        a.tick(0.1);
        assert!(a.preview.pools().is_empty(), "パネルが無ければ上げない");

        a.handle_menu_command(status_menu::MenuCommand::OpenSettings);
        assert!(a.is_animating(), "粒子が無くても止めない");
        a.tick(0.0);
        assert!(!a.preview.pools().is_empty(), "開いたらすぐ上がる");
        assert!(a.fx.lock().unwrap().is_empty(), "全画面 fx には混ざらない");

        a.hide_settings_window();
        assert!(a.preview.pools().is_empty(), "閉じたら捨てる");
        assert!(!a.is_animating());
    }

    #[test]
    fn プレビューは選んでいるタブの設定で上がる() {
        let mut a = app();
        a.handle_menu_command(status_menu::MenuCommand::OpenSettings);
        a.cfg.lock().unwrap().right.count = 7;
        a.on_click("tab-right");
        a.tick(0.0);
        assert_eq!(a.preview.pools().d2.particles.len(), 7);
    }

    #[test]
    fn 刻みは粒子の有無で切り替わる() {
        let a = app();
        assert_eq!(a.target_frame_interval(), FRAME_INTERVAL_IDLE);
        burst(&a, 1.0);
        assert_eq!(a.target_frame_interval(), FRAME_INTERVAL_ACTIVE);
    }
}
