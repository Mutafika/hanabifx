//! hanabifx — press keys / clicks, get fireworks.
//!
//! 全画面の click-through 透明 NSWindow を 1 枚張って、 sabitori で
//! 2D パーティクルを描く単機能アプリ。 入力は addGlobalMonitorForEventsMatchingMask
//! で他アプリ宛イベントもフックして burst を spawn する。
//!
//! `--edit` フラグで起動すると、 primary view を設定パネルに、 fx 全画面を
//! sabitori の extra window に切り替える。 sabitori v1 の extra は input event
//! を受け取らないので、 GUI 操作の都合で「クリックを取りたい方」 を primary
//! にする必要があるため。
//!
//! v0 スコープ:
//! - 単一ディスプレイ (primary)。 multi-display は v0.1+
//! - 2D particle のみ。 3D (murakumo マテリアル) は v0.1+
//! - 設定 GUI: +/- ボタン (drag slider 無し) で各 param を編集、 変更は
//!   即時 fx 反映 + TOML 永続化

mod config;
mod fx_input_tap;
mod fx_particle;
mod settings_ui;

use std::sync::{Arc, Mutex};

use sabitori::{div, text, BackdropBlur, DeclarativeApp, Element, ExtraWindow, Px, ViewContext};
use settings_ui::Trigger;

#[cfg(target_os = "macos")]
use objc2::{msg_send, runtime::{AnyClass, AnyObject, Bool}};
#[cfg(target_os = "macos")]
use objc2_app_kit::NSScreen;
#[cfg(target_os = "macos")]
use objc2_foundation::MainThreadMarker;
#[cfg(target_os = "macos")]
use raw_window_handle::{HasWindowHandle, RawWindowHandle};

/// プライマリ NSScreen の論理サイズ (top-left origin)。 NSScreen が
/// 存在しないヘッドレス環境では 1920x1080 にフォールバック。
#[cfg(target_os = "macos")]
fn primary_screen_size() -> (f32, f32) {
    let mtm = match MainThreadMarker::new() {
        Some(m) => m,
        None => return (1920.0, 1080.0),
    };
    unsafe {
        let screens = NSScreen::screens(mtm);
        if screens.count() == 0 {
            return (1920.0, 1080.0);
        }
        let primary = screens.objectAtIndex(0);
        let frame = primary.frame();
        (frame.size.width as f32, frame.size.height as f32)
    }
}

#[cfg(not(target_os = "macos"))]
fn primary_screen_size() -> (f32, f32) {
    (1920.0, 1080.0)
}

