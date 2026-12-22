//! Signing an OpenCode account in, which signs in to any number of providers of models, as the Mac
//! app's `ProviderRows` and `ProviderSheet` do: those it is signed in to, and a modal that adds one,
//! a step at a time. `AccountSignIn` does the sign-in itself, and the sheet the providers are in
//! gives it the account.

use std::collections::HashMap;
use std::time::Duration;

use gpui_kit::component::input::{Enter, InputEvent, InputState, MoveDown, MoveUp};
use gpui_kit::prelude::*;
use gpui_kit::*;
use motile_core::model_search;
use motile_protocol::wire::{AgentAccount, ProviderSignIn, SignInField, SignInMethod, SignInProvider};

use super::account_sheet::field;
use super::sign_in_steps::{AccountSignIn, SignInStep, SignInSteps, waiting};
use crate::store::Store;
use crate::theme::{ControlSize, IconSize, Layer, Opacity, Surface, TextSize, colors};
use crate::ui::control::InputVariant;
use crate::ui::dropdown_list as list;
use crate::ui::modal::modal;
use crate::ui::navigator::{NavItem, NavKey, NavMode, NavOutcome, Navigator};
use crate::ui::parts::{EDGE_FADE, edge_fade, hidden_edges};
use crate::ui::{ActionButton, Chip, InputField, Select, Spinner, beside, icons};

/// How long the form rests before the providers are asked for again with what it has.
const FORM_RESTS: Duration = Duration::from_millis(400);
const SHEET_WIDTH: f32 = 460.;
const PICKER_HEIGHT: f32 = 320.;

/// What the sheet does for its providers, with the account as its form has it.
pub enum ProviderAsk {
    List,
    SignIn(ProviderSignIn),
    Finish,
    SignOut(String),
}

/// What the way picked to sign in to a provider asks for.
struct ProviderForm {
    provider: SignInProvider,
    method: SignInMethod,
    typed: HashMap<String, Entity<InputState>>,
    picked: HashMap<String, String>,
    _subscriptions: Vec<Subscription>,
}

impl ProviderForm {
    fn values(&self, cx: &App) -> HashMap<String, String> {
        let typed = self.typed.iter().map(|(key, input)| (key.clone(), input.read(cx).value().to_string()));
        typed.chain(self.picked.clone()).collect()
    }
}

/// The fields the user is asked for while the form holds `values`.
fn shown_fields<'a>(fields: &'a [SignInField], values: &HashMap<String, String>) -> Vec<&'a SignInField> {
    fields.iter().fold(Vec::new(), |mut shown: Vec<&SignInField>, field| {
        let asked = field.only_when.as_ref().is_none_or(|when| {
            values.get(&when.key) == Some(&when.value) && shown.iter().any(|other| other.key == when.key)
        });
        if asked {
            shown.push(field);
        }
        shown
    })
}

/// What the form signs in with, once every required field the user is asked for is filled in.
fn filled_in(fields: &[SignInField], values: &HashMap<String, String>) -> Option<HashMap<String, String>> {
    shown_fields(fields, values)
        .into_iter()
        .map(|field| {
            let value = values.get(&field.key).map(|value| value.trim()).unwrap_or_default();
            (!field.required || !value.is_empty()).then(|| (field.key.clone(), value.to_string()))
        })
        .collect()
}

fn first_values(fields: &[SignInField]) -> HashMap<String, String> {
    fields.iter().map(|field| (field.key.clone(), field.value.clone())).collect()
}

/// The providers a search finds, by their places: every word in the name or the id.
fn matching(providers: &[SignInProvider], query: &str) -> Vec<usize> {
    let words = model_search::words(query);
    let found = |provider: &SignInProvider| model_search::matches(&words, &[&provider.name, &provider.id]);
    providers.iter().enumerate().filter(|(_, provider)| found(provider)).map(|(place, _)| place).collect()
}

