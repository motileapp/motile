//! Dictating in the composer: the audio streams to the core as it is recorded, to be written out
//! where the user chose, what it heard so far comes back to show after the draft, and once stopped
//! what it wrote out goes into the draft it was started from, as the Mac app's `DictationModel`.

use std::time::{Duration, Instant};

use gpui_kit::*;
use serde_json::{Value, json};

use super::voice::{Readiness, ShortcutMode};
use super::{ComposerScope, Reply, Store, Toast};
use crate::dictation::{self, Recorder};

/// How often what was recorded streams to the core.
const STREAM_EVERY: Duration = Duration::from_millis(100);
/// A recording stops by itself, and is written out, after this long.
pub const LONGEST: Duration = Duration::from_secs(5 * 60);
/// Held longer than this, the shortcut in Auto and the microphone are push-to-talk rather than a tap.
const HOLD: Duration = Duration::from_millis(300);
/// Cancelling starts at least this far above where stopping does, so a short composer still has
/// room to stop.
const FINGER_HEIGHT: f32 = 44.;
/// The places the audio went to that the user was told of before, as their JSON.
/// A level above this is speech, drawn as a bar; below it, a dot.
pub const VOICE: f32 = 0.02;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Phase {
    Recording,
    Transcribing,
}

/// What letting go of the held microphone does, by where the pointer is.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Hold {
    Send,
    Stop,
    Cancel,
}

#[derive(Default)]
pub struct Dictation {
    /// The composer whose microphone shows what dictation needs first.
    pub offered: Option<ComposerScope>,
    pub scope: Option<ComposerScope>,
    /// The draft it writes into: the thread's or side chat's it started in, wherever the composer
    /// goes since.
    key: Option<String>,
    pub phase: Option<Phase>,
    pub started_at: Option<Instant>,
    /// What it heard so far, before it is written into the draft.
    pub heard: String,
    /// The finished text is being cleaned up, which can be skipped.
    pub cleaning: bool,
    /// The wave's levels when it stopped, and when, which stand still as it is written out.
    pub stopped_wave: Option<(Vec<f32>, Instant)>,
    recorder: Option<Recorder>,
    /// The core's session, once it started one.
    session: Option<Value>,
    /// Stopped before the core started the session: the rest of the audio, and whether to send.
    stopped: Option<(Vec<f32>, bool)>,
    /// When the shortcut that started it was pressed, while it is held.
    held: Option<Instant>,
    /// The held shortcut sends what it wrote out once it is let go.
    shortcut_sends: bool,
    /// The microphone is held past a tap, and what letting it go does.
    pub hold: Option<Hold>,
    /// When the microphone went down, and whether letting it go stops what was recording before.
    pub mic_down: Option<(Instant, bool)>,
    /// Counts the recordings, so that what a dropped one answers is dropped too.
    serial: u64,
    _streaming: Option<Task<()>>,
}

impl Dictation {
    pub fn busy(&self) -> bool {
        self.phase.is_some()
    }

    /// The microphone or the shortcut is down on a press that started recording, which a release
    /// leaves recording or a hold ends.
    pub fn pressing(&self) -> bool {
        self.mic_down.is_some_and(|(_, stops)| !stops) || self.held.is_some()
    }

    /// The shortcut is held past a tap, and records until it is let go.
    pub fn keys_held(&self) -> bool {
        self.held.is_some() && self.hold.is_some() && self.mic_down.is_none()
    }

    /// The shortcut that started it is still held, which Esc drops it during.
    pub fn shortcut_held(&self) -> bool {
        self.held.is_some() && self.busy()
    }

    /// The voice as it comes, newest last.
    pub fn levels(&self) -> Vec<f32> {
        self.recorder.as_ref().map(Recorder::levels).unwrap_or_default()
    }
}

/// `text` after `draft`, a space between them unless the draft ends in one.
pub fn joining(text: &str, draft: &str) -> String {
    match draft.is_empty() || draft.ends_with(char::is_whitespace) {
        true => text.to_string(),
        false => format!(" {text}"),
    }
}

/// The shortcut that dictates, or that dictates and sends.
fn shortcut_command(sends: bool) -> &'static str {
    if sends { "dictation.send" } else { "dictation.toggle" }
}

/// What letting go does with the pointer at `y` in the composer, whose top is 0: above the row
/// it stops, above the composer it drops what it heard.
pub fn hold_zone(y: f32, row_top: f32) -> Hold {
    if y < 0f32.min(row_top - FINGER_HEIGHT) {
        return Hold::Cancel;
    }
    if y < row_top { Hold::Stop } else { Hold::Send }
}

