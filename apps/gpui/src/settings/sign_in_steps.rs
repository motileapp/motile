//! Signing an agent's account in, as the Mac app's `AccountSignIn` and `SignInSteps` do: its server
//! runs the agent's sign-in and the user signs in on the page it links to, which ends with a code or
//! an address to paste here, takes the code shown here, or finishes by itself. Signing in saves the
//! account too.

use std::rc::Rc;

use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::prelude::*;
use gpui_kit::*;
use motile_protocol::wire::{Agent, AgentAccount, ProviderSignIn, SignInEnd};

use crate::store::Store;
use crate::store::settings::{SignInLink, SignInStarted, SignedIn};
use crate::theme::{IconSize, TextSize, colors, mono_font};
use crate::ui::{ActionButton, CommandBox, CopyButton, InputField, Spinner};

#[derive(Clone, PartialEq, Default)]
pub enum SignInStep {
    #[default]
    Idle,
    Starting,
    Waiting(SignInLink),
    SignedIn(String),
}

/// What the server says while a sign-in that finishes by itself waits for the user, which is asked
/// again.
const STILL_WAITING: &str = " is still waiting";
/// How it ends what it says of a sign-in that is over.
const OVER: &str = "Sign in again.";

type Saved = Rc<dyn Fn(String, &mut App)>;
type Run = Rc<dyn Fn(&mut Window, &mut App)>;

pub struct AccountSignIn {
    store: Entity<Store>,
    server_id: String,
    pub step: SignInStep,
    pub finishing: bool,
    pub error: Option<String>,
    pub code: Entity<InputState>,
    /// Who signed in before this sign-in, who still is if it fails.
    before: SignInStep,
    /// The code's field has just appeared, empty, and takes the keys.
    focus_code: bool,
    /// Which start it is, so that the answer to one that was cancelled is let go.
    starts: u64,
    _subscriptions: Vec<Subscription>,
}

impl AccountSignIn {
    pub fn new(store: Entity<Store>, server_id: String, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let code = cx.new(|cx| InputState::new(window, cx).placeholder("Paste the code"));
        let subscriptions = vec![
            cx.subscribe(&code, |_, _, _: &InputEvent, cx| cx.notify()),
            cx.on_release(|this, cx| this.cancel(cx)),
        ];
        Self {
            store,
            server_id,
            step: SignInStep::Idle,
            finishing: false,
            error: None,
            code,
            before: SignInStep::Idle,
            focus_code: false,
            starts: 0,
            _subscriptions: subscriptions,
        }
    }

