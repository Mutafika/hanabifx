//! Sources of input events: clicks through NSEvent monitors, keys
//! through a listen-only event tap, plus a software double-click
//! detector.
//!
//! **Clicks**: `NSEvent.addGlobalMonitorForEventsMatchingMask:` fires
//! for events delivered to *other* apps — the normal case, where the fx
//! overlay is click-through. `addLocalMonitorForEventsMatchingMask:`
//! covers the opposite case: with the settings panel open, clicks land
//! on us and would otherwise skip the fx burst path. The local handler
//! returns the event unchanged (no swallowing) so sabitori still routes
//! it to its own UI. Neither needs a permission.
//!
//! **Keys**: a `CGEventTap` in listen-only mode ([`listen_keys`]). It
//! needs the Input Monitoring permission, which works inside the App
//! Sandbox; the NSEvent global monitor would need Accessibility, which
//! does not. The tap sees keys for every app including ourselves, so the
//! local monitor handles keys only while there is no tap.
//!
//! Inside the handlers we keep only the event kind, the live cursor
//! location from `[NSEvent mouseLocation]` and, for keyDown, the first
//! typed character (for the opt-in `Typed` shape). Nothing is stored,
//! logged or sent.
//!
//! Double-click is detected in software by [`ClickTracker`]: two
//! left-clicks within `[NSEvent doubleClickInterval]` and within
//! [`DOUBLE_CLICK_DISTANCE_PX`] of each other promote the 2nd one to
//! an extra `MouseDouble` burst (the 1st `Mouse` burst still fires
//! immediately — see [`ClickTracker::register_left`] for the UX
//! rationale).
//!
//! Caller passes the screen height (logical px, top-left-origin
//! coordinate system) so we can flip the bottom-origin macOS cursor Y.
//!
//! プラットフォーム非依存の判定 ([`ClickTracker`] / [`label_for_char`]) は
//! `platform` の外に出してあり、 macOS の event 供給が無くてもテストできる。

use std::time::Instant;

/// Max distance (logical pixels) between two clicks that still
/// count as a "double click." macOS itself uses something around
/// 5–8 px depending on input device; 8 is a comfortable middle.
const DOUBLE_CLICK_DISTANCE_PX: f32 = 8.0;

/// `[NSEvent doubleClickInterval]` の防御的なクランプ幅 (秒)。 壊れた
/// system pref で 0 秒 (全クリックが double 扱い) や 60 秒 (1 分離れた
/// クリックが繋がる) にならないようにする。
const DOUBLE_CLICK_INTERVAL_MIN_S: f32 = 0.05;
const DOUBLE_CLICK_INTERVAL_MAX_S: f32 = 2.0;

/// AppKit が矢印 / ファンクション / ナビゲーションキーに割り当てている
/// private-use area。 ここに入る文字はグリフを持たないので、 名前を付けた
/// ものだけラベルにする。
const APPKIT_PRIVATE_USE: std::ops::RangeInclusive<char> = '\u{F700}'..='\u{F8FF}';
/// F1..F12 の private-use codepoint (F704 が F1)。
const APPKIT_FUNCTION_KEYS: std::ops::RangeInclusive<char> = '\u{F704}'..='\u{F70F}';

/// Which trigger fired the burst. Each is wired to its own
/// `FxParams` in the config so the user can give every input modality
/// a distinct look.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FxTrigger {
    /// Left mouse click. Also fires as the *first* of a
    /// double-click pair — the 2nd click additionally emits
    /// [`FxTrigger::MouseDouble`].
    Mouse,
    /// Right mouse click. Independent from `Mouse`; the user can
    /// configure a completely different burst look.
    MouseRight,
    /// Two left-clicks in quick succession at nearly the same
    /// point. Emitted *in addition to* the 2nd `Mouse` so a
    /// double-click reads as "click-then-amplified" rather than
    /// "click [silence] thump."
    MouseDouble,
    /// Any key press (we never store which key — privacy).
    Key,
}