/// The providers an account signs in to, as its server lists them.
pub struct AccountProviders {
    store: Entity<Store>,
    server_id: String,
    sign_in: Entity<AccountSignIn>,
    /// None until the server listed them.
    all: Option<Vec<SignInProvider>>,
    pub error: Option<String>,
    signing_out: Option<String>,
    /// Which question it is, so that only the last one's answer counts.
    asks: u64,
    /// Whatever else signing in waits for in the sheet, as the account's name.
    pub can_add: bool,
    /// The modal over the sheet that adds one, while it is open.
    pub adding: Option<Entity<AddProvider>>,
    /// Counts the forms opened and left in that modal.
    pub forms: u64,
}

impl EventEmitter<ProviderAsk> for AccountProviders {}

impl AccountProviders {
    pub fn new(store: Entity<Store>, server_id: String, sign_in: Entity<AccountSignIn>) -> Self {
        Self {
            store,
            server_id,
            sign_in,
            all: None,
            error: None,
            signing_out: None,
            asks: 0,
            can_add: true,
            adding: None,
            forms: 0,
        }
    }

    /// Asks the server whom `account` can sign in to.
    pub fn list(&mut self, account: AgentAccount, cx: &mut Context<Self>) {
        let answered = self.answered(cx);
        let server_id = self.server_id.clone();
        self.store.update(cx, |store, _| store.list_sign_in_providers(account, &server_id, answered));
        cx.notify();
    }

    /// Lets go of a list that is another form's, and asks for this one's once it rests.
    pub fn list_once_form_rests(&mut self, cx: &mut Context<Self>) {
        self.all = None;
        self.error = None;
        self.asks += 1;
        let ask = self.asks;
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(FORM_RESTS).await;
            let _ = this.update(cx, |this, cx| {
                if this.asks == ask {
                    cx.emit(ProviderAsk::List);
                }
            });
        })
        .detach();
        cx.notify();
    }

    pub fn sign_out(&mut self, account: AgentAccount, provider: String, cx: &mut Context<Self>) {
        if self.signing_out.is_some() {
            return;
        }
        self.signing_out = Some(provider.clone());
        let answered = self.answered(cx);
        let this = cx.weak_entity();
        let answered = move |answer: Result<Vec<SignInProvider>, String>, cx: &mut App| {
            let _ = this.update(cx, |this, cx| {
                this.signing_out = None;
                cx.notify();
            });
            answered(answer, cx);
        };
        let server_id = self.server_id.clone();
        self.store.update(cx, |store, _| store.sign_out_of_provider(account, provider, &server_id, answered));
        cx.notify();
    }

    /// What takes in the answer to a question, unless another one was asked since.
    fn answered(
        &mut self,
        cx: &mut Context<Self>,
    ) -> impl FnOnce(Result<Vec<SignInProvider>, String>, &mut App) + 'static {
        self.asks += 1;
        self.error = None;
        let (this, ask) = (cx.weak_entity(), self.asks);
        move |answer, cx| {
            let _ = this.update(cx, |this, cx| {
                if this.asks != ask {
                    return;
                }
                match answer {
                    Ok(providers) => this.all = Some(providers),
                    Err(message) => this.error = Some(message),
                }
                cx.notify();
            });
        }
    }

    pub fn add(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (owner, sign_in) = (cx.entity(), self.sign_in.clone());
        self.adding = Some(cx.new(|cx| AddProvider::new(owner, sign_in, window, cx)));
        cx.notify();
    }

    /// Signing in from the form saved the account, so it is done adding one, unless the user left
    /// that form meanwhile.
    pub fn added(&mut self, form: u64, cx: &mut Context<Self>) {
        if self.forms == form {
            self.adding = None;
        }
        cx.emit(ProviderAsk::List);
        cx.notify();
    }

    fn stop_adding(&mut self, cx: &mut Context<Self>) {
        self.adding = None;
        self.forms += 1;
        self.sign_in.update(cx, |sign_in, cx| sign_in.leave(cx));
        cx.notify();
    }

    fn signed_in_row(&self, place: usize, provider: &SignInProvider, cx: &mut Context<Self>) -> Div {
        let id = provider.id.clone();
        let sign_out = provider.signs_out.then(|| {
            let pending = self.signing_out.as_ref() == Some(&id);
            ActionButton::new(("sign-out-of-provider", place), "Sign Out")
                .small()
                .pending(pending)
                .disabled(self.signing_out.is_some() && !pending)
                .on_click(cx.listener(move |_, _, _, cx| cx.emit(ProviderAsk::SignOut(id.clone()))))
        });
        let name = div()
            .flex_1()
            .min_w_0()
            .px(px(4.))
            .text_size(TextSize::Sm)
            .font_weight(FontWeight::MEDIUM)
            .text_color(colors(cx).foreground)
            .truncate()
            .child(provider.name.clone());
        div()
            .w_full()
            .min_h(px(ControlSize::Small.height()))
            .flex()
            .items_center()
            .gap(px(10.))
            .child(name)
            .children(sign_out)
    }

    fn signed_in_to(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let muted = colors(cx).muted_foreground;
        let Some(all) = &self.all else {
            if self.error.is_some() {
                return vec![try_again("list-providers-again", cx.weak_entity()).small().into_any_element()];
            }
            let spinner = div()
                .h(px(ControlSize::Small.height()))
                .px(px(4.))
                .flex()
                .items_center()
                .text_color(muted)
                .child(Spinner::new(IconSize::Md).render(cx));
            return vec![spinner.into_any_element()];
        };
        let signed_in: Vec<AnyElement> = all
            .iter()
            .enumerate()
            .filter(|(_, provider)| provider.signed_in)
            .map(|(place, provider)| self.signed_in_row(place, provider, cx).into_any_element())
            .collect();
        if !signed_in.is_empty() {
            return signed_in;
        }
        let nobody = div()
            .px(px(4.))
            .text_size(TextSize::Sm)
            .text_color(muted)
            .child("Not signed in. OpenCode's free models work without it.");
        vec![nobody.into_any_element()]
    }
}

