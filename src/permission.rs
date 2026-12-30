//! キー入力の監視に要る macOS の「入力監視」 の許可。
//!
//! 入力を聞くだけの許可で、 他のアプリを操作できる「アクセシビリティ」 は使わない
//! (App Store のサンドボックスでは、 入力監視しか使えない)。
//!
//! クリックの監視は許可が無くても動くので、 許可が無いとキーだけが黙って
//! 反応しない。 起動時に macOS の確認を出し ([`request`])、 許可されるまで
//! [`KeyAccess`] で見張って、 許可されたらその場で監視を始める。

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
    use objc2_core_graphics::{CGPreflightListenEventAccess, CGRequestListenEventAccess};
    use objc2_foundation::{NSString, NSURL};

    /// システム設定の「プライバシーとセキュリティ → 入力監視」。
    const SETTINGS_URL: &str =
        "x-apple.systempreferences:com.apple.preference.security?Privacy_ListenEvent";

    /// 許可されているか。 確認ダイアログは出ない。
    pub fn granted() -> bool {
        CGPreflightListenEventAccess()
    }

    /// 許可されているかを返し、 まだ聞いていなければ macOS の確認ダイアログを出す。
    pub fn request() -> bool {
        CGRequestListenEventAccess()
    }

    /// システム設定の入力監視の一覧を開く。
    pub fn open_settings() {
        if let Some(url) = NSURL::URLWithString(&NSString::from_str(SETTINGS_URL)) {
            NSWorkspace::sharedWorkspace().openURL(&url);
        }
    }
}

#[cfg(target_os = "macos")]
pub use platform::{granted, open_settings, request};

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