/// ソフトウェア double-click 判定。 macOS の event 供給から独立した純ロジック
/// なので単体テストできる。
pub struct ClickTracker {
    last_left: Option<(Instant, f32, f32)>,
    /// `[NSEvent doubleClickInterval]` snapshot in seconds. Read
    /// once at startup; system pref changes mid-session won't
    /// retune, which matches every other hanabifx hotkey behavior.
    double_interval_s: f32,
}

impl ClickTracker {
    pub fn new(double_interval_s: f32) -> Self {
        Self {
            last_left: None,
            double_interval_s: double_interval_s
                .clamp(DOUBLE_CLICK_INTERVAL_MIN_S, DOUBLE_CLICK_INTERVAL_MAX_S),
        }
    }

    /// 左クリックを 1 つ食わせて 「これは double を完成させたか」 を返す。
    ///
    /// 呼び出し側は戻り値に関わらず単発 `Mouse` burst を先に出す — 2 発目が
    /// 来るかどうかを待つと全クリックが doubleClickInterval (≈500ms) 遅れて、
    /// 体感が壊れるため。
    ///
    /// double が成立したら tracker をリセットするので、 3 連打の 3 発目が
    /// 「また double」 にはならない (spammy に見える)。 double の後は次の
    /// クリックが新しい single として始まる。
    pub fn register_left(&mut self, now: Instant, x: f32, y: f32) -> bool {
        let is_double = match self.last_left {
            Some((t, px, py)) => {
                let dt = now.saturating_duration_since(t).as_secs_f32();
                let dist = ((x - px).powi(2) + (y - py).powi(2)).sqrt();
                dt <= self.double_interval_s && dist <= DOUBLE_CLICK_DISTANCE_PX
            }
            None => false,
        };
        self.last_left = if is_double { None } else { Some((now, x, y)) };
        is_double
    }
}

/// 押されたキーの先頭文字を burst のラベルに変換する。
///
/// `[NSEvent characters]` はフォーカス中の欄に実際に入る文字列 — shift /
/// option のレイアウトは既に解決済み。 印字できる普通のキーはその文字を
/// そのまま返す。 制御コード (\u{8}, \u{D}, …) と AppKit の private-use
/// codepoint (矢印 / F キー / ナビ) は綴った名前に差し替えて、 burst が
/// 複数グリフとして撒けるようにする ("Backspace" → B a c k s p a c e の
/// 9 粒子)。 名前を付けていない特殊キーは `None` で、 呼び出し側の shape
/// にフォールバックする。
///
/// 名前は keycap の慣習に合わせて短く ("Escape" ではなく "Esc"、
/// "PageUp" ではなく "PgUp") — burst がコンパクトに収まる。
fn label_for_char(c: char) -> Option<String> {
    let named = match c {
        // Space は普通なら不可視グリフ。 名前を付けて「何か飛んだ」 のが
        // 見えるようにする。
        ' ' => Some("Space"),
        // `\t` は U+0009 と同じなので arm は 1 つでいい。
        '\t' => Some("Tab"),
        '\u{D}' | '\u{A}' => Some("Enter"),
        '\u{1B}' => Some("Esc"),
        '\u{8}' | '\u{7F}' => Some("Backspace"),
        '\u{F700}' => Some("Up"),
        '\u{F701}' => Some("Down"),
        '\u{F702}' => Some("Left"),
        '\u{F703}' => Some("Right"),
        '\u{F728}' => Some("Del"),
        '\u{F729}' => Some("Home"),
        '\u{F72B}' => Some("End"),
        '\u{F72C}' => Some("PgUp"),
        '\u{F72D}' => Some("PgDn"),
        _ => None,
    };
    if let Some(name) = named {
        return Some(name.to_string());
    }
    if APPKIT_FUNCTION_KEYS.contains(&c) {
        let n = c as u32 - *APPKIT_FUNCTION_KEYS.start() as u32 + 1;
        return Some(format!("F{n}"));
    }
    // 名前を付けていない private-use の特殊キーは、 豆腐を飛ばすより出さない。
    if APPKIT_PRIVATE_USE.contains(&c) {
        return None;
    }
    // 列挙していない制御コード (稀) も同様に捨てる。
    if c.is_control() {
        return None;
    }
    // 印字できる 1 文字。 合成済みの "é" などが 1 粒子になるよう先頭の
    // 1 文字だけを返す。
    Some(c.to_string())
}