struct HanabiFx {
    fx_state: Arc<Mutex<fx_particle::FxState>>,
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
    /// `primary_window` と同じ参照を AppKit observer 側にも見せるための
    /// 共有スロット。 observer は `main()` で `sabitori::run_declarative`
    /// より前に登録するので、 `set_window` で `primary_window` が埋まる
    /// よりも早い。 直接フィールドを覗けない都合上、 ここを使って
    /// 「埋まったら observer も見えるようになる」 経路を作っている。
    primary_window_slot: Arc<Mutex<Option<Arc<winit::window::Window>>>>,
    /// `--edit` 起動後に「Done」 を押された後の状態。 view() を空 div に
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
    /// 設定変更を TOML に永続化。 失敗してもログだけ吐いて続行 (起動後に
    /// 書けない理由は通常 permission / disk full 系で、 fatal にしない方が
    /// アプリとして親切)。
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
        self.settings_hidden = true;
    }

    #[cfg(not(target_os = "macos"))]
    fn hide_settings_window(&mut self) {
        self.settings_hidden = true;
    }

    #[cfg(not(target_os = "macos"))]
    fn hide_settings_window(&self) {}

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

    fn persist_config(&self) {
        let snapshot = match self.cfg.lock() {
            Ok(g) => *g,
            Err(_) => return,
        };
        if let Err(e) = save_config(&snapshot) {
            eprintln!("[hanabifx] config persist failed: {e}");
        }
    }

    fn fx_overlay_view(&self) -> Element {
        let st = match self.fx_state.lock() {
            Ok(g) => g,
            Err(_) => return div(),
        };
        let particles: Vec<Element> = st
            .particles
            .iter()
            .map(|p| {
                use fx_particle::ShapeKind;
                let d = p.radius * 2.0;
                let alpha = p.alpha();
                let c = p.color.with_alpha(alpha);
                match p.shape {
                    ShapeKind::Disc => div()
                        .pos(p.x - p.radius, p.y - p.radius)
                        .w(Px(d))
                        .h(Px(d))
                        .rounded_px(p.radius)
                        .bg(c),
                    ShapeKind::Square => div()
                        .pos(p.x - p.radius, p.y - p.radius)
                        .w(Px(d))
                        .h(Px(d))
                        .rounded_px(1.5)
                        .bg(c),
                    ShapeKind::Ring => div()
                        .pos(p.x - p.radius, p.y - p.radius)
                        .w(Px(d))
                        .h(Px(d))
                        .rounded_px(p.radius)
                        .border(2.0, c),
                    ShapeKind::Glyph(ch) => {
                        let font_size = p.radius * 2.6;
                        div()
                            .pos(p.x - p.radius * 1.2, p.y - p.radius * 1.2)
                            .w(Px(p.radius * 2.4))
                            .h(Px(p.radius * 2.4))
                            .flex_row()
                            .items_center()
                            .justify_center()
                            .children([text(ch.to_string()).font_size(font_size).color(c)])
                    }
                }
            })
            .collect();
        let (sw, sh) = self.screen_size_now();
        div()
            .w(Px(sw))
            .h(Px(sh))
            .children(particles)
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
            self.screen_size_now()
        }
    }

    fn position(&self) -> Option<(f32, f32)> {
        if self.edit_mode {
            // 画面中央に置く。 fx の live preview は cursor 周りに散るので、
            // パネル自体に隠れる範囲は妥協してもらう前提。
            let (pw, ph) = settings_ui::panel_size();
            let (sw, sh) = self.screen_size_now();
            Some(((sw - pw) * 0.5, (sh - ph) * 0.5))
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
        if self.edit_mode {
            vec![ExtraWindow {
                key: "fx".to_string(),
                title: "hanabifx-fx".to_string(),
                // 起動時点のサイズ。 起動後にディスプレイが変わると、
                // この extra fx ウィンドウ自体のサイズは追従しない (sabitori
                // v1 では extra をユーザコードから resize する API が無い)。
                // ただし `view_for("fx", ...)` が描く中身は `screen_size_now`
                // を読むので、 実描画レイアウトは新しいサイズに従う。 完全な
                // 追従は --edit を抜けて起動し直すまでお預け、 という v0 制約。
                size: self.screen_size_now(),
                position: Some((0.0, 0.0)),
                min_size: (1.0, 1.0),
                transparent: true,
                decorations: false,
                backdrop_blur: None,
                backdrop_blur_top_strip_height: None,
                scene_3d: false,
            }]
        } else {
            vec![]
        }
    }

    #[cfg(target_os = "macos")]
    fn macos_configure_extra_window(&self, key: &str, window: &winit::window::Window) {
        if key == "fx" {
            configure_fx_window(window);
        }
    }

    fn view_for(&self, key: &str, _ctx: &ViewContext) -> Element {
        if key == "fx" {
            self.fx_overlay_view()
        } else {
            div()
        }
    }

    fn view(&self, _ctx: &ViewContext) -> Element {
        if self.edit_mode {
            if self.settings_hidden {
                // Done 後: primary は 1x1 click-through window として残ってる
                // (event loop 駆動のためだけに alive)。 view 出力は空でいい。
                return div();
            }
            let cfg = match self.cfg.lock() {
                Ok(g) => *g,
                Err(_) => config::Config::default(),
            };
            settings_ui::view(&cfg, self.active_trigger)
        } else {
            self.fx_overlay_view()
        }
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
        self.primary_window = Some(window.clone());
        // 同じ Arc を observer 側にも見せる。 poison は握り潰す — observer の
        // ディスプレイ追従が一回スキップされるだけで、 次のディスプレイ変更
        // 時にまた拾うチャンスがある。
        if let Ok(mut slot) = self.primary_window_slot.lock() {
            *slot = Some(window);
        }
    }

    fn lazy_render(&self) -> bool {
        true
    }

    fn poll_dirty(&mut self) -> bool {
        let alive = self
            .fx_state
            .lock()
            .map(|s| !s.particles.is_empty())
            .unwrap_or(false);
        if alive {
            self.had_particles_last_frame = true;
            return true;
        }
        // 直前フレームに粒子が居て、 今フレームで全部 retain で消えた。
        // この 1 回だけ true を返して画面をクリアさせる。 これを怠ると
        // 直前フレームに描いた粒子が wgpu surface に焼き付いたまま残る。
        if self.had_particles_last_frame {
            self.had_particles_last_frame = false;
            return true;
        }
        false
    }

    fn target_frame_interval(&self) -> std::time::Duration {
        let alive = self
            .fx_state
            .lock()
            .map(|s| !s.particles.is_empty())
            .unwrap_or(false);
        if alive {
            std::time::Duration::from_millis(8)
        } else {
            std::time::Duration::from_millis(16)
        }
    }

    fn tick(&mut self, dt: f32) {
        if let Ok(mut s) = self.fx_state.lock() {
            s.tick(dt);
        }
    }
}

