//! What holds the toast and the notice up: the pointer over one, or a drag on one.

use gpui_kit::*;

use super::Store;
use crate::countdown::Countdown;

impl Store {
    /// Stops the toast and the notice going away by themselves while `holder` holds the one with
    /// `key`, as the pointer over it does, and lets them go on with the time they had left once
    /// nothing does.
    pub fn hold_toasts(&mut self, held: bool, holder: &'static str, key: u64, cx: &mut Context<Self>) {
        if held {
            self.toast_holds.insert(holder, key);
        } else if self.toast_holds.get(holder) == Some(&key) {
            self.toast_holds.remove(holder);
        }
        self.refresh_holds(cx);
    }

    /// A hold on a toast or a notice that has gone holds nothing.
    fn toasts_held(&self) -> bool {
        self.toast_holds.iter().any(|(holder, key)| match *holder {
            "toast" => self.toast.as_ref().is_some_and(|toast| toast.serial == *key),
            "notice" => self.notice.is_some() && self.notice_serial == *key,
            _ => true,
        })
    }

    pub(super) fn refresh_holds(&mut self, cx: &mut Context<Self>) {
        let held = self.toasts_held();
        Countdown::hold(self, |store| &mut store.toast_countdown, held, cx);
        Countdown::hold(self, |store| &mut store.notice_countdown, held, cx);
    }
}