/// Whether every modifier of the shortcut is still held.
fn holds(held: Modifiers, shortcut: Modifiers) -> bool {
    (held.platform || !shortcut.platform)
        && (held.control || !shortcut.control)
        && (held.alt || !shortcut.alt)
        && (held.shift || !shortcut.shift)
}

impl Store {
    /// What dictation does in the composer of `scope`, while it shows the draft it started in.
    pub fn dictation_phase(&self, scope: &ComposerScope) -> Option<Phase> {
        let dictation = &self.dictation;
        let here = dictation.scope.as_ref() == Some(scope)
            && dictation.key.as_deref() == Some(self.composer_key(scope).as_str());
        dictation.phase.filter(|_| here)
    }

    /// Dictation records or writes out in the composer it started in, which still shows its draft.
    pub fn dictation_shown(&self) -> bool {
        self.dictation.scope.as_ref().is_some_and(|scope| self.dictation_phase(scope).is_some())
    }

    /// The composer of `scope` went to another draft: what it records stops and is written into
    /// the draft it started in.
    pub fn leave_dictation(&mut self, scope: &ComposerScope, cx: &mut Context<Self>) {
        if self.dictation.scope.as_ref() == Some(scope) && self.dictation.phase == Some(Phase::Recording) {
            self.stop_dictation(false, cx);
        }
    }

    /// What is written in the draft dictation writes into.
    fn dictated_draft(&self, scope: &ComposerScope) -> String {
        match &self.dictation.key {
            Some(key) if *key != self.composer_key(scope) => self.drafts.get(key).cloned().unwrap_or_default(),
            _ => self.draft(scope),
        }
    }

    /// What dictation heard, as it follows the draft of `scope`.
    pub fn dictation_pending(&self, scope: &ComposerScope) -> String {
        let dictation = &self.dictation;
        if self.dictation_phase(scope).is_none() || dictation.heard.is_empty() {
            return String::new();
        }
        joining(&dictation.heard, &self.draft(scope))
    }

    /// The core's live text of the session.
    pub(super) fn hear_dictation(&mut self, session: &Value, text: &str) {
        let dictation = &mut self.dictation;
        if dictation.session.as_ref() != Some(session) || dictation.phase != Some(Phase::Recording) {
            return;
        }
        dictation.heard = text.trim().to_string();
    }

    /// What the core does with the finishing session: the cleanup can be skipped once it starts.
    pub(super) fn heard_dictation_phase(&mut self, session: &Value, phase: &str) {
        if self.dictation.session.as_ref() != Some(session) || self.dictation.phase != Some(Phase::Transcribing) {
            return;
        }
        self.dictation.cleaning = phase == "cleaning_up";
    }

    /// A dictation shortcut: starts dictating in the composer last typed in, or stops and writes
    /// out what is being recorded, sending it with `sends`. Whether there was anything to do.
    pub fn toggle_dictation(&mut self, sends: bool, cx: &mut Context<Self>) -> bool {
        if !self.voice.offered() {
            return false;
        }
        if self.dictation.held.is_some() {
            return true;
        }
        if self.dictation.busy() {
            self.stop_dictation(sends, cx);
            return true;
        }
        let scope = self.typing_in.clone();
        self.press_dictation(&scope, cx);
        self.dictation.shortcut_sends = sends;
        let pushes = self.voice.settings.shortcut_mode != ShortcutMode::Toggle;
        let modified = self.shortcuts.modifiers(shortcut_command(sends)).is_some_and(|shortcut| shortcut.modified());
        if self.dictation.busy() && pushes && modified {
            let pressed = Instant::now();
            self.dictation.held = Some(pressed);
            self.arm_shortcut(pressed, sends, cx);
        }
        true
    }

