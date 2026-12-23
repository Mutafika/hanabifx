//! キー入力の監視に要る macOS の「アクセシビリティ」 の許可。
//!
//! クリックの監視は許可が無くても動くので、 許可が無いとキーだけが黙って
//! 反応しない。 起動時に macOS の確認を出し ([`request`])、 許可されるまで
//! [`KeyAccess`] で見張って、 許可されたらその場で監視を付け直す。

use std::time::{Duration, Instant};

/// 許可待ちの間に状態を見直す間隔。
const RECHECK_INTERVAL: Duration = Duration::from_secs(1);

/// 許可待ちかどうか。 既定 (`Default`) は見張らない。
#[derive(Debug, Default)]
pub struct KeyAccess {
    /// 次に見直す時刻。 `None` なら許可済みか、 見張っていない。
    next_check: Option<Instant>,
}

impl KeyAccess {
    /// 許可が無い状態から見張り始める。
    pub fn wait(&mut self, now: Instant) {
        self.next_check = Some(now + RECHECK_INTERVAL);
    }

    /// 許可された時に 1 回だけ true。 `granted` は見直す時刻が来た時だけ呼ぶ。
    pub fn poll(&mut self, now: Instant, granted: impl FnOnce() -> bool) -> bool {
        if self.next_check.is_none_or(|t| now < t) {
            return false;
        }
        let granted = granted();
        self.next_check = (!granted).then(|| now + RECHECK_INTERVAL);
        granted
    }
}

#[cfg(target_os = "macos")]
mod platform {
    use objc2_app_kit::NSWorkspace;
    use objc2_foundation::{NSDictionary, NSNumber, NSString, NSURL};

    /// `kAXTrustedCheckOptionPrompt` の中身。
    const PROMPT_OPTION: &str = "AXTrustedCheckOptionPrompt";
    /// システム設定の「プライバシーとセキュリティ → アクセシビリティ」。
    const SETTINGS_URL: &str =
        "x-apple.systempreferences:com.apple.preference.security?Privacy_Accessibility";

    #[link(name = "ApplicationServices", kind = "framework")]
    unsafe extern "C" {
        fn AXIsProcessTrusted() -> u8;
        /// `options` は CFDictionary。 NSDictionary はそのまま渡せる
        /// (toll-free bridging)。
        fn AXIsProcessTrustedWithOptions(options: *const NSDictionary<NSString, NSNumber>) -> u8;
    }

    /// 許可されているか。
    pub fn granted() -> bool {
        // SAFETY: 引数なしで、 今の状態を返すだけ。
        unsafe { AXIsProcessTrusted() != 0 }
    }

    /// 許可されているかを返し、 無ければ macOS の確認ダイアログを出す。
    pub fn request() -> bool {
        let options = NSDictionary::from_slices(
            &[&*NSString::from_str(PROMPT_OPTION)],
            &[&*NSNumber::new_bool(true)],
        );
        // SAFETY: options は呼び出しの間生きている CFDictionary 互換の辞書。
        unsafe { AXIsProcessTrustedWithOptions(&*options) != 0 }
    }

    /// システム設定のアクセシビリティの一覧を開く。
    pub fn open_settings() {
        if let Some(url) = NSURL::URLWithString(&NSString::from_str(SETTINGS_URL)) {
            NSWorkspace::sharedWorkspace().openURL(&url);
        }
    }
}

#[cfg(target_os = "macos")]
pub use platform::{granted, open_settings, request};

#[cfg(not(target_os = "macos"))]
pub fn granted() -> bool {
    true
}

#[cfg(not(target_os = "macos"))]
pub fn open_settings() {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn 許可されたら一度だけ知らせる() {
        let t0 = Instant::now();
        let mut access = KeyAccess::default();
        access.wait(t0);
        assert!(!access.poll(t0, || panic!("間隔が来るまで見に行かない")));
        let t1 = t0 + RECHECK_INTERVAL;
        assert!(!access.poll(t1, || false), "まだ許可が無い");
        assert!(!access.poll(t1, || panic!("続けては見に行かない")));
        let t2 = t1 + RECHECK_INTERVAL;
        assert!(access.poll(t2, || true));
        assert!(!access.poll(t2 + RECHECK_INTERVAL, || panic!("許可後は見張らない")));
    }

    #[test]
    fn 許可済みで始まれば見張らない() {
        let mut access = KeyAccess::default();
        assert!(!access.poll(Instant::now(), || panic!("見に行かない")));
    }
}