impl Render for AccountProviders {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let add = ActionButton::new("add-provider", "Add a Provider")
            .symbol("plus")
            .small()
            .disabled(!self.can_add)
            .on_click(cx.listener(|this, _, window, cx| this.add(window, cx)));
        div().w_full().flex().flex_col().items_start().gap(px(6.)).children(self.signed_in_to(cx)).child(add)
    }
}

fn try_again(id: &'static str, providers: WeakEntity<AccountProviders>) -> ActionButton {
    ActionButton::new(id, "Try Again").symbol("rotate-cw").on_click(move |_, _, cx| {
        let _ = providers.update(cx, |_, cx| cx.emit(ProviderAsk::List));
    })
}

/// How far adding a provider has come.
#[derive(Clone)]
enum Step {
    Providers,
    /// Which way to sign in to it, for one with several.
    Methods(SignInProvider),
    Fields,
    Page,
}

/// The modal that adds a provider, a step at a time: the provider, how to sign in to it, what that
/// asks for and its page.
pub struct AddProvider {
    providers: WeakEntity<AccountProviders>,
    sign_in: Entity<AccountSignIn>,
    /// The step it is at, over the ones it goes back to.
    path: Vec<Step>,
    form: Option<ProviderForm>,
    query: Entity<InputState>,
    /// The places of the providers the search finds.
    found: Vec<usize>,
    nav: Navigator,
    scroll: UniformListScrollHandle,
    /// Takes the keys once it is drawn, as the modal keeps them from what isn't yet.
    focus_next: Option<Entity<InputState>>,
    /// It has closed and fades out.
    pub leaving: bool,
    _subscriptions: Vec<Subscription>,
}