    /// The shortcut that started the recording, once held past a tap, says what letting it go does.
    fn arm_shortcut(&mut self, pressed: Instant, sends: bool, cx: &mut Context<Self>) {
        let wait = match self.voice.settings.shortcut_mode {
            ShortcutMode::Hold => Duration::ZERO,
            _ => HOLD,
        };
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(wait).await;
            let _ = this.update(cx, |store, cx| {
                let dictation = &mut store.dictation;
                let held = dictation.held == Some(pressed) && dictation.mic_down.is_none();
                if !held || dictation.phase != Some(Phase::Recording) || dictation.hold.is_some() {
                    return;
                }
                dictation.hold = Some(if sends { Hold::Send } else { Hold::Stop });
                cx.notify();
            });
        })
        .detach();
    }

    /// Esc while the shortcut is held drops what it heard, and letting go then does nothing.
    pub fn cancel_held_dictation(&mut self) {
        self.dictation.held = None;
        self.cancel_dictation();
    }

    /// The shortcut's modifiers let go: push-to-talk stops, as Hold always does and Auto after a
    /// hold rather than a tap.
    pub fn release_dictation(&mut self, held: Modifiers, cx: &mut Context<Self>) {
        let Some(pressed) = self.dictation.held else { return };
        let sends = self.dictation.shortcut_sends;
        let Some(shortcut) = self.shortcuts.modifiers(shortcut_command(sends)) else { return };
        if holds(held, shortcut) {
            return;
        }
        self.let_go_of_shortcut(pressed, sends, cx);
    }

    /// Motile went to the back while the shortcut was held, which hides its letting go: it stops as
    /// letting go would, without sending.
    pub fn drop_held_shortcut(&mut self, cx: &mut Context<Self>) {
        let Some(pressed) = self.dictation.held else { return };
        self.let_go_of_shortcut(pressed, false, cx);
    }

    fn let_go_of_shortcut(&mut self, pressed: Instant, sends: bool, cx: &mut Context<Self>) {
        self.dictation.held = None;
        let held = self.dictation.hold.is_some() && self.dictation.mic_down.is_none();
        if self.voice.settings.shortcut_mode == ShortcutMode::Hold || held || pressed.elapsed() >= HOLD {
            self.stop_dictation(sends, cx);
        }
    }

    /// The microphone went down: it records at once, and held past a tap it records until it is
    /// let go. While it records, the press is the tap that stops it.
    pub fn press_mic(&mut self, scope: &ComposerScope, cx: &mut Context<Self>) {
        if self.dictation_phase(scope).is_some() {
            let recording = self.dictation.phase == Some(Phase::Recording);
            self.dictation.mic_down = recording.then(|| (Instant::now(), true));
            return;
        }
        if self.dictation.busy() {
            return;
        }
        self.press_dictation(scope, cx);
        if self.dictation.phase != Some(Phase::Recording) {
            return;
        }
        let down = Instant::now();
        self.dictation.mic_down = Some((down, false));
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(HOLD).await;
            let _ = this.update(cx, |store, cx| {
                let dictation = &mut store.dictation;
                let still = dictation.mic_down.is_some_and(|(at, _)| at == down);
                if !still || dictation.phase != Some(Phase::Recording) || dictation.hold.is_some() {
                    return;
                }
                dictation.hold = Some(Hold::Send);
                cx.notify();
            });
        })
        .detach();
    }

    /// The pointer holding the microphone moved to where letting go does `zone`. Leaving the row
    /// holds at once.
    pub fn move_mic(&mut self, zone: Hold) {
        let dictation = &mut self.dictation;
        let Some((_, stops)) = dictation.mic_down else { return };
        if stops || dictation.phase != Some(Phase::Recording) || (dictation.hold.is_none() && zone == Hold::Send) {
            return;
        }
        dictation.hold = Some(zone);
    }

    /// The microphone was let go: a tap goes on recording, a hold does what the pointer's place says.
    pub fn release_mic(&mut self, cx: &mut Context<Self>) {
        let Some((_, stops)) = self.dictation.mic_down.take() else { return };
        let held = self.dictation.hold.take();
        if stops {
            return self.stop_dictation(false, cx);
        }
        match held {
            None => {}
            Some(Hold::Send) => self.stop_dictation(true, cx),
            Some(Hold::Stop) => self.stop_dictation(false, cx),
            Some(Hold::Cancel) => self.cancel_dictation(),
        }
    }

    /// Records when where it writes out is ready, and otherwise offers what it needs first.
    pub fn press_dictation(&mut self, scope: &ComposerScope, cx: &mut Context<Self>) {
        if self.dictation.busy() {
            return;
        }
        if self.voice_readiness() != Readiness::Ready {
            self.dictation.offered = Some(scope.clone());
            return;
        }
        self.start_offered_dictation(scope, cx);
    }

    /// Starts dictating, keeping where it writes out from now on when it wasn't chosen.
    pub fn start_offered_dictation(&mut self, scope: &ComposerScope, cx: &mut Context<Self>) {
        self.dictation.offered = None;
        if let Some(target) = self.voice.target().filter(|_| self.voice.settings.target.is_none()) {
            self.set_voice(|settings| settings.target = Some(target));
        }
        self.start_dictation(scope, cx);
    }

    /// Drops what is being recorded or written out.
    pub fn cancel_dictation(&mut self) {
        if let Some(recorder) = self.dictation.recorder.take() {
            recorder.stop();
        }
        if let Some(session) = self.dictation.session.clone() {
            self.voice_command(json!({ "type": "voice_cancel", "session": session }));
        }
        self.finish_dictation();
    }

    /// Has the finish answer with the text as it was heard, without cleaning it up.
    pub fn skip_dictation_cleanup(&mut self) {
        let Some(session) = self.dictation.session.clone() else { return };
        self.dictation.cleaning = false;
        self.voice_command(json!({ "type": "voice_skip_cleanup", "session": session }));
    }

    /// Stops recording and writes out what was said into the draft, then sends it with `send`.
    pub fn stop_dictation(&mut self, send: bool, cx: &mut Context<Self>) {
        if self.dictation.phase != Some(Phase::Recording) {
            return;
        }
        let Some(recorder) = self.dictation.recorder.take() else { return };
        self.dictation.stopped_wave = Some((recorder.levels(), Instant::now()));
        let rest = recorder.stop();
        let dictation = &mut self.dictation;
        dictation._streaming = None;
        dictation.held = None;
        dictation.hold = None;
        dictation.phase = Some(Phase::Transcribing);
        match dictation.session.clone() {
            Some(session) => self.finish_session(session, rest, send, cx),
            None => dictation.stopped = Some((rest, send)),
        }
    }

    fn start_dictation(&mut self, scope: &ComposerScope, cx: &mut Context<Self>) {
        let Some(target) = self.voice.target() else { return };
        let serial = self.dictation.serial + 1;
        let recorder = self.record(cx, move |store, error| {
            if store.dictation.serial == serial {
                store.cancel_dictation();
                store.fail(error);
            }
        });
        let key = self.composer_key(scope);
        let dictation = &mut self.dictation;
        dictation.serial = serial;
        dictation.recorder = Some(recorder);
        dictation.session = None;
        dictation.stopped = None;
        dictation.heard.clear();
        dictation.scope = Some(scope.clone());
        dictation.key = Some(key);
        dictation.started_at = Some(Instant::now());
        dictation.phase = Some(Phase::Recording);
        let start = json!({
            "type": "voice_start",
            "target": target,
            "project": self.voice_project(scope),
            "sample_rate": dictation::RATE,
        });
        self.voice_ask(start, move |store, reply, cx| {
            let session = match reply {
                Ok(reply) => reply["session"].clone(),
                Err(error) if store.dictation.serial == serial => {
                    store.cancel_dictation();
                    return store.fail(format!("Dictation didn’t start: {error}"));
                }
                Err(_) => return,
            };
            if store.dictation.serial != serial || store.dictation.phase.is_none() {
                store.voice_command(json!({ "type": "voice_cancel", "session": session }));
                return;
            }
            store.dictation.session = Some(session.clone());
            if let Some((rest, send)) = store.dictation.stopped.take() {
                store.finish_session(session, rest, send, cx);
            }
        });
        self.dictation._streaming = Some(cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(STREAM_EVERY).await;
                let streaming = this.update(cx, |store, cx| store.stream_dictation(cx));
                if !streaming.unwrap_or(false) {
                    return;
                }
            }
        }));
    }

    /// Starts recording; `failed` runs if the microphone doesn't open.
    pub(super) fn record(&self, cx: &mut Context<Self>, failed: impl FnOnce(&mut Self, String) + 'static) -> Recorder {
        let (recorder, failure) = Recorder::start(&self.voice.settings.microphones);
        cx.spawn(async move |this, cx| {
            let Ok(error) = failure.await else { return };
            let _ = this.update(cx, |store, cx| {
                failed(store, error);
                cx.notify();
            });
        })
        .detach();
        recorder
    }

    /// Hands the core what was recorded since the last time, and stops the recording once it has
    /// gone on for too long. Whether it still records.
    fn stream_dictation(&mut self, cx: &mut Context<Self>) -> bool {
        if self.dictation.started_at.is_some_and(|started| started.elapsed() >= LONGEST) {
            self.stop_dictation(false, cx);
            cx.notify();
            return false;
        }
        let dictation = &self.dictation;
        let Some(recorder) = dictation.recorder.as_ref().filter(|_| dictation.phase == Some(Phase::Recording)) else {
            return false;
        };
        let Some(session) = dictation.session.clone() else { return true };
        let samples = recorder.take();
        if !samples.is_empty() {
            self.voice_command(json!({ "type": "voice_audio", "session": session, "pcm": dictation::pcm(&samples) }));
        }
        true
    }

    fn finish_session(&mut self, session: Value, rest: Vec<f32>, send: bool, cx: &mut Context<Self>) {
        let Some(scope) = self.dictation.scope.clone() else { return };
        if !rest.is_empty() {
            self.voice_command(json!({ "type": "voice_audio", "session": session, "pcm": dictation::pcm(&rest) }));
        }
        let serial = self.dictation.serial;
        let finish = json!({ "type": "voice_finish", "session": session, "draft": self.dictated_draft(&scope) });
        self.voice_ask(finish, move |store, reply, cx| {
            if store.dictation.serial != serial || store.dictation.phase != Some(Phase::Transcribing) {
                return;
            }
            store.land_dictation(reply, &scope, send, cx);
        });
        cx.notify();
    }

    /// Puts what was written out into the draft, and sends it with `send`.
    /// Text that couldn't be cleaned up goes in as it was heard, with a quiet word of why.
    fn land_dictation(&mut self, reply: Reply, scope: &ComposerScope, send: bool, cx: &mut Context<Self>) {
        let here = self.dictation_phase(scope).is_some();
        let draft = self.dictated_draft(scope);
        let key = self.dictation.key.clone();
        self.finish_dictation();
        cx.notify();
        let reply = match reply {
            Ok(reply) => reply,
            Err(error) => return self.fail(format!("Dictation didn’t work: {error}")),
        };
        let text = reply["text"].as_str().unwrap_or_default().trim();
        match key.filter(|_| !here) {
            Some(key) if !text.is_empty() => self.set_text(draft.clone() + &joining(text, &draft), &key),
            _ => self.insert_dictated(text, scope),
        }
        if let Some(notice) = reply["notice"].as_str() {
            self.show_toast(Toast::new(notice.to_string(), None), cx);
        }
        if send && here && !text.is_empty() {
            self.send_message(scope, false, cx);
        }
    }

    fn finish_dictation(&mut self) {
        let dictation = &mut self.dictation;
        dictation.phase = None;
        dictation.scope = None;
        dictation.key = None;
        dictation.started_at = None;
        dictation.heard.clear();
        dictation.cleaning = false;
        dictation.stopped_wave = None;
        dictation.session = None;
        dictation.stopped = None;
        dictation.held = None;
        dictation.hold = None;
        dictation.mic_down = None;
        dictation._streaming = None;
    }

    fn insert_dictated(&mut self, text: &str, scope: &ComposerScope) {
        if text.is_empty() {
            return;
        }
        let draft = self.draft(scope);
        let joined = draft.clone() + &joining(text, &draft);
        self.set_draft(scope, joined);
        match self.scoped_side_chat_mut(scope) {
            Some(side_chat) => side_chat.version += 1,
            None => self.draft_version += 1,
        }
    }
}