    /// What to do on the page while the sign-in waits.
    pub fn waiting_caption(&self) -> Option<&'static str> {
        let SignInStep::Waiting(link) = &self.step else { return None };
        Some(match (&link.device_code, link.ends_with) {
            (Some(_), _) => "Sign in on the page and enter the code shown here.",
            (None, SignInEnd::Code) => "Sign in on the page, then paste the code it shows.",
            (None, SignInEnd::Address) => {
                "Sign in on the page. If it ends on one that doesn't open, paste that page's address."
            }
            (None, SignInEnd::Nothing) => "Sign in on the page. This finishes by itself.",
        })
    }

    /// What the provider has the user know before they sign in on its page.
    pub fn notice(&self) -> Option<&str> {
        let SignInStep::Waiting(link) = &self.step else { return None };
        link.notice.as_deref()
    }

    /// Whose page a sign-in of the agent opens.
    pub fn page(agent: Agent) -> &'static str {
        match agent {
            Agent::Claude => "Claude's sign-in page",
            Agent::Codex => "OpenAI's sign-in page",
            Agent::Antigravity => "Google's sign-in page",
            Agent::OpenCode => "the provider's sign-in page",
        }
    }

    fn code_placeholder(&self) -> &'static str {
        match &self.step {
            SignInStep::Waiting(link) if link.ends_with == SignInEnd::Address => "Paste the address",
            _ => "Paste the code",
        }
    }

    pub fn signed_in_as(&self) -> Option<String> {
        let SignInStep::SignedIn(who) = &self.step else { return None };
        Some(who.clone())
    }

    pub fn can_finish(&self, cx: &App) -> bool {
        if self.finishing {
            return false;
        }
        if matches!(&self.step, SignInStep::Waiting(link) if link.finishes_by_itself()) {
            return true;
        }
        !self.code.read(cx).value().trim().is_empty()
    }

    pub fn code_focused(&self, window: &Window, cx: &App) -> bool {
        self.code.read(cx).focus_handle(cx).is_focused(window)
    }

    /// Starts the sign-in, to `provider` for an agent with several; one that finishes by itself
    /// saves `account` and hands `saved` its id.
    pub fn start(
        &mut self,
        account: AgentAccount,
        provider: Option<ProviderSignIn>,
        saved: impl Fn(String, &mut App) + 'static,
        cx: &mut Context<Self>,
    ) {
        if self.step == SignInStep::Starting {
            return;
        }
        let signed_in = self.step.clone();
        self.cancel(cx);
        if matches!(signed_in, SignInStep::SignedIn(_)) {
            self.before = signed_in;
        }
        self.step = SignInStep::Starting;
        let saved: Saved = Rc::new(saved);
        let (this, server_id, start) = (cx.weak_entity(), self.server_id.clone(), self.starts);
        let store = self.store.downgrade();
        self.store.update(cx, |answering, _| {
            answering.start_agent_sign_in(account.clone(), provider, &server_id.clone(), move |started, cx| {
                let current = this.upgrade().filter(|sign_in| sign_in.read(cx).starts == start);
                let Some(sign_in) = current else {
                    let link = match started {
                        Ok(SignInStarted::Link(link)) => link,
                        Ok(SignInStarted::Done(SignedIn { account, .. })) => return saved(account, cx),
                        Err(_) => return,
                    };
                    // Once the store's answer is over.
                    return cx.defer(move |cx| {
                        let _ = store.update(cx, |store, _| store.cancel_agent_sign_in(&server_id, link.id));
                    });
                };
                sign_in.update(cx, |sign_in, cx| {
                    match started {
                        Ok(SignInStarted::Link(link)) => {
                            let finishes = link.finishes_by_itself();
                            if link.opens_by_itself() {
                                cx.open_url(&link.url);
                            }
                            sign_in.step = SignInStep::Waiting(link);
                            sign_in.focus_code = !finishes;
                            if finishes {
                                sign_in.finish_later(account, saved, cx);
                            } else {
                                sign_in.watch_later(account, saved, cx);
                            }
                        }
                        Ok(SignInStarted::Done(SignedIn { account, who })) => {
                            saved(account, cx);
                            sign_in.step = SignInStep::SignedIn(who);
                        }
                        Err(message) => sign_in.fail(message),
                    }
                    cx.notify();
                });
            })
        });
        cx.notify();
    }

    /// Hands what the page ended with to the sign-in, or waits for one that finishes by itself, and
    /// saves `account` with it; `saved` gets the saved account's id.
    pub fn finish(
        &mut self,
        account: AgentAccount,
        saved: impl Fn(String, &mut App) + 'static,
        cx: &mut Context<Self>,
    ) {
        self.finish_with(account, Rc::new(saved), cx);
    }

    fn finish_with(&mut self, account: AgentAccount, saved: Saved, cx: &mut Context<Self>) {
        let SignInStep::Waiting(link) = &self.step else { return };
        if !self.can_finish(cx) {
            return;
        }
        let (id, waits) = (link.id.clone(), link.finishes_by_itself());
        let code = if waits { String::new() } else { self.code.read(cx).value().trim().to_string() };
        self.finishing = true;
        self.error = None;
        let (this, server_id, waiting) = (cx.weak_entity(), self.server_id.clone(), id.clone());
        self.store.update(cx, |store, _| {
            store.finish_agent_sign_in(&server_id, id, code, account.clone(), move |signed_in, cx| {
                let _ = this.update(cx, |sign_in, cx| {
                    if !matches!(&sign_in.step, SignInStep::Waiting(link) if link.id == waiting) {
                        return;
                    }
                    sign_in.finishing = false;
                    match signed_in {
                        Err(message) if waits && message.contains(STILL_WAITING) => {
                            sign_in.finish_later(account, saved, cx)
                        }
                        Ok(SignedIn { account, who }) => {
                            saved(account, cx);
                            sign_in.step = SignInStep::SignedIn(who);
                        }
                        Err(message) => sign_in.refuse(message),
                    }
                    cx.notify();
                });
            })
        });
        cx.notify();
    }

    /// Waits for a page whose address opens after all, as in a browser on the server itself, while
    /// it can still be pasted.
    fn watch(&self, account: AgentAccount, saved: Saved, cx: &mut Context<Self>) {
        let SignInStep::Waiting(link) = &self.step else { return };
        if link.finishes_by_itself() || link.ends_with != SignInEnd::Address {
            return;
        }
        let (id, this, server_id) = (link.id.clone(), cx.weak_entity(), self.server_id.clone());
        let waiting = id.clone();
        self.store.update(cx, |store, _| {
            store.finish_agent_sign_in(&server_id, id, String::new(), account.clone(), move |signed_in, cx| {
                let _ = this.update(cx, |sign_in, cx| {
                    if !matches!(&sign_in.step, SignInStep::Waiting(link) if link.id == waiting) {
                        return;
                    }
                    match signed_in {
                        Err(message) if message.contains(STILL_WAITING) => sign_in.watch_later(account, saved, cx),
                        Ok(SignedIn { account, who }) => {
                            saved(account, cx);
                            sign_in.step = SignInStep::SignedIn(who);
                            sign_in.finishing = false;
                            sign_in.error = None;
                        }
                        Err(message) if !sign_in.finishing && message.ends_with(OVER) => sign_in.refuse(message),
                        Err(_) => {}
                    }
                    cx.notify();
                });
            })
        });
    }

    fn watch_later(&self, account: AgentAccount, saved: Saved, cx: &mut Context<Self>) {
        let this = cx.weak_entity();
        cx.defer(move |cx| {
            let _ = this.update(cx, |sign_in, cx| sign_in.watch(account, saved, cx));
        });
    }

    /// Asks once the store's answer is over, for a sign-in that finishes by itself.
    fn finish_later(&self, account: AgentAccount, saved: Saved, cx: &mut Context<Self>) {
        let this = cx.weak_entity();
        cx.defer(move |cx| {
            let _ = this.update(cx, |sign_in, cx| sign_in.finish_with(account, saved, cx));
        });
    }

    /// A sign-in that is over says so; one refused for the account it would save waits for the
    /// code again.
    fn refuse(&mut self, message: String) {
        if !message.ends_with(OVER) {
            self.error = Some(message);
            return;
        }
        self.fail(message);
    }

    /// Stops a sign-in that waits for its code, as closing the sheet or changing the folder does.
    pub fn cancel(&mut self, cx: &mut App) {
        self.starts += 1;
        if let SignInStep::Waiting(link) = &self.step {
            let (server_id, id) = (self.server_id.clone(), link.id.clone());
            self.store.update(cx, |store, _| store.cancel_agent_sign_in(&server_id, id));
        }
        self.step = SignInStep::Idle;
        self.before = SignInStep::Idle;
        self.finishing = false;
        self.error = None;
    }

    /// Its answer, or the user on its page, is still waited for.
    pub fn pending(&self) -> bool {
        matches!(self.step, SignInStep::Starting | SignInStep::Waiting(_))
    }

    /// Stops a sign-in that hasn't finished and forgets why the last one failed, as going back from
    /// its page does: who was signed in before still is.
    pub fn leave(&mut self, cx: &mut Context<Self>) {
        if self.pending() {
            let before = self.before.clone();
            self.cancel(cx);
            self.step = before;
        }
        self.error = None;
        cx.notify();
    }

    fn fail(&mut self, message: String) {
        self.step = self.before.clone();
        self.error = Some(message);
    }
}

