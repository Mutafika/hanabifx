//! メニューバー (NSStatusItem) の花火アイコンとメニュー。
//!
//! 常駐中は dock に何も出ない (Accessory) ので、 設定・一時停止・終了の入口は
//! ここだけ。 メニューの action は AppKit から main thread で呼ばれるが、
//! `HanabiFx` は sabitori が持っているので直接は触れない。 そこで
//! [`MenuCommand`] をキューに積み、 アプリ側が `poll_dirty` (待機中も
//! 16ms 刻みで呼ばれる) で [`drain`] して処理する。

use std::sync::Mutex;

/// メニューから来る操作。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MenuCommand {
    /// キー入力の許可が無い時だけ出る項目。
    GrantKeyAccess,
    OpenSettings,
    TogglePause,
    Quit,
}

static PENDING: Mutex<Vec<MenuCommand>> = Mutex::new(Vec::new());

fn push(cmd: MenuCommand) {
    PENDING.clear_poison();
    if let Ok(mut q) = PENDING.lock() {
        q.push(cmd);
    }
}

/// 溜まった操作を古い順に取り出す。
pub fn drain() -> Vec<MenuCommand> {
    PENDING.clear_poison();
    PENDING.lock().map(|mut q| std::mem::take(&mut *q)).unwrap_or_default()
}

/// メニューバーに出すアイコン (SF Symbols、 template なので明暗に自動追従)。
#[cfg(target_os = "macos")]
const ICON_SYMBOL: &str = "sparkles";
#[cfg(target_os = "macos")]
const LABEL_KEY_ACCESS: &str = "⚠️ キー入力の許可がありません…";
#[cfg(target_os = "macos")]
const LABEL_OPEN_SETTINGS: &str = "設定を開く…";
#[cfg(target_os = "macos")]
const LABEL_PAUSE: &str = "一時停止";
#[cfg(target_os = "macos")]
const LABEL_QUIT: &str = "hanabifx を終了";

#[cfg(target_os = "macos")]
mod platform {
    use super::*;
    use objc2::rc::Retained;
    use objc2::runtime::{AnyObject, NSObject, NSObjectProtocol, Sel};
    use objc2::{define_class, msg_send, sel, MainThreadMarker, MainThreadOnly};
    use objc2_app_kit::{
        NSControlStateValueOff, NSControlStateValueOn, NSImage, NSMenu, NSMenuItem, NSStatusBar,
        NSStatusItem, NSVariableStatusItemLength,
    };
    use objc2_foundation::NSString;
    use std::cell::RefCell;

    define_class!(
        // SAFETY: NSObject を継承するだけで、 dealloc 等は上書きしない。
        #[unsafe(super(NSObject))]
        #[thread_kind = MainThreadOnly]
        #[name = "HanabiFxMenuTarget"]
        struct MenuTarget;

        unsafe impl NSObjectProtocol for MenuTarget {}

        impl MenuTarget {
            #[unsafe(method(grantKeyAccess:))]
            fn grant_key_access(&self, _sender: Option<&AnyObject>) {
                push(MenuCommand::GrantKeyAccess);
            }

            #[unsafe(method(openSettings:))]
            fn open_settings(&self, _sender: Option<&AnyObject>) {
                push(MenuCommand::OpenSettings);
            }

            #[unsafe(method(togglePause:))]
            fn toggle_pause(&self, _sender: Option<&AnyObject>) {
                push(MenuCommand::TogglePause);
            }

            #[unsafe(method(quit:))]
            fn quit(&self, _sender: Option<&AnyObject>) {
                push(MenuCommand::Quit);
            }
        }
    );

    impl MenuTarget {
        fn new(mtm: MainThreadMarker) -> Retained<Self> {
            let this = Self::alloc(mtm).set_ivars(());
            // SAFETY: NSObject の init を呼ぶだけ。
            unsafe { msg_send![super(this), init] }
        }
    }

    /// AppKit は status item / menu の target を弱参照でしか持たないので、
    /// プロセスが生きている間ここで握っておく。
    struct Installed {
        _item: Retained<NSStatusItem>,
        _target: Retained<MenuTarget>,
        key_access_item: Retained<NSMenuItem>,
        pause_item: Retained<NSMenuItem>,
    }