impl AddProvider {
    fn new(
        providers: Entity<AccountProviders>,
        sign_in: Entity<AccountSignIn>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let query = cx.new(|cx| InputState::new(window, cx).placeholder("Search providers"));
        let subscriptions = vec![
            cx.observe(&providers, |_, _, cx| cx.notify()),
            cx.observe_in(&sign_in, window, |this, _, _, cx| this.follow_sign_in(cx)),
            cx.subscribe(&query, |this, _, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    this.search(cx);
                }
            }),
        ];
        Self {
            providers: providers.downgrade(),
            sign_in,
            path: vec![Step::Providers],
            form: None,
            focus_next: Some(query.clone()),
            query,
            found: Vec::new(),
            nav: Navigator::default(),
            scroll: UniformListScrollHandle::new(),
            leaving: false,
            _subscriptions: subscriptions,
        }
    }

    fn step(&self) -> &Step {
        self.path.last().unwrap_or(&Step::Providers)
    }

    /// The fields' sign-in goes on on its page.
    fn follow_sign_in(&mut self, cx: &mut Context<Self>) {
        let waits = matches!(self.sign_in.read(cx).step, SignInStep::Waiting(_));
        if waits && matches!(self.step(), Step::Fields) {
            self.path.push(Step::Page);
        }
        cx.notify();
    }

    fn title(&self) -> String {
        let provider = match self.step() {
            Step::Providers => None,
            Step::Methods(provider) => Some(provider),
            Step::Fields | Step::Page => self.form.as_ref().map(|form| &form.provider),
        };
        provider.map_or("Add a Provider".into(), |provider| format!("Sign In to {}", provider.name))
    }

    fn close(&self, cx: &mut App) {
        let _ = self.providers.update(cx, |providers, cx| providers.stop_adding(cx));
    }

    fn back(&mut self, cx: &mut Context<Self>) {
        self.path.pop();
        let _ = self.providers.update(cx, |providers, _| providers.forms += 1);
        self.nav.set(None);
        self.sign_in.update(cx, |sign_in, cx| sign_in.leave(cx));
        self.focus_next = match self.step() {
            Step::Providers => Some(self.query.clone()),
            Step::Fields => self.first_typed(cx),
            Step::Methods(_) | Step::Page => None,
        };
        cx.notify();
    }

    fn first_typed(&self, cx: &App) -> Option<Entity<InputState>> {
        let form = self.form.as_ref()?;
        let shown = shown_fields(&form.method.fields, &form.values(cx));
        shown.into_iter().find_map(|field| form.typed.get(&field.key).cloned())
    }

    /// Goes on to how to sign in to the provider, or to what its only way asks for.
    fn pick(&mut self, provider: SignInProvider, window: &mut Window, cx: &mut Context<Self>) {
        self.nav.set(None);
        match provider.methods.as_slice() {
            [] => {}
            [method] => {
                let method = method.clone();
                self.fill_in(provider, method, window, cx);
            }
            _ => self.path.push(Step::Methods(provider)),
        }
        cx.notify();
    }

    /// Goes on to what the way to sign in asks for, or starts it when that is nothing.
    fn fill_in(&mut self, provider: SignInProvider, method: SignInMethod, window: &mut Window, cx: &mut Context<Self>) {
        let (picked, typed): (Vec<_>, Vec<_>) = method.fields.iter().partition(|field| !field.options.is_empty());
        let picked = picked.into_iter().map(|field| (field.key.clone(), field.value.clone())).collect();
        let typed: HashMap<_, _> = typed
            .into_iter()
            .map(|field| {
                let input = cx.new(|cx| {
                    InputState::new(window, cx)
                        .placeholder(field.placeholder.clone().unwrap_or_default())
                        .default_value(field.value.clone())
                });
                (field.key.clone(), input)
            })
            .collect();
        let subscriptions = typed.values().map(|input| cx.subscribe(input, |_, _, _: &InputEvent, cx| cx.notify()));
        let subscriptions = subscriptions.collect();
        let asks = !shown_fields(&method.fields, &first_values(&method.fields)).is_empty();
        self.form = Some(ProviderForm { provider, method, typed, picked, _subscriptions: subscriptions });
        if asks {
            self.path.push(Step::Fields);
            self.focus_next = self.first_typed(cx);
        } else {
            self.path.push(Step::Page);
            self.start(cx);
        }
        cx.notify();
    }

    fn ready(&self, cx: &App) -> Option<ProviderSignIn> {
        let form = self.form.as_ref()?;
        let values = filled_in(&form.method.fields, &form.values(cx))?;
        Some(ProviderSignIn { id: form.provider.id.clone(), method: form.method.id.clone(), values })
    }

    /// Signs in with what the form has, once it has all it takes.
    fn start(&self, cx: &mut Context<Self>) {
        if self.sign_in.read(cx).pending() {
            return;
        }
        let Some(sign_in) = self.ready(cx) else { return };
        let _ = self.providers.update(cx, |_, cx| cx.emit(ProviderAsk::SignIn(sign_in)));
    }

    fn finish(&self, cx: &mut App) {
        let _ = self.providers.update(cx, |_, cx| cx.emit(ProviderAsk::Finish));
    }

    fn failed(&self, cx: &App) -> bool {
        let sign_in = self.sign_in.read(cx);
        !sign_in.pending() && sign_in.error.is_some()
    }

    /// Return does what the primary button does.
    fn press_return(&self, cx: &mut Context<Self>) {
        match self.step() {
            Step::Fields => self.start(cx),
            Step::Page if self.failed(cx) => self.start(cx),
            Step::Page => self.finish(cx),
            Step::Providers | Step::Methods(_) => {}
        }
    }

    // MARK: The providers

    fn all<'a>(&self, cx: &'a App) -> &'a [SignInProvider] {
        let providers = self.providers.upgrade().and_then(|providers| providers.read(cx).all.as_deref());
        providers.unwrap_or_default()
    }

    fn find(&mut self, cx: &App) {
        self.found = matching(self.all(cx), &self.query.read(cx).value());
    }

    fn items<'a>(&self, cx: &'a App) -> Vec<NavItem<'a>> {
        let all = self.all(cx);
        let found = self.found.iter().filter_map(|place| all.get(*place));
        found.map(|provider| NavItem::new(&provider.name).enabled(!provider.methods.is_empty())).collect()
    }

    fn search(&mut self, cx: &mut Context<Self>) {
        self.find(cx);
        self.nav.highlight_first(&self.items(cx));
        self.scroll.scroll_to_item(0, ScrollStrategy::Top);
        cx.notify();
    }

    fn step_through(&mut self, key: NavKey, cx: &mut Context<Self>) {
        if self.nav.key(&key, &self.items(cx), NavMode::Menu) != NavOutcome::Moved {
            return;
        }
        if let Some(lit) = self.nav.highlighted() {
            self.scroll.scroll_to_item(lit, ScrollStrategy::Nearest);
        }
        cx.notify();
    }

    fn pick_found(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        let provider = self.found.get(index).and_then(|place| self.all(cx).get(*place)).cloned();
        if let Some(provider) = provider {
            self.pick(provider, window, cx);
        }
    }

    /// A row of the step's list, lit while the pointer or the arrow keys have it.
    fn row(&self, index: usize, name: &str, trailing: Option<AnyElement>, cx: &mut Context<Self>) -> Stateful<Div> {
        let group = SharedString::from(format!("add-provider-row-{index}"));
        list::row(("add-provider-row", index), group.clone(), cx)
            .w_full()
            .child(list::light_on(Surface::Secondary, group, self.nav.is_highlighted(index), cx))
            .child(div().relative().flex_1().min_w_0().truncate().child(name.to_string()))
            .children(trailing.map(|trailing| div().relative().flex_shrink_0().flex().child(trailing)))
    }

    fn pressed_with(
        &self,
        index: usize,
        row: Stateful<Div>,
        press: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + 'static,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        row.on_hover(cx.listener(move |this, inside: &bool, _, cx| {
            if *inside {
                this.nav.set(Some(index));
            } else {
                this.nav.leave(index);
            }
            cx.notify();
        }))
        .on_click(cx.listener(move |this, _, window, cx| press(this, window, cx)))
    }

    fn provider_row(&self, index: usize, cx: &mut Context<Self>) -> Stateful<Div> {
        let Some(provider) = self.found.get(index).and_then(|place| self.all(cx).get(*place)) else {
            return div().id(("add-provider-row", index));
        };
        let (name, signed_in, off) = (provider.name.clone(), provider.signed_in, provider.methods.is_empty());
        let mark = signed_in.then(|| Chip::new("Signed in").muted(true).into_any_element());
        let row = self.row(index, &name, mark, cx);
        if off {
            return row.opacity(colors(cx).opacity(Opacity::Disabled));
        }
        self.pressed_with(index, row, move |this, window, cx| this.pick_found(index, window, cx), cx)
    }

    fn unlisted(&self, cx: &mut Context<Self>) -> AnyElement {
        let c = colors(cx);
        let error = self.providers.upgrade().and_then(|providers| providers.read(cx).error.clone());
        let content = div().size_full().p(px(20.)).flex().flex_col().items_center().justify_center().gap(px(10.));
        let Some(error) = error else {
            let spinner = Spinner::new(IconSize::Md).render(cx);
            return content.text_color(c.muted_foreground).child(spinner).into_any_element();
        };
        content
            .child(div().text_center().text_size(TextSize::Sm).text_color(c.destructive).child(error))
            .child(try_again("search-providers-again", self.providers.clone()))
            .into_any_element()
    }

    fn picker(&mut self, cx: &mut Context<Self>) -> AnyElement {
        self.find(cx);
        let c = colors(cx);
        let listed = self.providers.upgrade().is_some_and(|providers| providers.read(cx).all.is_some());
        let content = if !listed {
            self.unlisted(cx)
        } else if self.found.is_empty() {
            div()
                .size_full()
                .flex()
                .items_center()
                .justify_center()
                .text_size(TextSize::Sm)
                .text_color(c.muted_foreground)
                .child("No provider matches")
                .into_any_element()
        } else {
            let rows = uniform_list(
                "providers",
                self.found.len(),
                cx.processor(|this, range: std::ops::Range<usize>, _, cx| {
                    range.map(|index| this.provider_row(index, cx)).collect()
                }),
            );
            let rows = list::padded(rows, list::EDGES, list::CARD).track_scroll(&self.scroll).size_full();
            let (above, below) = hidden_edges(&self.scroll.0.borrow().base_handle);
            let fill = Surface::Background.layer(Layer::Box, c);
            let corner = px(list::RADIUS - list::LINE);
            let fade = |top: bool, hidden: Pixels| edge_fade(top, f32::from(hidden), EDGE_FADE, fill);
            div()
                .relative()
                .size_full()
                .on_scroll_wheel(|_, window, _| window.refresh())
                .child(rows)
                .when(above > px(0.), |scroll| scroll.child(fade(true, above).rounded_t(corner)))
                .when(below > px(0.), |scroll| scroll.child(fade(false, below).rounded_b(corner)))
                .into_any_element()
        };
        let search = InputField::new(&self.query).icon("search").variant(InputVariant::Filled).clearable(true);
        div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .capture_action(cx.listener(|this, _: &MoveUp, _, cx| {
                cx.stop_propagation();
                this.step_through(NavKey::Up, cx);
            }))
            .capture_action(cx.listener(|this, _: &MoveDown, _, cx| {
                cx.stop_propagation();
                this.step_through(NavKey::Down, cx);
            }))
            .capture_action(cx.listener(|this, _: &Enter, window, cx| {
                cx.stop_propagation();
                if let Some(lit) = this.nav.highlighted() {
                    this.pick_found(lit, window, cx);
                }
            }))
            .child(search)
            .child(boxed(cx).h(px(PICKER_HEIGHT)).child(content))
            .into_any_element()
    }

    // MARK: Signing in

    fn methods(&self, provider: &SignInProvider, cx: &mut Context<Self>) -> AnyElement {
        let tint = colors(cx).muted_stronger_foreground;
        let methods: Vec<_> = provider
            .methods
            .iter()
            .enumerate()
            .map(|(index, method)| {
                let (provider, method) = (provider.clone(), method.clone());
                let onward = icons::symbol("chevron-right", IconSize::Sm).text_color(tint).into_any_element();
                let row = self.row(index, &method.name, Some(onward), cx);
                let press = move |this: &mut Self, window: &mut Window, cx: &mut Context<Self>| {
                    this.nav.set(None);
                    this.fill_in(provider.clone(), method.clone(), window, cx)
                };
                self.pressed_with(index, row, press, cx)
            })
            .collect();
        list::padded(boxed(cx), list::EDGES, list::CARD).flex().flex_col().children(methods).into_any_element()
    }

    fn fields(&self, cx: &mut Context<Self>) -> AnyElement {
        let Some(form) = &self.form else { return div().into_any_element() };
        let asked = shown_fields(&form.method.fields, &form.values(cx)).into_iter().map(|asked| {
            let content = match form.typed.get(&asked.key) {
                Some(input) => InputField::new(input).monospaced(asked.secret).secure(asked.secret).into_any_element(),
                None => Self::options(asked, form.picked.get(&asked.key), cx).into_any_element(),
            };
            field(&asked.name, asked.description.clone(), content, cx)
        });
        let asked: Vec<Div> = asked.collect();
        let error = self.sign_in.read(cx).error.clone().map(|error| note(error, true, cx));
        div().flex().flex_col().gap(px(14.)).children(asked).children(error).into_any_element()
    }

    fn options(asked: &SignInField, picked: Option<&String>, cx: &mut Context<Self>) -> Select {
        let names = asked.options.iter().map(|option| option.name.clone().into()).collect();
        let chosen = asked.options.iter().position(|option| Some(&option.value) == picked);
        let (this, key, options) = (cx.weak_entity(), asked.key.clone(), asked.options.clone());
        Select::new(SharedString::from(format!("provider-field-{key}")), names, chosen).on_select(
            move |place, _, cx| {
                let _ = this.update(cx, |this, cx| {
                    let Some(form) = &mut this.form else { return };
                    form.picked.insert(key.clone(), options[place].value.clone());
                    cx.notify();
                });
            },
        )
    }

    fn page(&self, cx: &mut Context<Self>) -> AnyElement {
        let sign_in = self.sign_in.read(cx);
        let steps = match sign_in.step {
            SignInStep::Starting => Some(waiting("Starting the sign-in").into_any_element()),
            SignInStep::Waiting(_) => {
                let this = cx.weak_entity();
                let finish = move |_: &mut Window, cx: &mut App| {
                    let _ = this.update(cx, |this, cx| this.finish(cx));
                };
                Some(SignInSteps::new(&self.sign_in, None, |_, _| {}, finish).into_any_element())
            }
            SignInStep::Idle | SignInStep::SignedIn(_) => None,
        };
        let failed = sign_in.error.is_some();
        let caption = sign_in.error.clone().or_else(|| sign_in.waiting_caption().map(str::to_string));
        let caption = caption.map(|caption| note(caption, failed, cx));
        let notice = sign_in.notice().map(|notice| note(notice.to_string(), false, cx));
        div().flex().flex_col().gap(px(6.)).children(steps).children(caption).children(notice).into_any_element()
    }

    fn footer(&self, cx: &mut Context<Self>) -> Div {
        let primary = match self.step() {
            Step::Providers => {
                let cancel = ActionButton::new("add-provider-cancel", "Cancel")
                    .ghost()
                    .on_click(cx.listener(|this, _, _, cx| this.close(cx)));
                return div().flex().justify_end().child(cancel);
            }
            Step::Methods(_) => None,
            Step::Fields => Some(
                ActionButton::new("add-provider-sign-in", "Sign In")
                    .pending(self.sign_in.read(cx).step == SignInStep::Starting)
                    .disabled(self.ready(cx).is_none()),
            ),
            Step::Page => self.failed(cx).then(|| ActionButton::new("add-provider-again", "Try Again")),
        };
        let primary = primary.map(|button| {
            button.primary().margin(beside(4., 0.)).on_click(cx.listener(|this, _, _, cx| this.start(cx)))
        });
        let back = ActionButton::new("add-provider-back", "Back")
            .ghost()
            .when(primary.is_some(), |back| back.margin(beside(0., 4.)))
            .on_click(cx.listener(|this, _, _, cx| this.back(cx)));
        div().flex().justify_end().child(back).children(primary)
    }
}