#[cfg(target_os = "macos")]
mod platform {
    use std::cell::RefCell;
    use std::ffi::c_void;
    use std::ptr::{null_mut, NonNull};
    use std::sync::{Arc, Mutex};
    use std::time::Instant;

    use block2::RcBlock;
    use objc2_app_kit::{NSEvent, NSEventMask, NSEventType};
    use objc2_core_foundation::{kCFRunLoopCommonModes, CFMachPort, CFRetained, CFRunLoop};
    use objc2_core_graphics::{
        CGEvent, CGEventMask, CGEventTapLocation, CGEventTapOptions, CGEventTapPlacement, CGEventTapProxy, CGEventType,
    };

    use super::{label_for_char, ClickTracker, FxTrigger};
    use crate::permission;

    /// 入力 1 発ぶんの通知先。 block2 は `Fn` しか受け取らないので共有参照で
    /// 持ち回す。
    type Callback = dyn Fn(FxTrigger, f32, f32, Option<String>) + Send + Sync + 'static;

    const CLICKS: NSEventMask = NSEventMask::LeftMouseDown.union(NSEventMask::RightMouseDown);
    const KEY_DOWN: CGEventMask = 1 << CGEventType::KeyDown.0;

    /// イベントを受けて演出を出す側。 クリックの監視とキーのタップで共有する。
    struct Listener {
        screen_size: Arc<Mutex<(f32, f32)>>,
        tracker: Mutex<ClickTracker>,
        callback: Box<Callback>,
    }

    /// キー入力のタップ。
    struct Keys {
        listener: Arc<Listener>,
        tap: Option<CFRetained<CFMachPort>>,
    }

    thread_local! {
        /// main thread だけが触る (タップも main の run loop で動く)。
        static KEYS: RefCell<Option<Keys>> = const { RefCell::new(None) };
    }

    fn keys_tapped() -> bool {
        KEYS.with(|k| k.borrow().as_ref().is_some_and(|k| k.tap.is_some()))
    }

    /// 入力監視の許可があればキー入力を聞き始め、 聞けているかを返す。 許可が無ければ
    /// 何もしない (タップを作ろうとするだけで macOS の確認が出るため)。
    pub fn listen_keys() -> bool {
        KEYS.with(|k| {
            let mut slot = k.borrow_mut();
            let Some(keys) = slot.as_mut() else { return false };
            if keys.tap.is_none() && permission::granted() {
                keys.tap = tap_keys();
            }
            keys.tap.is_some()
        })
    }

    fn tap_keys() -> Option<CFRetained<CFMachPort>> {
        // SAFETY: on_key は user_info を読まないので null でよい。
        let tap = unsafe {
            CGEvent::tap_create(
                CGEventTapLocation::SessionEventTap,
                CGEventTapPlacement::TailAppendEventTap,
                CGEventTapOptions::ListenOnly,
                KEY_DOWN,
                Some(on_key),
                null_mut(),
            )
        }?;
        let source = CFMachPort::new_run_loop_source(None, Some(&tap), 0)?;
        // SAFETY: CoreFoundation の定数を読むだけ。
        CFRunLoop::main()?.add_source(Some(&source), unsafe { kCFRunLoopCommonModes });
        Some(tap)
    }