/// The page to sign in on and the code to paste or to enter there, or who is signed in with the
/// way to sign in again.
#[derive(IntoElement)]
pub struct SignInSteps {
    sign_in: Entity<AccountSignIn>,
    signed_in_as: Option<String>,
    /// Whatever else the code waits for besides being typed.
    can_finish: bool,
    /// Once signed in, it offers to sign in again.
    signs_in_again: bool,
    start: Run,
    finish: Run,
}

impl SignInSteps {
    pub fn new(
        sign_in: &Entity<AccountSignIn>,
        signed_in_as: Option<String>,
        start: impl Fn(&mut Window, &mut App) + 'static,
        finish: impl Fn(&mut Window, &mut App) + 'static,
    ) -> Self {
        Self {
            sign_in: sign_in.clone(),
            signed_in_as,
            can_finish: true,
            signs_in_again: true,
            start: Rc::new(start),
            finish: Rc::new(finish),
        }
    }

    pub fn can_finish(mut self, can_finish: bool) -> Self {
        self.can_finish = can_finish;
        self
    }

    pub fn signs_in_again(mut self, signs_in_again: bool) -> Self {
        self.signs_in_again = signs_in_again;
        self
    }
}

impl RenderOnce for SignInSteps {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let focus = self.sign_in.update(cx, |sign_in, _| std::mem::take(&mut sign_in.focus_code));
        let code = self.sign_in.read(cx).code.clone();
        if focus {
            let placeholder = self.sign_in.read(cx).code_placeholder();
            code.update(cx, |code, cx| {
                code.set_placeholder(placeholder, window, cx);
                code.set_value("", window, cx);
                code.focus(window, cx);
            });
        }
        let c = colors(cx);
        let sign_in = self.sign_in.read(cx);
        if let SignInStep::Waiting(link) = &sign_in.step {
            let page = CommandBox::new("sign-in-link", Some(link.url.clone())).link(link.url.clone());
            let steps = div().flex().flex_col().gap(px(6.)).child(page);
            if let Some(device_code) = &link.device_code {
                return steps
                    .child(div().py(px(6.)).child(DeviceCode(device_code.clone().into())))
                    .child(div().px(px(4.)).child(waiting("Waiting for you to enter the code")))
                    .into_any_element();
            }
            if link.finishes_by_itself() {
                return steps
                    .child(div().px(px(4.)).py(px(6.)).child(waiting("Waiting for you to sign in")))
                    .into_any_element();
            }
            let finish = self.finish.clone();
            let button = ActionButton::new("finish-sign-in", "Sign In")
                .primary()
                .pending(sign_in.finishing)
                .disabled(!sign_in.can_finish(cx) || !self.can_finish)
                .on_click(move |_, window, cx| finish(window, cx));
            let field = div().flex_1().min_w_0().child(InputField::new(&code).monospaced(true));
            return steps.child(div().flex().items_center().gap(px(6.)).child(field).child(button)).into_any_element();
        }
        let who = self.signed_in_as;
        let start = self.start.clone();
        let button = (who.is_none() || self.signs_in_again).then(|| {
            ActionButton::new("start-sign-in", if who.is_none() { "Sign In" } else { "Sign In Again" })
                .pending(sign_in.step == SignInStep::Starting)
                .disabled(!self.can_finish)
                .on_click(move |_, window, cx| start(window, cx))
        });
        div()
            .flex()
            .items_center()
            .gap(px(10.))
            .child(
                div()
                    .min_w_0()
                    .px(px(4.))
                    .text_size(TextSize::Sm)
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(if who.is_none() { c.muted_foreground } else { c.foreground })
                    .whitespace_nowrap()
                    .overflow_hidden()
                    .text_ellipsis_middle()
                    .child(who.map_or("Not signed in".to_string(), |who| format!("Signed in as {who}"))),
            )
            .child(div().flex_1().min_w(px(12.)))
            .children(button)
            .into_any_element()
    }
}

/// The code a sign-in shows, to enter on its page, with the way to copy it.
#[derive(IntoElement)]
struct DeviceCode(SharedString);

impl RenderOnce for DeviceCode {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let copied = self.0.clone();
        div()
            .w_full()
            .flex()
            .items_center()
            .justify_center()
            .gap(px(10.))
            .child(
                div()
                    .text_size(TextSize::Xxl)
                    .font_weight(FontWeight::SEMIBOLD)
                    .font_family(mono_font())
                    .text_color(colors(cx).foreground)
                    .child(self.0),
            )
            .child(CopyButton::new("copy-device-code", "Copy the code", move |_, cx| {
                cx.write_to_clipboard(ClipboardItem::new_string(copied.to_string()))
            }))
    }
}

/// What a sign-in shows while it waits.
pub fn waiting(words: &'static str) -> impl IntoElement {
    WaitingFor(words)
}

#[derive(IntoElement)]
struct WaitingFor(&'static str);

impl RenderOnce for WaitingFor {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        div()
            .flex()
            .items_center()
            .gap(px(8.))
            .text_size(TextSize::Sm)
            .text_color(colors(cx).muted_foreground)
            .child(Spinner::new(IconSize::Md).render(cx))
            .child(self.0)
    }
}