fn boxed(cx: &App) -> Div {
    let c = colors(cx);
    div()
        .w_full()
        .rounded(px(list::RADIUS))
        .bg(Surface::Background.layer(Layer::Box, c))
        .border_1()
        .border_color(Surface::Background.border(c))
        .overflow_hidden()
}

fn note(text: String, failed: bool, cx: &App) -> Div {
    let c = colors(cx);
    let tint = if failed { c.destructive } else { c.muted_stronger_foreground };
    div().px(px(4.)).text_size(TextSize::Xs).text_color(tint).child(text)
}

impl Render for AddProvider {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if let Some(input) = self.focus_next.take() {
            window.on_next_frame(move |window, cx| input.update(cx, |input, cx| input.focus(window, cx)));
        }
        let step = self.step().clone();
        let content = match &step {
            Step::Providers => self.picker(cx),
            Step::Methods(provider) => self.methods(provider, cx),
            Step::Fields => self.fields(cx),
            Step::Page => self.page(cx),
        };
        let title = div().text_size(TextSize::Lg).font_weight(FontWeight::SEMIBOLD).child(self.title());
        let content = div()
            .p(px(20.))
            .flex()
            .flex_col()
            .gap(px(14.))
            .text_color(colors(cx).foreground)
            .child(title)
            .child(content)
            .child(self.footer(cx));
        let (close, press) = (cx.weak_entity(), cx.weak_entity());
        modal("add-provider", div().id("add-provider-scroll").overflow_y_scroll().child(content), move |_, cx| {
            let _ = close.update(cx, |this, cx| this.close(cx));
        })
        .on_return(move |_, cx| {
            let _ = press.update(cx, |this, cx| this.press_return(cx));
        })
        .width(SHEET_WIDTH)
        .leaving(self.leaving)
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use motile_protocol::wire::{SignInCondition, SignInField, SignInOption, SignInProvider};