/// fx オーバーレイ NSWindow: click-through, level 3 floating, all-spaces, 透明。
#[cfg(target_os = "macos")]
fn configure_fx_window(window: &winit::window::Window) {
    let Ok(handle) = window.window_handle() else {
        return;
    };
    let appkit = match handle.as_raw() {
        RawWindowHandle::AppKit(h) => h,
        _ => return,
    };
    let ns_view: *mut AnyObject = appkit.ns_view.as_ptr() as *mut AnyObject;
    unsafe {
        let ns_window: *mut AnyObject = msg_send![ns_view, window];
        if ns_window.is_null() {
            return;
        }
        let _: () = msg_send![ns_window, setIgnoresMouseEvents: Bool::YES];
        let _: () = msg_send![ns_window, setLevel: 3_i64];
        let cb: u64 = (1 << 0) | (1 << 4) | (1 << 6);
        let _: () = msg_send![ns_window, setCollectionBehavior: cb];
        let _: () = msg_send![ns_window, setHasShadow: Bool::NO];
        let _: () = msg_send![ns_window, setMovable: Bool::NO];
        let _: () = msg_send![ns_window, setMovableByWindowBackground: Bool::NO];
        let _: () = msg_send![ns_window, setOpaque: Bool::NO];
        let color_cls = AnyClass::get("NSColor").expect("NSColor");
        let clear: *mut AnyObject = msg_send![color_cls, clearColor];
        let _: () = msg_send![ns_window, setBackgroundColor: clear];
    }
}

/// 設定パネル NSWindow: 通常の floating panel、 mouse 受け取る、 dark appearance。
#[cfg(target_os = "macos")]
fn configure_settings_window(window: &winit::window::Window) {
    let Ok(handle) = window.window_handle() else {
        return;
    };
    let appkit = match handle.as_raw() {
        RawWindowHandle::AppKit(h) => h,
        _ => return,
    };
    let ns_view: *mut AnyObject = appkit.ns_view.as_ptr() as *mut AnyObject;
    unsafe {
        let ns_window: *mut AnyObject = msg_send![ns_view, window];
        if ns_window.is_null() {
            return;
        }
        // floating window level (3) より上、 menu bar (25) より下に置く。
        // ユーザーがメニューバーから操作したい時のために 25 ではなく 4 にする。
        let _: () = msg_send![ns_window, setLevel: 4_i64];
        // canJoinAllSpaces | stationary。 Mission Control に出てしまわない
        // ように ignoresCycle も加える。
        let cb: u64 = (1 << 0) | (1 << 4) | (1 << 6);
        let _: () = msg_send![ns_window, setCollectionBehavior: cb];
        let _: () = msg_send![ns_window, setAcceptsMouseMovedEvents: Bool::YES];
        let _: () = msg_send![ns_window, setHidesOnDeactivate: Bool::NO];
        // ダーク見た目。
        if let Some(appearance_cls) = AnyClass::get("NSAppearance") {
            use objc2_foundation::NSString;
            let name = NSString::from_str("NSAppearanceNameDarkAqua");
            let appearance: *mut AnyObject = msg_send![
                appearance_cls,
                appearanceNamed: &*name
            ];
            if !appearance.is_null() {
                let _: () = msg_send![ns_window, setAppearance: appearance];
            }
        }
    }
}