    /// タップの通知先。 聞くだけのタップなので、 返す値は使われない。
    unsafe extern "C-unwind" fn on_key(
        _proxy: CGEventTapProxy,
        kind: CGEventType,
        event: NonNull<CGEvent>,
        _user_info: *mut c_void,
    ) -> *mut CGEvent {
        KEYS.with(|k| {
            let keys = k.borrow();
            let Some(keys) = keys.as_ref() else { return };
            match kind {
                // 処理が遅れると macOS がタップを止めるので、 すぐ再開する。
                CGEventType::TapDisabledByTimeout | CGEventType::TapDisabledByUserInput => {
                    if let Some(tap) = &keys.tap {
                        CGEvent::tap_enable(tap, true);
                    }
                }
                CGEventType::KeyDown => {
                    // SAFETY: 通知の間、 イベントは生きている。
                    if let Some(event) = NSEvent::eventWithCGEvent(unsafe { event.as_ref() }) {
                        keys.listener.hear(&event);
                    }
                }
                _ => {}
            }
        });
        event.as_ptr()
    }

    /// Register a system-wide event observer. `callback` must be `Fn`
    /// (block2 only accepts immutable closures); use interior
    /// mutability inside if you need shared state.
    ///
    /// `screen_size` is shared state holding the *live* primary-screen
    /// logical size (`(width, height)`). The Y-flip reads `.1` (height)
    /// on every event, so `main.rs`'s display-change observer keeps the
    /// flip correct after sleep/wake or a monitor reconnect. Capturing a
    /// single `f32` at startup made particles spawn at a vertical offset
    /// once the layout changed.
    ///
    /// The `Option<String>` callback arg carries the printable label
    /// for the key that fired (used by the `Typed` particle shape).
    /// Modifier-only presses and unnamed special keys come through as
    /// `None`; mouse triggers always pass `None`. The label is fed
    /// straight into the burst spawner and never stored or logged —
    /// it lives on the callback's stack frame and dies with the burst.
    pub fn start<F>(screen_size: Arc<Mutex<(f32, f32)>>, callback: F)
    where
        F: Fn(FxTrigger, f32, f32, Option<String>) + Send + Sync + 'static,
    {
        let listener = Arc::new(Listener {
            screen_size,
            tracker: Mutex::new(ClickTracker::new(double_click_interval())),
            callback: Box::new(callback),
        });
        KEYS.with(|k| *k.borrow_mut() = Some(Keys { listener: listener.clone(), tap: None }));

        let to_others = {
            let listener = listener.clone();
            RcBlock::new(move |event: NonNull<NSEvent>| {
                // SAFETY: AppKit は生きた NSEvent を渡す。 参照はブロックの
                // 呼び出し中だけ使う。
                listener.hear(unsafe { event.as_ref() });
            })
        };
        let to_us = RcBlock::new(move |event: NonNull<NSEvent>| -> *mut NSEvent {
            // SAFETY: 同上。
            let e = unsafe { event.as_ref() };
            // 自分宛てのキーはタップにも届くので、 二重に出さない。
            if e.r#type() != NSEventType::KeyDown || !keys_tapped() {
                listener.hear(e);
            }
            // イベントは握り潰さずそのまま返す。 返さないと設定パネルが
            // どの入力にも反応しなくなる。
            event.as_ptr()
        });
        // AppKit copies + retains the block when the monitor is
        // installed, so our `RcBlock` can drop at end of scope without
        // invalidating the registration. 返ってくる token も同様で、
        // 解除する気が無い (プロセス寿命 = 監視寿命) ので捨ててよい。
        let _global_token = NSEvent::addGlobalMonitorForEventsMatchingMask_handler(CLICKS, &to_others);
        // SAFETY: ブロックは有効な NSEvent ポインタ (受け取ったものそのもの)
        // を返す。
        let _local_token = unsafe {
            NSEvent::addLocalMonitorForEventsMatchingMask_handler(CLICKS.union(NSEventMask::KeyDown), &to_us)
        };
    }

    impl Listener {
        /// どの経路から来た入力も、 ここで演出に変える。 イベント本体は種別
        /// (と keyDown のラベル) 以外読まずに捨てる。
        fn hear(&self, event: &NSEvent) {
            // 画面高さは毎イベント読み直す (ディスプレイ構成変更に自動追従)。
            // poison 時はこのイベントの burst だけ諦める。
            let Ok(screen_h) = self.screen_size.lock().map(|g| g.1) else {
                return;
            };
            let (x, y) = cursor_topleft(screen_h);
            let fire = |trigger, label| (self.callback)(trigger, x, y, label);
            match event.r#type() {
                NSEventType::KeyDown => fire(FxTrigger::Key, typed_label(event)),
                NSEventType::RightMouseDown => fire(FxTrigger::MouseRight, None),
                NSEventType::LeftMouseDown => {
                    // 単発 burst は常に先に出す (待つと全クリックが遅れる)。
                    fire(FxTrigger::Mouse, None);
                    let is_double =
                        self.tracker.lock().is_ok_and(|mut t| t.register_left(Instant::now(), x, y));
                    if is_double {
                        fire(FxTrigger::MouseDouble, None);
                    }
                }
                _ => {}
            }
        }
    }

    /// 現在のカーソル位置を top-left 原点の論理 px で返す。 macOS は下原点
    /// なので画面高で反転して sabitori の座標系に合わせる。
    fn cursor_topleft(screen_h: f32) -> (f32, f32) {
        let loc = NSEvent::mouseLocation();
        (loc.x as f32, screen_h - loc.y as f32)
    }

    /// keyDown から burst 用ラベルを取り出す。 変換規則は
    /// [`label_for_char`] 側にある。
    fn typed_label(event: &NSEvent) -> Option<String> {
        let characters = event.characters()?;
        label_for_char(characters.to_string().chars().next()?)
    }

    fn double_click_interval() -> f32 {
        NSEvent::doubleClickInterval() as f32
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        /// 送らずに作っただけのイベント。 実際の入力には混ざらない。
        fn key(code: u16, down: bool) -> CFRetained<CGEvent> {
            CGEvent::new_keyboard_event(None, code, down).expect("event")
        }

        /// タップに `events` が届いた時に出る演出。
        fn heard(events: &[(CGEventType, CFRetained<CGEvent>)]) -> Vec<(FxTrigger, Option<String>)> {
            let out = Arc::new(Mutex::new(Vec::new()));
            let sink = out.clone();
            let listener = Arc::new(Listener {
                screen_size: Arc::new(Mutex::new((1000.0, 800.0))),
                tracker: Mutex::new(ClickTracker::new(0.5)),
                callback: Box::new(move |trigger, _, _, label| sink.lock().unwrap().push((trigger, label))),
            });
            KEYS.with(|k| *k.borrow_mut() = Some(Keys { listener, tap: None }));
            for (kind, event) in events {
                let ptr = NonNull::from(&**event);
                // SAFETY: event はこの呼び出しの間生きている。
                let back = unsafe { on_key(null_mut(), *kind, ptr, null_mut()) };
                assert_eq!(back, ptr.as_ptr(), "受け取った物をそのまま返す");
            }
            KEYS.with(|k| *k.borrow_mut() = None);
            Arc::into_inner(out).unwrap().into_inner().unwrap()
        }

        #[test]
        fn タップに届いたキーで演出が出る() {
            const LEFT_ARROW: u16 = 0x7B;
            const F1: u16 = 0x7A;
            let down = |code| (CGEventType::KeyDown, key(code, true));
            let got = heard(&[down(LEFT_ARROW), down(F1)]);
            let named = |s: &str| (FxTrigger::Key, Some(s.to_string()));
            assert_eq!(got, [named("Left"), named("F1")]);
        }

        #[test]
        fn キーを離した時や_タップが止められた時は何も出ない() {
            assert!(heard(&[
                (CGEventType::KeyUp, key(0, false)),
                (CGEventType::TapDisabledByTimeout, key(0, true)),
                (CGEventType::TapDisabledByUserInput, key(0, true)),
            ])
            .is_empty());
        }
    }
}