#[cfg(test)]
mod tests {
    use gpui_kit::Modifiers;

    use super::{Hold, hold_zone, holds, joining};

    #[test]
    fn dictated_text_follows_the_draft_after_a_space() {
        assert_eq!(joining("Hello there", ""), "Hello there");
        assert_eq!(joining("and more", "Some words"), " and more");
        assert_eq!(joining("and more", "Some words\n"), "and more");
    }

    #[test]
    fn a_held_microphone_stops_above_the_row_and_cancels_above_the_composer() {
        assert_eq!(hold_zone(130., 100.), Hold::Send);
        assert_eq!(hold_zone(99., 100.), Hold::Stop);
        assert_eq!(hold_zone(1., 100.), Hold::Stop);
        assert_eq!(hold_zone(-1., 100.), Hold::Cancel);
    }

    #[test]
    fn a_one_line_composer_still_has_room_to_stop() {
        assert_eq!(hold_zone(-30., 0.), Hold::Stop);
        assert_eq!(hold_zone(-45., 0.), Hold::Cancel);
    }

    #[test]
    fn push_to_talk_lets_go_once_any_of_the_shortcuts_modifiers_is_released() {
        let shortcut = Modifiers { platform: true, shift: true, ..Modifiers::default() };
        assert!(holds(shortcut, shortcut));
        assert!(holds(Modifiers { alt: true, ..shortcut }, shortcut));
        assert!(!holds(Modifiers { platform: true, ..Modifiers::default() }, shortcut));
        assert!(!holds(Modifiers::default(), shortcut));
    }
}