/// バイナリ埋め込みの `hanabifx.icns` を `NSApplication.setApplicationIconImage:`
/// に渡して dock icon にする。 Accessory policy 下では dock icon 自体が出ない
/// のでこの呼び出しは noop に近い。 失敗 (NSImage init 失敗等) は黙って
/// スキップ。
#[cfg(target_os = "macos")]
fn set_dock_icon() {
    const ICON_BYTES: &[u8] = include_bytes!("../assets/icon/hanabifx.icns");
    unsafe {
        let ns_data_cls = match AnyClass::get("NSData") {
            Some(c) => c,
            None => return,
        };
        let data: *mut AnyObject = msg_send![
            ns_data_cls,
            dataWithBytes: ICON_BYTES.as_ptr() as *const std::ffi::c_void,
            length: ICON_BYTES.len(),
        ];
        if data.is_null() {
            return;
        }
        let ns_image_cls = match AnyClass::get("NSImage") {
            Some(c) => c,
            None => return,
        };
        let img_alloc: *mut AnyObject = msg_send![ns_image_cls, alloc];
        let image: *mut AnyObject = msg_send![img_alloc, initWithData: data];
        if image.is_null() {
            return;
        }
        let ns_app_cls = match AnyClass::get("NSApplication") {
            Some(c) => c,
            None => return,
        };
        let app: *mut AnyObject = msg_send![ns_app_cls, sharedApplication];
        let _: () = msg_send![app, setApplicationIconImage: image];
    }
}