#[cfg(target_os = "macos")]
pub use platform::{listen_keys, start};

#[cfg(not(target_os = "macos"))]
pub fn listen_keys() -> bool {
    true
}

#[cfg(not(target_os = "macos"))]
pub fn start<F>(_screen_size: std::sync::Arc<std::sync::Mutex<(f32, f32)>>, _: F)
where
    F: Fn(FxTrigger, f32, f32, Option<String>) + Send + Sync + 'static,
{
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    /// 既定の double-click 間隔 (macOS のデフォルト相当)。
    const INTERVAL: f32 = 0.5;

    #[test]
    fn 近接した連続クリックは_double_になる() {
        let mut tracker = ClickTracker::new(INTERVAL);
        let t0 = Instant::now();
        assert!(!tracker.register_left(t0, 100.0, 100.0), "1 発目は single");
        assert!(tracker.register_left(t0 + Duration::from_millis(120), 103.0, 102.0));
    }

    #[test]
    fn 間隔が開いた2発目は_double_にならない() {
        let mut tracker = ClickTracker::new(INTERVAL);
        let t0 = Instant::now();
        tracker.register_left(t0, 100.0, 100.0);
        assert!(!tracker.register_left(t0 + Duration::from_millis(900), 100.0, 100.0));
    }

    #[test]
    fn 離れた位置の2発目は_double_にならない() {
        let mut tracker = ClickTracker::new(INTERVAL);
        let t0 = Instant::now();
        tracker.register_left(t0, 100.0, 100.0);
        assert!(!tracker.register_left(t0 + Duration::from_millis(50), 140.0, 100.0));
    }

    #[test]
    fn 三連打の3発目は_double_を繰り返さない() {
        let mut tracker = ClickTracker::new(INTERVAL);
        let t0 = Instant::now();
        tracker.register_left(t0, 10.0, 10.0);
        assert!(tracker.register_left(t0 + Duration::from_millis(100), 10.0, 10.0));
        assert!(
            !tracker.register_left(t0 + Duration::from_millis(200), 10.0, 10.0),
            "double 成立後はリセットされ、 次は single から始まる"
        );
    }

    #[test]
    fn 壊れた間隔設定はクランプされる() {
        let mut zero = ClickTracker::new(0.0);
        let t0 = Instant::now();
        zero.register_left(t0, 0.0, 0.0);
        // 0 秒に潰されていたら「同時刻の 2 発目」 すら double 判定になりうる。
        // 下限 50ms までは持ち上がっているので、 30ms 後の 2 発目は double。
        assert!(zero.register_left(t0 + Duration::from_millis(30), 0.0, 0.0));

        let mut huge = ClickTracker::new(60.0);
        huge.register_left(t0, 0.0, 0.0);
        // 上限 2 秒にクランプされているので 3 秒後は繋がらない。
        assert!(!huge.register_left(t0 + Duration::from_secs(3), 0.0, 0.0));
    }

    #[test]
    fn 印字できるキーはその文字がラベルになる() {
        assert_eq!(label_for_char('a').as_deref(), Some("a"));
        assert_eq!(label_for_char('あ').as_deref(), Some("あ"));
        assert_eq!(label_for_char('é').as_deref(), Some("é"));
    }

    #[test]
    fn 制御キーは綴った名前になる() {
        assert_eq!(label_for_char(' ').as_deref(), Some("Space"));
        assert_eq!(label_for_char('\t').as_deref(), Some("Tab"));
        assert_eq!(label_for_char('\u{D}').as_deref(), Some("Enter"));
        assert_eq!(label_for_char('\u{1B}').as_deref(), Some("Esc"));
        assert_eq!(label_for_char('\u{8}').as_deref(), Some("Backspace"));
        assert_eq!(label_for_char('\u{F702}').as_deref(), Some("Left"));
    }

    #[test]
    fn ファンクションキーは番号で綴られる() {
        assert_eq!(label_for_char('\u{F704}').as_deref(), Some("F1"));
        assert_eq!(label_for_char('\u{F70F}').as_deref(), Some("F12"));
    }

    #[test]
    fn 名前の無い特殊キーと制御コードは捨てる() {
        assert_eq!(label_for_char('\u{F8FF}'), None, "名前の無い private-use");
        assert_eq!(label_for_char('\u{1}'), None, "列挙していない制御コード");
    }
}