    use super::{filled_in, first_values, matching, shown_fields};

    fn asked(key: &str, required: bool) -> SignInField {
        SignInField {
            key: key.into(),
            name: key.into(),
            description: None,
            placeholder: None,
            value: String::new(),
            options: Vec::new(),
            secret: false,
            required,
            only_when: None,
        }
    }

    fn only_when(field: SignInField, key: &str, value: &str) -> SignInField {
        SignInField { only_when: Some(SignInCondition { key: key.into(), value: value.into() }), ..field }
    }

    fn values(pairs: &[(&str, &str)]) -> HashMap<String, String> {
        pairs.iter().map(|(key, value)| (key.to_string(), value.to_string())).collect()
    }

    fn deployment() -> Vec<SignInField> {
        let option = |value: &str| SignInOption { value: value.into(), name: value.into() };
        let options = vec![option("cloud"), option("own")];
        vec![
            SignInField { options, value: "cloud".into(), ..asked("deployment", true) },
            only_when(asked("address", true), "deployment", "own"),
            only_when(asked("port", false), "address", "a.b"),
        ]
    }

    #[test]
    fn a_field_shows_only_while_another_shown_one_holds_its_value() {
        let fields = deployment();
        let shown = |values: &HashMap<String, String>| -> Vec<&str> {
            shown_fields(&fields, values).into_iter().map(|field| field.key.as_str()).collect()
        };
        assert_eq!(shown(&first_values(&fields)), ["deployment"]);
        assert_eq!(shown(&values(&[("deployment", "own")])), ["deployment", "address"]);
        assert_eq!(shown(&values(&[("deployment", "own"), ("address", "a.b")])), ["deployment", "address", "port"]);
        assert_eq!(shown(&values(&[("deployment", "cloud"), ("address", "a.b")])), ["deployment"]);
    }