/// `NSApplicationDidChangeScreenParametersNotification` を NSNotificationCenter
/// に購読して、 ディスプレイ構成 (スリープ復帰 / モニタ抜き差し / 解像度
/// 変更 / 主モニタ切替) が変わるたびに以下を行う:
///
/// 1. `primary_screen_size()` を再取得して共有 `screen_size` を入れ替える。
///    入力タップの Y 反転は毎イベントこれを読むので即座に新解像度へ追従。
/// 2. fx オーバーレイのウィンドウ (= 非 `--edit` モードでの primary)
///    を新しいサイズに resize し、 (0, 0) に再配置する。 これが無いと
///    NSWindow は古い矩形のまま残り、 中身は描けてるのに画面外
///    だったり位置がずれて見える。
///
/// `--edit` モードでは primary は設定パネル (固定サイズ・中央配置) なので
/// resize したくない。 ここではフラグを見て primary 操作だけスキップする。
/// 共有 `screen_size` は更新するので、 fx extra ウィンドウ内の描画レイアウト
/// は新解像度に揃う (extra ウィンドウ自体のサイズは sabitori v1 では
/// user code から差し替えられないので、 完全追従は次回起動まで待ち)。
///
/// observer の token は永続保持しない。 NSNotificationCenter が block を
/// 自前で retain するので、 ローカルの `RcBlock` がスコープを抜けても
/// AppKit 側のコピーは生き続ける。 アプリ終了まで購読し続ける想定なので、
/// `removeObserver:` を呼ぶ手段は今は要らない。
#[cfg(target_os = "macos")]
fn register_display_change_observer(
    screen_size: Arc<Mutex<(f32, f32)>>,
    primary_window: Arc<Mutex<Option<Arc<winit::window::Window>>>>,
    edit_mode: bool,
) {
    use block2::RcBlock;
    use objc2_foundation::NSString;
    use winit::dpi::{LogicalPosition, LogicalSize};

    let block = RcBlock::new(move |_note: *mut AnyObject| {
        // mainQueue で呼ばれることを下の addObserver... で指定してるので、
        // ここはメインスレッド。 NSScreen を触っても安全。
        let new_size = primary_screen_size();
        if let Ok(mut g) = screen_size.lock() {
            *g = new_size;
        }
        if edit_mode {
            // 設定パネルは触らない。 共有 state だけ更新済みなので Y 反転
            // と fx extra の描画レイアウトはここまでで追従する。
            return;
        }
        let window = match primary_window.lock() {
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

    unsafe {
        let nc_cls = match AnyClass::get("NSNotificationCenter") {
            Some(c) => c,
            None => return,
        };
        let center: *mut AnyObject = msg_send![nc_cls, defaultCenter];
        if center.is_null() {
            return;
        }
        let name = NSString::from_str("NSApplicationDidChangeScreenParametersNotification");
        let queue_cls = match AnyClass::get("NSOperationQueue") {
            Some(c) => c,
            None => return,
        };
        let main_queue: *mut AnyObject = msg_send![queue_cls, mainQueue];
        let _token: *mut AnyObject = msg_send![
            center,
            addObserverForName: &*name,
            object: std::ptr::null_mut::<AnyObject>(),
            queue: main_queue,
            usingBlock: &*block,
        ];
    }
}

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
    let serialized = toml::to_string_pretty(cfg)
        .map_err(|e| std::io::Error::new(std::io::ErrorKind::Other, e))?;
    std::fs::write(path, serialized)
}

fn main() {
    let edit_mode = std::env::args().any(|a| a == "--edit");

    // macOS の activation policy。 edit モードでは Regular にして dock icon を
    // 出し、 アプリ切替対象にする (キー入力受け付けに必要)。 fx-only モードでは
    // Accessory にして dock icon を隠す。
    #[cfg(target_os = "macos")]
    {
        use objc2_app_kit::{NSApplication, NSApplicationActivationPolicy};
        if let Some(mtm) = MainThreadMarker::new() {
            let app = NSApplication::sharedApplication(mtm);
            let policy = if edit_mode {
                NSApplicationActivationPolicy::Regular
            } else {
                NSApplicationActivationPolicy::Accessory
            };
            app.setActivationPolicy(policy);
        }
        // バイナリに icns を埋め込んで dock icon にセット。 fx-only (Accessory)
        // では dock icon が出ないので実質 edit モード用。 NSImage は icns
        // フォーマットを native に解せる。
        set_dock_icon();
    }

    let cfg = Arc::new(Mutex::new(config::Config::load_or_create()));
    let fx_state = Arc::new(Mutex::new(fx_particle::FxState::default()));
    // 共有 screen_size。 起動後にディスプレイ構成が変わると
    // `register_display_change_observer` が中身を更新する。 入力タップと
    // `HanabiFx` の view メソッド群が同じ Arc を持って毎回 lock して読む。
    let screen_size: Arc<Mutex<(f32, f32)>> = Arc::new(Mutex::new(primary_screen_size()));
    // Primary window の共有スロット。 `set_window` で埋められる前に
    // observer 側で参照したいので、 `HanabiFx.primary_window` と二重持ち
    // するのではなく Arc 経由で両者から見える設計にしている。
    let primary_window_slot: Arc<Mutex<Option<Arc<winit::window::Window>>>> =
        Arc::new(Mutex::new(None));

    // ディスプレイ構成変更 (`NSApplicationDidChangeScreenParametersNotification`)
    // を購読して、 共有 `screen_size` を更新しつつ primary window を
    // 新しい解像度に合わせて resize / reposition する。 これが無いと
    // スリープ復帰 / モニタ抜き差し後に Y 反転と window 矩形が起動時の
    // 古い値で固まり続けて、 花火が縦方向にずれる / 画面外に描かれる
    // バグになる。
    #[cfg(target_os = "macos")]
    register_display_change_observer(
        screen_size.clone(),
        primary_window_slot.clone(),
        edit_mode,
    );

    // 入力タップ。
    let tap_state = fx_state.clone();
    let tap_cfg = cfg.clone();
    fx_input_tap::start(screen_size.clone(), move |trigger, x, y, typed_label| {
        tap_cfg.clear_poison();
        tap_state.clear_poison();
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
        if let Ok(mut s) = tap_state.lock() {
            s.burst(x, y, &params, typed_label.as_deref());
        }
    });

    let app = HanabiFx {
        fx_state,
        cfg,
        screen_size,
        edit_mode,
        active_trigger: Trigger::Mouse,
        primary_window: None,
        primary_window_slot,
        settings_hidden: false,
        had_particles_last_frame: false,
    };
    sabitori::run_declarative(app);
}
