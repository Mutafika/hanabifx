//! Global + Local NSEvent monitor for keyDown / leftMouseDown /
//! rightMouseDown plus a software double-click detector.
//!
//! `NSEvent.addGlobalMonitorForEventsMatchingMask:` fires for events
//! delivered to *other* apps, not to our own process — covers the
//! normal case where the fx overlay is click-through and inputs go
//! to whichever app the user is using. Inside the handler we keep only
//! the event kind, the live cursor location from `[NSEvent mouseLocation]`
//! and, for keyDown, the first typed character (for the opt-in `Typed`
//! shape). Nothing is stored, logged or sent.
//!
//! `addLocalMonitorForEventsMatchingMask:` covers the *opposite*
//! case: events that come to hanabifx itself. This matters when
//! `--edit` mode (Settings GUI) is open — the settings panel is a
//! normal NSWindow that takes clicks, which means those clicks land
//! on us instead of going through to other apps. Without the local
//! monitor they would silently skip the fx burst path and the user
//! would lose the live preview of their tweaks. The local handler
//! returns the event unchanged (no swallowing) so sabitori still
//! routes the click to its own UI.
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
    use std::ptr::NonNull;
    use std::sync::{Arc, Mutex};
    use std::time::Instant;

    use block2::RcBlock;
    use objc2::rc::Retained;
    use objc2::runtime::AnyObject;
    use objc2_app_kit::{NSEvent, NSEventMask, NSEventType};

    use super::{label_for_char, ClickTracker, FxTrigger};

    /// 入力 1 発ぶんの通知先。 block2 は `Fn` しか受け取らないので共有参照で
    /// 持ち回す。
    type Callback = dyn Fn(FxTrigger, f32, f32, Option<String>) + Send + Sync + 'static;

    const MASK: NSEventMask = NSEventMask::LeftMouseDown
        .union(NSEventMask::RightMouseDown)
        .union(NSEventMask::KeyDown);

    /// 他のアプリ宛てのイベントの監視。 付け直せるように block ごと持つ。
    struct GlobalMonitor {
        block: RcBlock<dyn Fn(NonNull<NSEvent>)>,
        token: Option<Retained<AnyObject>>,
    }

    impl GlobalMonitor {
        fn install(&mut self) {
            if let Some(token) = self.token.take() {
                // SAFETY: token は下の add が返したもの。 外すのは一度だけ。
                unsafe { NSEvent::removeMonitor(&token) };
            }
            self.token = NSEvent::addGlobalMonitorForEventsMatchingMask_handler(MASK, &self.block);
        }
    }

    thread_local! {
        /// main thread だけが触る。
        static GLOBAL: RefCell<Option<GlobalMonitor>> = const { RefCell::new(None) };
    }

    /// 他のアプリ宛ての監視を付け直す。 アクセシビリティの許可が無い時に
    /// 付けた監視には、 後から許可されてもキー入力が届かないため。
    pub fn reinstall_global() {
        GLOBAL.with(|g| {
            if let Some(monitor) = g.borrow_mut().as_mut() {
                monitor.install();
            }
        });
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
        let tracker = Arc::new(Mutex::new(ClickTracker::new(double_click_interval())));
        let callback: Arc<Callback> = Arc::new(callback);

        let global_block = {
            let tracker = tracker.clone();
            let callback = callback.clone();
            let screen_size = screen_size.clone();
            RcBlock::new(move |event: NonNull<NSEvent>| {
                // SAFETY: AppKit は生きた NSEvent を渡す。 参照はブロックの
                // 呼び出し中だけ使う。
                dispatch(unsafe { event.as_ref() }, &screen_size, &tracker, &*callback);
            })
        };
        let local_block = {
            let tracker = tracker.clone();
            let callback = callback.clone();
            let screen_size = screen_size.clone();
            RcBlock::new(move |event: NonNull<NSEvent>| -> *mut NSEvent {
                // SAFETY: 同上。
                dispatch(unsafe { event.as_ref() }, &screen_size, &tracker, &*callback);
                // イベントは握り潰さずそのまま返す。 返さないと設定パネルが
                // どの入力にも反応しなくなる。
                event.as_ptr()
            })
        };

        let mut global = GlobalMonitor { block: global_block, token: None };
        global.install();
        GLOBAL.with(|g| *g.borrow_mut() = Some(global));
        // AppKit copies + retains the block when the monitor is
        // installed, so our `RcBlock` can drop at end of scope without
        // invalidating the registration. 返ってくる token も同様で、
        // 解除する気が無い (プロセス寿命 = 監視寿命) ので捨ててよい。
        // SAFETY: ブロックは有効な NSEvent ポインタ (受け取ったものそのもの)
        // を返す。
        let _local_token =
            unsafe { NSEvent::addLocalMonitorForEventsMatchingMask_handler(MASK, &local_block) };
    }

    /// global / local 両方の監視から呼ばれる共通処理。 イベント本体は種別
    /// (と keyDown のラベル) 以外読まずに捨てる。
    fn dispatch(
        event: &NSEvent,
        screen_size: &Mutex<(f32, f32)>,
        tracker: &Mutex<ClickTracker>,
        callback: &Callback,
    ) {
        // 画面高さは毎イベント読み直す (ディスプレイ構成変更に自動追従)。
        // poison 時はこのイベントの burst だけ諦める。 local monitor は
        // 呼び出し側でイベントを返すので入力自体は止まらない。
        let Ok(screen_h) = screen_size.lock().map(|g| g.1) else {
            return;
        };
        let (x, y) = cursor_topleft(screen_h);
        match event.r#type() {
            NSEventType::KeyDown => callback(FxTrigger::Key, x, y, typed_label(event)),
            NSEventType::RightMouseDown => callback(FxTrigger::MouseRight, x, y, None),
            NSEventType::LeftMouseDown => {
                // 単発 burst は常に先に出す (待つと全クリックが遅れる)。
                callback(FxTrigger::Mouse, x, y, None);
                let Ok(mut tracker) = tracker.lock() else {
                    return;
                };
                let is_double = tracker.register_left(Instant::now(), x, y);
                drop(tracker);
                if is_double {
                    callback(FxTrigger::MouseDouble, x, y, None);
                }
            }
            _ => {}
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
}

#[cfg(target_os = "macos")]
pub use platform::{reinstall_global, start};

#[cfg(not(target_os = "macos"))]
pub fn reinstall_global() {}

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