    thread_local! {
        static INSTALLED: RefCell<Option<Installed>> = const { RefCell::new(None) };
    }

    fn menu_item(
        mtm: MainThreadMarker,
        title: &str,
        action: Sel,
        key: &str,
        target: &MenuTarget,
    ) -> Retained<NSMenuItem> {
        // SAFETY: action は MenuTarget が実装している selector だけを渡す。
        let item = unsafe {
            NSMenuItem::initWithTitle_action_keyEquivalent(
                NSMenuItem::alloc(mtm),
                &NSString::from_str(title),
                Some(action),
                &NSString::from_str(key),
            )
        };
        // SAFETY: target は INSTALLED で生かし続ける。
        unsafe { item.setTarget(Some(target)) };
        item
    }

    /// メニューバーに花火アイコンを出す。 出したら true、 2 回目以降は何もせず
    /// false。
    pub fn install(mtm: MainThreadMarker, paused: bool) -> bool {
        if INSTALLED.with(|i| i.borrow().is_some()) {
            return false;
        }
        let target = MenuTarget::new(mtm);
        let menu = NSMenu::new(mtm);
        let key_access_item =
            menu_item(mtm, LABEL_KEY_ACCESS, sel!(grantKeyAccess:), "", &target);
        key_access_item.setHidden(true);
        let open = menu_item(mtm, LABEL_OPEN_SETTINGS, sel!(openSettings:), ",", &target);
        let pause_item = menu_item(mtm, LABEL_PAUSE, sel!(togglePause:), "", &target);
        let quit = menu_item(mtm, LABEL_QUIT, sel!(quit:), "q", &target);
        menu.addItem(&key_access_item);
        menu.addItem(&open);
        menu.addItem(&pause_item);
        menu.addItem(&NSMenuItem::separatorItem(mtm));
        menu.addItem(&quit);

        let item = NSStatusBar::systemStatusBar().statusItemWithLength(NSVariableStatusItemLength);
        if let Some(button) = item.button(mtm) {
            let image = NSImage::imageWithSystemSymbolName_accessibilityDescription(
                &NSString::from_str(ICON_SYMBOL),
                Some(&NSString::from_str("hanabifx")),
            );
            if let Some(image) = image {
                image.setTemplate(true);
                button.setImage(Some(&image));
            } else {
                button.setTitle(&NSString::from_str("花火"));
            }
        }
        item.setMenu(Some(&menu));

        INSTALLED.with(|i| {
            *i.borrow_mut() = Some(Installed { _item: item, _target: target, key_access_item, pause_item });
        });
        set_paused(paused);
        true
    }

    /// 「キー入力の許可がありません」 の項目を出し入れする。
    pub fn set_key_access_missing(missing: bool) {
        INSTALLED.with(|i| {
            if let Some(inst) = i.borrow().as_ref() {
                inst.key_access_item.setHidden(!missing);
            }
        });
    }

    /// 「一時停止」 のチェックを設定の enabled に合わせる。 設定パネル側の
    /// トグルでも変わるので、 設定を保存するたびに呼ぶ。
    pub fn set_paused(paused: bool) {
        INSTALLED.with(|i| {
            if let Some(inst) = i.borrow().as_ref() {
                let state = if paused { NSControlStateValueOn } else { NSControlStateValueOff };
                inst.pause_item.setState(state);
            }
        });
    }
}

#[cfg(target_os = "macos")]
pub use platform::{install, set_key_access_missing, set_paused};

#[cfg(not(target_os = "macos"))]
pub fn set_key_access_missing(_missing: bool) {}

#[cfg(not(target_os = "macos"))]
pub fn set_paused(_paused: bool) {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn 積んだ操作は古い順に一度だけ取り出せる() {
        drain();
        push(MenuCommand::TogglePause);
        push(MenuCommand::OpenSettings);
        assert_eq!(drain(), vec![MenuCommand::TogglePause, MenuCommand::OpenSettings]);
        assert!(drain().is_empty());
    }
}