    #[test]
    fn a_form_is_filled_in_once_its_shown_required_fields_are() {
        let fields = deployment();
        assert_eq!(filled_in(&fields, &values(&[("deployment", "own"), ("address", "  ")])), None);
        assert_eq!(
            filled_in(&fields, &values(&[("deployment", "own"), ("address", " c.d ")])),
            Some(values(&[("deployment", "own"), ("address", "c.d")]))
        );
        assert_eq!(
            filled_in(&fields, &values(&[("deployment", "cloud"), ("address", "c.d")])),
            Some(values(&[("deployment", "cloud")]))
        );
        assert_eq!(filled_in(&[], &HashMap::new()), Some(HashMap::new()));
    }

    #[test]
    fn a_search_finds_providers_by_name_and_id() {
        let provider = |id: &str, name: &str| SignInProvider {
            id: id.into(),
            name: name.into(),
            signed_in: false,
            signs_out: false,
            methods: Vec::new(),
        };
        let providers = [provider("openai", "OpenAI"), provider("xai", "Grok"), provider("openrouter", "OpenRouter")];
        assert_eq!(matching(&providers, ""), [0, 1, 2]);
        assert_eq!(matching(&providers, "open"), [0, 2]);
        assert_eq!(matching(&providers, "xai"), [1]);
        assert_eq!(matching(&providers, "gemini"), Vec::<usize>::new());
    }
}
