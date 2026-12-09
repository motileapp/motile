//! Settings → Voice: where dictation writes out, the Whisper models of each machine that runs
//! them, the cloud providers' keys on each server, what is done with what was heard, the
//! dictionaries, the shortcut, and the microphones, with a test of each.

use std::collections::HashMap;

use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::prelude::*;
use gpui_kit::*;
use serde_json::json;

use super::account_sheet::field;
use super::agent_gateway::{large, outline};
use super::layout::{
    Cut, GROUP_GAP, INSET, MARK_DROP, ROW_HEIGHT, TITLE_LINE, footed_label, group, label, large_outset, more, note,
    row, switch_row,
};
use super::mcp_gateway::TOOL_INDENT;
use super::page::SettingsPage;
use crate::composer::dictation::{Wave, wave};
use crate::dictation::MICROPHONES;
use crate::models::Project;
use crate::store::Store;
use crate::store::settings::SettingsSection;
use crate::store::voice::{
    Compute, MicTest, Model, ModelStatus, ModelTest, Provider, ShortcutMode, Target, Word, provider_name,
    provider_symbol,
};
use crate::theme::{ControlSize, IconSize, Radius, Surface, TextSize, colors};
use crate::ui::menu::{Menu, MenuIcon};
use crate::ui::modal::modal;
use crate::ui::{
    ActionButton, ActionMenu, Chip, Highlight, InputField, Segmented, Switch, card_default, divider_on, edges, icons,
    tabular_numbers,
};

/// The languages the voice can be set to, by their BCP 47 tags, after Auto.
const LANGUAGES: [(&str, &str); 30] = [
    ("en", "English"),
    ("tr", "Turkish"),
    ("de", "German"),
    ("fr", "French"),
    ("es", "Spanish"),
    ("it", "Italian"),
    ("pt", "Portuguese"),
    ("nl", "Dutch"),
    ("sv", "Swedish"),
    ("da", "Danish"),
    ("nb", "Norwegian"),
    ("fi", "Finnish"),
    ("pl", "Polish"),
    ("cs", "Czech"),
    ("uk", "Ukrainian"),
    ("ru", "Russian"),
    ("el", "Greek"),
    ("ro", "Romanian"),
    ("hu", "Hungarian"),
    ("ar", "Arabic"),
    ("he", "Hebrew"),
    ("fa", "Persian"),
    ("hi", "Hindi"),
    ("id", "Indonesian"),
    ("vi", "Vietnamese"),
    ("th", "Thai"),
    ("zh", "Chinese"),
    ("ja", "Japanese"),
    ("ko", "Korean"),
    ("ca", "Catalan"),
];
/// How long a machine keeps its model loaded once dictation stops, in seconds; none for always.
const UNLOAD_AFTER: [(u64, &str); 6] =
    [(60, "1 minute"), (180, "3 minutes"), (300, "5 minutes"), (600, "10 minutes"), (1800, "30 minutes"), (0, "Never")];
const COMPUTES: [(Compute, &str); 3] = [(Compute::Auto, "Auto"), (Compute::Gpu, "GPU"), (Compute::Cpu, "CPU")];

fn language_name(code: &str) -> &str {
    LANGUAGES
        .iter()
        .find(|(known, _)| *known == code)
        .map_or(if code == "auto" { "Auto" } else { code }, |(_, name)| name)
}

/// A word and what is written for it, as the fields take them: the misspellings split at commas.
fn word_of(term: &str, aliases: &str) -> Option<Word> {
    let term = term.trim();
    if term.is_empty() {
        return None;
    }
    let aliases = aliases.split(',').map(str::trim).filter(|alias| !alias.is_empty()).map(String::from).collect();
    Some(Word { term: term.to_string(), aliases })
}

const PROVIDERS_CAPTION: &str = "Your servers send recordings to these with their own keys, and ask them not to keep the audio where they allow it.";

/// A cloud provider and the servers that offer it, with how each has it.
struct Offer {
    id: String,
    servers: Vec<(String, Provider)>,
}

/// The servers of `order` that offer providers.
fn offering<'a>(
    order: &'a [String],
    providers: &'a HashMap<String, Vec<Provider>>,
) -> impl Iterator<Item = (&'a String, &'a Vec<Provider>)> {
    order.iter().filter_map(|server| Some((server, providers.get(server).filter(|offered| !offered.is_empty())?)))
}

/// Each provider once, in the order the servers of `order` first offer it.
fn offers(order: &[String], providers: &HashMap<String, Vec<Provider>>) -> Vec<Offer> {
    let mut offers: Vec<Offer> = Vec::new();
    for (server, offered) in offering(order, providers) {
        for provider in offered {
            let entry = (server.clone(), provider.clone());
            match offers.iter_mut().find(|offer| offer.id == provider.id) {
                Some(offer) => offer.servers.push(entry),
                None => offers.push(Offer { id: provider.id.clone(), servers: vec![entry] }),
            }
        }
    }
    offers
}

fn named(prefix: &str, key: &str) -> ElementId {
    ElementId::Name(format!("{prefix}-{key}").into())
}

const WORD_EXAMPLE: &str = "Dictation writes Motile wherever it hears motel or mo tile.";
const FULL: &str = "Full: 100 words at most, yours and a project’s together.";

/// The fields that add a word to one of the dictionaries.
struct WordFields {
    term: Entity<InputState>,
    aliases: Entity<InputState>,
}

impl WordFields {
    fn new(window: &mut Window, cx: &mut App) -> Self {
        Self {
            term: cx.new(|cx| InputState::new(window, cx).placeholder("Correct spelling (Motile)")),
            aliases: cx.new(|cx| InputState::new(window, cx).placeholder("Heard as (motel, mo tile)")),
        }
    }

    /// The word they hold, which empties them.
    fn take(&self, window: &mut Window, cx: &mut App) -> Option<Word> {
        let word = word_of(&self.term.read(cx).value(), &self.aliases.read(cx).value())?;
        self.term.update(cx, |field, cx| field.set_value("", window, cx));
        self.aliases.update(cx, |field, cx| field.set_value("", window, cx));
        Some(word)
    }
}

pub struct VoicePage {
    store: Entity<Store>,
    /// The machine whose models show: `None` for this device.
    machine: Option<Option<String>>,
    /// The language the catalog is narrowed to.
    language: Option<String>,
    existing: Entity<InputState>,
    cue: Entity<InputState>,
    personal: WordFields,
    page: WeakEntity<SettingsPage>,
    /// The providers the user opened or closed. The others are open while one of their servers has a key.
    folds: HashMap<String, bool>,
    _subscriptions: Vec<Subscription>,
}

impl VoicePage {
    pub fn new(
        store: Entity<Store>,
        page: WeakEntity<SettingsPage>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        store.update(cx, |store, cx| store.read_microphones(cx));
        let existing = cx.new(|cx| InputState::new(window, cx).placeholder("Path to a ggml or gguf file"));
        let cue = store.read(cx).voice.settings.correction_cue.clone().unwrap_or_default();
        let cue = cx.new(|cx| InputState::new(window, cx).placeholder("scratch that").default_value(cue));
        let saving = store.clone();
        let subscriptions = vec![
            cx.observe(&store, |_, _, cx| cx.notify()),
            cx.subscribe(&cue, move |_, field, event: &InputEvent, cx| {
                if !matches!(event, InputEvent::Blur | InputEvent::PressEnter { .. }) {
                    return;
                }
                let cue = field.read(cx).value().trim().to_string();
                saving.update(cx, |store, cx| {
                    let cue = Some(cue);
                    if store.voice.settings.correction_cue != cue {
                        store.set_voice(|settings| settings.correction_cue = cue);
                        cx.notify();
                    }
                });
            }),
        ];
        Self {
            store,
            machine: None,
            language: None,
            existing,
            cue,
            personal: WordFields::new(window, cx),
            page,
            folds: HashMap::new(),
            _subscriptions: subscriptions,
        }
    }

    /// Where the audio goes.
    fn target(&self, cx: &mut Context<Self>) -> AnyElement {
        let store = self.store.read(cx);
        let targets = store.voice_targets();
        if targets.is_empty() {
            return group(
                "voice-target",
                "Dictation",
                None,
                true,
                vec![note(
                    "Dictation writes out on a server of yours, or with a cloud provider whose key is on one, once one of them offers it.",
                    cx,
                )],
                cx,
            );
        }
        let chosen = store.voice.target();
        let title = chosen.as_ref().map_or("Choose".to_string(), |target| store.target_name(target));
        let description = match &chosen {
            Some(Target::Device) => "Whisper writes it out here; your audio never leaves this computer.".to_string(),
            Some(Target::Server { server }) => {
                format!(
                    "{} writes it out with its own model; your audio goes there and nowhere else.",
                    store.server_name(server)
                )
            }
            Some(Target::Cloud { server, provider }) => format!(
                "{} writes it out; {} sends it your audio with its key and keeps none of it.",
                provider_name(provider),
                store.server_name(server)
            ),
            None => "Nothing is recorded until you choose.".to_string(),
        };
        let icon = chosen.as_ref().map(|target| store.target_symbol(target));
        let names: Vec<(Target, String, &'static str)> = targets
            .iter()
            .map(|target| (target.clone(), store.target_name(target), store.target_symbol(target)))
            .collect();
        let page = self.store.clone();
        let menu = ActionMenu::new("voice-target", title, move |_, _| {
            names.iter().fold(Menu::new(), |menu, (target, name, symbol)| {
                let (store, target) = (page.clone(), target.clone());
                let icon = Some(MenuIcon::Symbol((*symbol).into()));
                menu.choice(chosen.as_ref() == Some(&target), name.clone(), icon, None, move |_, cx| {
                    let target = target.clone();
                    store.update(cx, |store, cx| {
                        store.set_voice(|settings| settings.target = Some(target));
                        cx.notify();
                    })
                })
            })
        })
        .button(outline);
        let leading = label("Transcribe with", Some(description), icon, Cut::Wraps, cx);
        group(
            "voice-target",
            "Dictation",
            None,
            true,
            vec![row(vec![leading], vec![menu.into_any_element()]).into_any_element()],
            cx,
        )
    }

    /// A machine's Whisper models: the catalog, a file of its own, and how it runs them.
    fn models(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let store = self.store.read(cx);
        let machines = store.voice.machines();
        let machine =
            self.machine.clone().filter(|machine| machines.contains(machine)).or_else(|| machines.first().cloned())?;
        let models = store.voice.models.get(&machine)?.clone();
        let mut rows = Vec::new();
        let page = cx.weak_entity();
        if machines.len() > 1 {
            let names: Vec<(Option<String>, String, &'static str)> = machines
                .iter()
                .map(|machine| (machine.clone(), store.machine_name(machine), store.machine_symbol(machine)))
                .collect();
            let chosen = machine.clone();
            let picker = ActionMenu::new("voice-machine", store.machine_name(&machine), move |_, _| {
                names.iter().fold(Menu::new(), |menu, (machine, name, symbol)| {
                    let (page, machine) = (page.clone(), machine.clone());
                    let icon = Some(MenuIcon::Symbol((*symbol).into()));
                    menu.choice(machine == chosen, name.clone(), icon, None, move |_, cx| {
                        let machine = machine.clone();
                        let _ = page.update(cx, |page, cx| {
                            page.machine = Some(machine);
                            cx.notify();
                        });
                    })
                })
            })
            .button(outline);
            let icon = Some(store.machine_symbol(&machine));
            let leading = label("Machine", Some("Where these models download and run".into()), icon, Cut::Wraps, cx);
            rows.push(row(vec![leading], vec![picker.into_any_element()]).into_any_element());
            rows.push(divider_on(Surface::Card, cx).into_any_element());
        }
        let language = self.language.clone();
        let page = cx.weak_entity();
        let filter = ActionMenu::new(
            "voice-model-language",
            language.as_deref().map_or("All languages", language_name).to_string(),
            move |_, _| {
                let choose = |language: Option<String>| {
                    let page = page.clone();
                    move |_: &mut Window, cx: &mut App| {
                        let language = language.clone();
                        let _ = page.update(cx, |page, cx| {
                            page.language = language;
                            cx.notify();
                        });
                    }
                };
                LANGUAGES.iter().fold(Menu::new().item("All languages", choose(None)), |menu, (code, name)| {
                    menu.item(*name, choose(Some(code.to_string())))
                })
            },
        )
        .button(outline);
        let leading =
            label("Models", Some("Whisper’s, from tiny and fast to large and exact".into()), None, Cut::Wraps, cx);
        rows.push(row(vec![leading], vec![filter.into_any_element()]).into_any_element());
        for (index, model) in models
            .models
            .iter()
            .enumerate()
            .filter(|(_, model)| language.as_deref().is_none_or(|language| model.speaks(language)))
        {
            rows.push(divider_on(Surface::Card, cx).into_any_element());
            rows.push(self.model_row(index, &machine, model, cx));
        }
        rows.push(divider_on(Surface::Card, cx).into_any_element());
        let (store, used, path) = (self.store.clone(), machine.clone(), self.existing.clone());
        let use_existing = large("voice-use-existing", "Use").on_click(move |_, window, cx| {
            let file = path.read(cx).value().trim().to_string();
            if file.is_empty() {
                return;
            }
            path.update(cx, |field, cx| field.set_value("", window, cx));
            store.update(cx, |store, _| store.use_existing_voice_model(&used, file));
        });
        let field = InputField::new(&self.existing).size(ControlSize::Large).surface(Surface::Card).into_any_element();
        let leading = footed_label(
            "Use existing",
            Some(format!("A model file already on {}", self.store.read(cx).machine_name(&machine))),
            None,
            Cut::Wraps,
            Some(field),
            cx,
        );
        rows.push(row(vec![leading], vec![use_existing.into_any_element()]).into_any_element());
        let mut groups = vec![group("voice-models", "Transcription", None, true, rows, cx)];
        groups.push(self.running(&machine, &models, cx));
        Some(div().flex().flex_col().gap(px(GROUP_GAP)).children(groups).into_any_element())
    }

    fn model_row(&self, index: usize, machine: &Option<String>, model: &Model, cx: &mut Context<Self>) -> AnyElement {
        let c = colors(cx);
        let speaks = match model.languages.as_slice() {
            [] => "Every language".to_string(),
            [only] => language_name(only).to_string(),
            many => format!("{} languages", many.len()),
        };
        let mut description = format!("{} · {speaks}", crate::format::bytes(model.size));
        if let (ModelStatus::Failed, Some(error)) = (model.status, &model.error) {
            description = format!("{description} · {error}");
        }
        let action = |id: &'static str, title: &'static str, kind: &'static str| {
            let (store, machine, model) = (self.store.clone(), machine.clone(), model.id.clone());
            large((id, index), title).on_click(move |_, _, cx| {
                store.update(cx, |store, cx| {
                    store.voice_model(kind, &machine, &model);
                    cx.notify();
                })
            })
        };
        let mut trailing: Vec<AnyElement> = Vec::new();
        match model.status {
            ModelStatus::Missing => {
                trailing.push(action("voice-model-download", "Download", "download").into_any_element())
            }
            ModelStatus::Failed => {
                trailing.push(action("voice-model-retry", "Try Again", "download").into_any_element())
            }
            ModelStatus::Downloading => {
                trailing.push(
                    div()
                        .text_size(TextSize::Xs)
                        .font_features(tabular_numbers())
                        .text_color(c.muted_stronger_foreground)
                        .child(format!("{}%", (model.fraction() * 100.) as u32))
                        .into_any_element(),
                );
                trailing.push(action("voice-model-cancel", "Cancel", "cancel").into_any_element());
            }
            ModelStatus::Ready if model.selected => {
                trailing.push(Chip::new("In Use").surface(Surface::Card).into_any_element());
            }
            ModelStatus::Ready => trailing.push(action("voice-model-use", "Use Model", "use").into_any_element()),
        }
        if model.status == ModelStatus::Ready {
            let (store, machine, id) = (self.store.clone(), machine.clone(), model.id.clone());
            trailing.push(
                more(("voice-model-more", index), "More", move |_, _| {
                    let (store, machine, id) = (store.clone(), machine.clone(), id.clone());
                    Menu::new().danger_item("Remove", move |_, cx| {
                        store.update(cx, |store, cx| {
                            store.voice_model("remove", &machine, &id);
                            cx.notify();
                        })
                    })
                })
                .into_any_element(),
            );
        }
        let leading = label(model.name.clone(), Some(description), None, Cut::Wraps, cx);
        row(vec![leading], trailing).into_any_element()
    }

    /// How the machine runs its model: on what, for how long, and whether it writes out as it hears.
    fn running(
        &self,
        machine: &Option<String>,
        models: &crate::store::voice::Models,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let mut rows = Vec::new();
        let set = |field: &'static str, value: serde_json::Value| {
            let (store, machine) = (self.store.clone(), machine.clone());
            move |cx: &mut App| {
                let value = value.clone();
                store.update(cx, |store, cx| {
                    store.set_voice_models(&machine, field, value);
                    cx.notify();
                })
            }
        };
        let selected = COMPUTES.iter().position(|(compute, _)| *compute == models.device).unwrap_or_default();
        let sets: Vec<_> = COMPUTES.iter().map(|(compute, _)| set("device", json!(compute))).collect();
        let device = Segmented::new(
            "voice-compute",
            COMPUTES.iter().map(|(_, name)| SharedString::from(*name)).collect(),
            selected,
        )
        .size(ControlSize::Large)
        .on_select(move |index, _, cx| sets[index](cx));
        let leading = label(
            "Run on",
            Some("Auto uses the GPU and falls back to the CPU once if it fails.".into()),
            None,
            Cut::Wraps,
            cx,
        );
        rows.push(row(vec![leading], vec![device.into_any_element()]).into_any_element());
        rows.push(divider_on(Surface::Card, cx).into_any_element());
        let after = UNLOAD_AFTER
            .iter()
            .find(|(secs, _)| *secs == models.idle_unload_secs)
            .map_or("3 minutes", |(_, name)| name);
        let (store, unloading) = (self.store.clone(), machine.clone());
        let unload_after = ActionMenu::new("voice-unload-after", after, move |_, _| {
            UNLOAD_AFTER.iter().fold(Menu::new(), |menu, (secs, name)| {
                let (store, machine, secs) = (store.clone(), unloading.clone(), *secs);
                menu.item(*name, move |_, cx| {
                    store.update(cx, |store, cx| {
                        store.set_voice_models(&machine, "idle_unload_secs", json!(secs));
                        cx.notify();
                    })
                })
            })
        })
        .button(outline);
        let leading = label(
            "Unload when idle",
            Some("Frees its memory once dictation hasn’t been used for this long.".into()),
            None,
            Cut::Wraps,
            cx,
        );
        rows.push(row(vec![leading], vec![unload_after.into_any_element()]).into_any_element());
        rows.push(divider_on(Surface::Card, cx).into_any_element());
        let streams = set("streaming", json!(!models.streaming));
        let streaming = Switch::new("voice-streaming", models.streaming).on_change(move |_, _, cx| streams(cx));
        let leading = label(
            "Streaming transcription",
            Some("Shows what it heard as you speak. Off, it writes out once you stop.".into()),
            None,
            Cut::Wraps,
            cx,
        );
        rows.push(switch_row(vec![leading], streaming).into_any_element());
        rows.push(divider_on(Surface::Card, cx).into_any_element());
        let (store, unloaded) = (self.store.clone(), machine.clone());
        let unload = large("voice-unload", "Unload Now").disabled(!models.loaded).on_click(move |_, _, cx| {
            store.update(cx, |store, _| store.unload_voice_model(&unloaded));
        });
        let said = if models.loaded { "The model is loaded." } else { "The model isn’t loaded." };
        let leading = label("Memory", Some(said.into()), None, Cut::Wraps, cx);
        rows.push(row(vec![leading], vec![unload.into_any_element()]).into_any_element());
        group("voice-advanced", "Advanced", None, true, rows, cx)
    }

    /// The cloud providers the servers offer, each once, with the servers that offer it.
    fn providers(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let store = self.store.read(cx);
        let order: Vec<String> = store.servers.iter().map(|server| server.id.clone()).collect();
        let offers = offers(&order, &store.voice.providers);
        if offers.is_empty() {
            return None;
        }
        let several = offering(&order, &store.voice.providers).count() > 1;
        let mut rows = Vec::new();
        for offer in &offers {
            if !several {
                let (server, provider) = &offer.servers[0];
                let title = provider_name(&offer.id).to_string();
                rows.push(self.server_row(title, provider_symbol(&offer.id), server, provider, false, cx));
                rows.push(divider_on(Surface::Card, cx).into_any_element());
                continue;
            }
            let keyed = offer.servers.iter().any(|(_, provider)| provider.configured);
            let open = self.folds.get(&offer.id).copied().unwrap_or(keyed);
            rows.push(self.provider_fold(offer, open, cx));
            rows.push(divider_on(Surface::Card, cx).into_any_element());
            if !open {
                continue;
            }
            for (server, provider) in &offer.servers {
                let store = self.store.read(cx);
                let (name, icon) = (store.server_name(server), store.server_symbol(server));
                rows.push(self.server_row(name, icon, server, provider, true, cx));
                rows.push(divider_on(Surface::Card, cx).into_any_element());
            }
        }
        rows.pop();
        Some(group("voice-providers", "Cloud providers", Some(PROVIDERS_CAPTION), true, rows, cx))
    }

    /// A provider offered by several servers, which unfolds them; its button sets the key on every one.
    fn provider_fold(&self, offer: &Offer, open: bool, cx: &mut Context<Self>) -> AnyElement {
        let c = colors(cx);
        let store = self.store.read(cx);
        let keyed: Vec<String> = offer
            .servers
            .iter()
            .filter(|(_, provider)| provider.configured)
            .map(|(server, _)| store.server_name(server))
            .collect();
        let every = keyed.len() == offer.servers.len();
        let description = match (keyed.is_empty(), every) {
            (true, _) => "No key".to_string(),
            (false, true) => "Key on every server".to_string(),
            (false, false) => format!("Key on {}", keyed.join(", ")),
        };
        let servers = offer.servers.iter().map(|(server, _)| server.clone()).collect();
        let title = if every { "Change All Keys" } else { "Add Key to All" };
        let button = self.key_button(named("voice-provider-key", &offer.id), title, &offer.id, servers);
        let name = SharedString::from(format!("voice-provider-{}", offer.id));
        let icon = Some(provider_symbol(&offer.id));
        let leading = label(provider_name(&offer.id).to_string(), Some(description), icon, Cut::Wraps, cx);
        let (page, id) = (cx.weak_entity(), offer.id.clone());
        div()
            .id(ElementId::Name(name.clone()))
            .group(name.clone())
            .relative()
            .pl(px(INSET))
            .pr(px(INSET - large_outset()))
            .min_h(px(ROW_HEIGHT))
            .flex()
            .items_center()
            .gap(px(8.))
            .cursor_default()
            .child(
                Highlight::new()
                    .surface(Surface::Card)
                    .radius(Radius::MD)
                    .inset(edges(3., 4., 3., 4.))
                    .render(name, cx),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .py(px(10.))
                    .flex()
                    .items_start()
                    .gap(px(8.))
                    .child(
                        div()
                            .flex_shrink_0()
                            .h(px(TITLE_LINE))
                            .relative()
                            .top(px(MARK_DROP))
                            .flex()
                            .items_center()
                            .text_color(c.muted_foreground)
                            .child(icons::symbol("chevron-right", IconSize::Md).rotate(if open { 90. } else { 0. })),
                    )
                    .child(leading),
            )
            .child(div().block_mouse_except_scroll().child(button))
            .on_click(move |_, _, cx| {
                let _ = page.update(cx, |page, cx| {
                    page.folds.insert(id.clone(), !open);
                    cx.notify();
                });
            })
            .into_any_element()
    }

    /// A provider on one server: its key and the model it uses, under its provider's row when `indented`.
    fn server_row(
        &self,
        title: String,
        icon: &'static str,
        server: &str,
        provider: &Provider,
        indented: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let key = format!("{server}-{}", provider.id);
        let description = match (provider.configured, &provider.model) {
            (true, Some(model)) => format!("Key set · {model}"),
            (true, None) => "Key set".to_string(),
            (false, _) => "No key".to_string(),
        };
        let mut trailing = Vec::new();
        if provider.configured && !provider.models.is_empty() {
            let (store, server_id, id, models) =
                (self.store.clone(), server.to_string(), provider.id.clone(), provider.models.clone());
            let chosen = provider.model.clone();
            trailing.push(
                ActionMenu::new(
                    named("voice-provider-model", &key),
                    chosen.clone().unwrap_or("Model".into()),
                    move |_, _| {
                        models.iter().fold(Menu::new(), |menu, model| {
                            let (store, server, id, model) =
                                (store.clone(), server_id.clone(), id.clone(), model.clone());
                            menu.checked(chosen.as_ref() == Some(&model), model.clone(), move |_, cx| {
                                let model = model.clone();
                                store.update(cx, |store, _| store.set_voice_provider(&server, &id, None, Some(model)));
                            })
                        })
                    },
                )
                .button(outline)
                .into_any_element(),
            );
        }
        let action = if provider.configured { "Change Key" } else { "Add Key" };
        let button =
            self.key_button(named("voice-provider-server-key", &key), action, &provider.id, vec![server.to_string()]);
        trailing.push(button.into_any_element());
        let leading = label(title, Some(description), Some(icon), Cut::Wraps, cx);
        row(vec![leading], trailing).when(indented, |row| row.pl(px(INSET + TOOL_INDENT))).into_any_element()
    }

    /// The button that opens the key sheet of `provider` for `servers`.
    fn key_button(&self, id: ElementId, title: &'static str, provider: &str, servers: Vec<String>) -> ActionButton {
        let (page, provider) = (self.page.clone(), provider.to_string());
        large(id, title).on_click(move |_, window, cx| {
            let (provider, servers) = (provider.clone(), servers.clone());
            let _ = page.update(cx, |page, cx| page.open_voice_key_sheet(provider, servers, window, cx));
        })
    }

    /// The language it listens for, and translating into English.
    fn recognition(&self, cx: &mut Context<Self>) -> AnyElement {
        let settings = self.store.read(cx).voice.settings.clone();
        let store = self.store.clone();
        let chosen = settings.language.clone();
        let menu = ActionMenu::new("voice-language", language_name(&settings.language).to_string(), move |_, _| {
            let choose = |code: &str| {
                let (store, code) = (store.clone(), code.to_string());
                move |_: &mut Window, cx: &mut App| {
                    let code = code.clone();
                    store.update(cx, |store, cx| {
                        store.set_voice(|settings| settings.language = code);
                        cx.notify();
                    })
                }
            };
            let menu = Menu::new().checked(chosen == "auto", "Auto", choose("auto")).separator();
            LANGUAGES.iter().fold(menu, |menu, (code, name)| menu.checked(chosen == *code, *name, choose(code)))
        })
        .button(outline);
        let leading = label("Language", Some("Auto hears which one you speak.".into()), None, Cut::Wraps, cx);
        let store = self.store.clone();
        let translate = Switch::new("voice-translate", settings.translate).on_change(move |on, _, cx| {
            store.update(cx, |store, cx| {
                store.set_voice(|settings| settings.translate = on);
                cx.notify();
            })
        });
        let translating = label(
            "Translate to English",
            Some("Writes what you say in English, with Whisper and the providers that can.".into()),
            None,
            Cut::Wraps,
            cx,
        );
        let rows = vec![
            row(vec![leading], vec![menu.into_any_element()]).into_any_element(),
            divider_on(Surface::Card, cx).into_any_element(),
            switch_row(vec![translating], translate).into_any_element(),
        ];
        group("voice-recognition", "Recognition", None, true, rows, cx)
    }

    fn dictionary(&self, cx: &mut Context<Self>) -> AnyElement {
        let store = self.store.read(cx);
        let left = store.voice.words_left(None);
        let words = store.voice.settings.words.clone();
        let saving = self.store.clone();
        let save = move |words: Vec<Word>, cx: &mut App| {
            saving.update(cx, |store, cx| {
                store.set_voice(|settings| settings.words = words);
                cx.notify();
            })
        };
        let mut caption = format!(
            "Words dictation gets wrong, spelled the way you want them. {WORD_EXAMPLE} Each project has its own in Settings → Projects."
        );
        if left == 0 {
            caption = format!("{caption} {FULL}");
        }
        let rows = word_rows("voice-word", &words, &self.personal, left, save, cx);
        group("voice-dictionary", "Dictionary", Some(&caption), true, rows, cx)
    }

    /// What is done with what was heard before it goes into the draft.
    fn cleanup(&self, cx: &mut Context<Self>) -> AnyElement {
        let settings = self.store.read(cx).voice.settings.clone();
        let cleanup_caption = match self.store.read(cx).can_clean_up_dictation() {
            true => {
                "Has the server’s text generation fix punctuation, numbers and what you corrected as you spoke. It gets the text and the draft around it, never the audio."
            }
            false => "No connected server can clean up right now, so what you say goes in as it was heard.",
        };
        let switch = |id: &'static str, on: bool, change: fn(&mut crate::store::voice::VoiceSettings, bool)| {
            let store = self.store.clone();
            Switch::new(id, on).on_change(move |on, _, cx| {
                store.update(cx, |store, cx| {
                    store.set_voice(|settings| change(settings, on));
                    cx.notify();
                })
            })
        };
        let mut rows = vec![
            switch_row(
                vec![label(
                    "Skip silence",
                    Some("A recording with no speech adds nothing.".into()),
                    None,
                    Cut::Wraps,
                    cx,
                )],
                switch("voice-skip-silence", settings.skip_silence, |settings, on| settings.skip_silence = on),
            )
            .into_any_element(),
            divider_on(Surface::Card, cx).into_any_element(),
            switch_row(
                vec![label(
                    "Remove fillers",
                    Some("Leaves out um, uh, hmm and the like.".into()),
                    None,
                    Cut::Wraps,
                    cx,
                )],
                switch("voice-remove-fillers", settings.remove_fillers, |settings, on| settings.remove_fillers = on),
            )
            .into_any_element(),
            divider_on(Surface::Card, cx).into_any_element(),
            switch_row(
                vec![label("Transcript cleanup", Some(cleanup_caption.into()), None, Cut::Wraps, cx)],
                switch("voice-cleanup", settings.cleanup, |settings, on| settings.cleanup = on),
            )
            .into_any_element(),
        ];
        if settings.cleanup {
            rows.push(divider_on(Surface::Card, cx).into_any_element());
            let field = InputField::new(&self.cue).size(ControlSize::Large).surface(Surface::Card).into_any_element();
            let leading = footed_label(
                "Correction cue",
                Some("Said before a correction, it drops what came before it.".into()),
                None,
                Cut::Wraps,
                Some(field),
                cx,
            );
            rows.push(row(vec![leading], vec![]).into_any_element());
        }
        group("voice-cleanup", "Cleanup", None, true, rows, cx)
    }

    /// The keys that dictate, and whether they toggle or are held.
    fn shortcut(&self, cx: &mut Context<Self>) -> AnyElement {
        let store = self.store.read(cx);
        let keys = store.shortcuts.label("dictation.toggle").unwrap_or_else(|| "None".into());
        let mode = store.voice.settings.shortcut_mode;
        let page = self.store.clone();
        let change = large("voice-shortcut-change", "Change").on_click(move |_, _, cx| {
            page.update(cx, |store, cx| {
                store.open_settings(SettingsSection::Keyboard, Some("shortcut-dictation.toggle".into()));
                cx.notify();
            })
        });
        let keys = Chip::new(keys).surface(Surface::Card).into_any_element();
        let leading = label(
            "Dictation shortcut",
            Some("Starts and stops dictation in the composer.".into()),
            None,
            Cut::Wraps,
            cx,
        );
        let description = match mode {
            ShortcutMode::Auto => "A tap starts and stops it; held, it records until you let go.",
            ShortcutMode::Hold => "It records while you hold the keys.",
            ShortcutMode::Toggle => "A press starts it, the next one stops it.",
        };
        let store = self.store.clone();
        let modes = Segmented::new(
            "voice-shortcut-mode",
            ShortcutMode::ALL.iter().map(|mode| SharedString::from(mode.label())).collect(),
            ShortcutMode::ALL.iter().position(|known| *known == mode).unwrap_or_default(),
        )
        .size(ControlSize::Large)
        .on_select(move |index, _, cx| {
            store.update(cx, |store, cx| {
                store.set_voice(|settings| settings.shortcut_mode = ShortcutMode::ALL[index]);
                cx.notify();
            })
        });
        let rows = vec![
            row(vec![leading], vec![keys, change.into_any_element()]).into_any_element(),
            divider_on(Surface::Card, cx).into_any_element(),
            row(vec![label("Mode", Some(description.into()), None, Cut::Wraps, cx)], vec![modes.into_any_element()])
                .into_any_element(),
        ];
        group("voice-shortcut", "Dictation Shortcut", None, true, rows, cx)
    }

    /// The kinds of microphone in the order they are used, and the tests.
    fn microphones(&self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let store = self.store.read(cx);
        let ranked = store.voice.settings.ranked_microphones();
        let connected = store.voice.microphones.clone();
        let mut rows = Vec::new();
        let count = ranked.len();
        for (place, kind) in ranked.iter().enumerate() {
            let Some((_, name)) = MICROPHONES.iter().find(|(known, _)| known == kind) else { continue };
            let here: Vec<&str> =
                connected.iter().filter(|(_, of)| *of == Some(kind.as_str())).map(|(name, _)| name.as_str()).collect();
            let description = if here.is_empty() { "None connected".to_string() } else { here.join(", ") };
            let (store, ranked, kind) = (self.store.clone(), ranked.clone(), kind.clone());
            let priority = more(("voice-microphone", place), "Priority", move |_, _| {
                (0..count).fold(Menu::new(), |menu, to| {
                    let (store, ranked, kind) = (store.clone(), ranked.clone(), kind.clone());
                    menu.checked(to == place, format!("Priority {}", to + 1), move |_, cx| {
                        let mut ranked = ranked.clone();
                        ranked.retain(|known| known != &kind);
                        ranked.insert(to.min(ranked.len()), kind.clone());
                        store.update(cx, |store, cx| {
                            store.set_voice(|settings| settings.microphones = ranked);
                            cx.notify();
                        })
                    })
                })
            });
            let title = format!("{}. {name}", place + 1);
            rows.push(
                row(vec![label(title, Some(description), None, Cut::Wraps, cx)], vec![priority.into_any_element()])
                    .into_any_element(),
            );
            rows.push(divider_on(Surface::Card, cx).into_any_element());
        }
        let c = colors(cx);
        let store = self.store.read(cx);
        let (mic_said, mic_title, levels) = match &store.voice.mic_test {
            Some(MicTest::Recording(recorder, started)) => (
                format!("Recording… {}s", 10u64.saturating_sub(started.elapsed().as_secs())),
                "Stop",
                Some(recorder.levels()),
            ),
            Some(MicTest::Playing { .. }) => ("Playing it back".to_string(), "Stop", None),
            None => ("Records 10 seconds on this computer and plays them back.".to_string(), "Test", None),
        };
        let page = self.store.clone();
        let test_mic = large("voice-test-microphone", mic_title).on_click(move |_, _, cx| {
            page.update(cx, |store, cx| {
                store.test_microphone(cx);
                cx.notify();
            })
        });
        let wave_part = levels.map(|levels| {
            div()
                .w(px(120.))
                .h(px(ControlSize::Large.height()))
                .flex()
                .child(wave(Wave::Recording(levels), c))
                .into_any_element()
        });
        let mut trailing: Vec<AnyElement> = wave_part.into_iter().collect();
        trailing.push(test_mic.into_any_element());
        rows.push(
            row(vec![label("Test microphone", Some(mic_said), None, Cut::Wraps, cx)], trailing).into_any_element(),
        );
        rows.push(divider_on(Surface::Card, cx).into_any_element());
        let (model_said, model_title, pending) = match &store.voice.model_test {
            Some(ModelTest::Recording(_, started)) => {
                (format!("Recording… {}s", 5u64.saturating_sub(started.elapsed().as_secs())), "Stop", false)
            }
            Some(ModelTest::Transcribing) => ("Writing it out".to_string(), "Test", true),
            Some(ModelTest::Heard(Ok(text))) if text.is_empty() => {
                ("It heard nothing.".to_string(), "Test Again", false)
            }
            Some(ModelTest::Heard(Ok(text))) => (format!("“{text}”"), "Test Again", false),
            Some(ModelTest::Heard(Err(error))) => (error.clone(), "Test Again", false),
            None => (
                "Records 5 seconds and shows what is written out, without the dictionary or the cleanup.".to_string(),
                "Test",
                false,
            ),
        };
        let page = self.store.clone();
        let test_model = large("voice-test-model", model_title)
            .pending(pending)
            .disabled(store.voice.target().is_none())
            .on_click(move |_, _, cx| {
                page.update(cx, |store, cx| {
                    store.test_voice_model(cx);
                    cx.notify();
                })
            });
        rows.push(
            row(vec![label("Test model", Some(model_said), None, Cut::Wraps, cx)], vec![test_model.into_any_element()])
                .into_any_element(),
        );
        let recording =
            store.voice.mic_test.is_some() || matches!(store.voice.model_test, Some(ModelTest::Recording(..)));
        if recording {
            window.request_animation_frame();
        }
        group("voice-microphones", "Microphones", Some("The first connected one is used."), true, rows, cx)
    }
}

impl Render for VoicePage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let mut groups = vec![self.target(cx)];
        groups.extend(self.models(cx));
        groups.extend(self.providers(cx));
        groups.push(self.recognition(cx));
        groups.push(self.dictionary(cx));
        groups.push(self.cleanup(cx));
        groups.push(self.shortcut(cx));
        groups.push(self.microphones(window, cx));
        div().flex().flex_col().gap(px(GROUP_GAP)).children(groups)
    }
}

/// The words of a dictionary, each with the way to take it out, and the fields that add one.
fn word_rows(
    id: &'static str,
    words: &[Word],
    fields: &WordFields,
    left: usize,
    save: impl Fn(Vec<Word>, &mut App) + Clone + 'static,
    cx: &App,
) -> Vec<AnyElement> {
    let mut rows = Vec::new();
    for (index, word) in words.iter().enumerate() {
        let description = (!word.aliases.is_empty()).then(|| format!("Heard as {}", word.aliases.join(", ")));
        let (all, save) = (words.to_vec(), save.clone());
        let remove = ActionButton::icon((id, index), "x", "Remove")
            .size(ControlSize::Large)
            .surface(Surface::Card)
            .on_click(move |_, _, cx| {
                let mut kept = all.clone();
                kept.remove(index);
                save(kept, cx);
            });
        rows.push(
            row(vec![label(word.term.clone(), description, None, Cut::Wraps, cx)], vec![remove.into_any_element()])
                .into_any_element(),
        );
        rows.push(divider_on(Surface::Card, cx).into_any_element());
    }
    let term_field = field(
        "Correct spelling",
        None,
        InputField::new(&fields.term).size(ControlSize::Large).surface(Surface::Card),
        cx,
    );
    let aliases_field =
        field("Heard as", None, InputField::new(&fields.aliases).size(ControlSize::Large).surface(Surface::Card), cx);
    let (all, term, aliases) = (words.to_vec(), fields.term.clone(), fields.aliases.clone());
    let add = large((id, usize::MAX), "Add").disabled(left == 0).on_click(move |_, window, cx| {
        let fields = WordFields { term: term.clone(), aliases: aliases.clone() };
        let Some(word) = fields.take(window, cx) else { return };
        let mut words = all.clone();
        words.retain(|known| !known.term.eq_ignore_ascii_case(&word.term));
        words.push(word);
        save(words, cx);
    });
    let fields_row = div()
        .flex_1()
        .flex()
        .items_end()
        .gap(px(8.))
        .py(px(10.))
        .child(term_field.w(px(200.)))
        .child(aliases_field.flex_1().min_w_0())
        .child(add);
    rows.push(row(vec![fields_row.into_any_element()], vec![]).into_any_element());
    rows
}

/// A project's dictionary, from its menu in Settings → Projects.
pub struct ProjectWordsSheet {
    store: Entity<Store>,
    page: WeakEntity<SettingsPage>,
    project: Project,
    fields: WordFields,
    /// It has closed and fades out.
    pub leaving: bool,
    _subscription: Subscription,
}

impl ProjectWordsSheet {
    pub fn new(
        store: Entity<Store>,
        page: WeakEntity<SettingsPage>,
        project: Project,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        store.update(cx, |store, _| store.fetch_project_words(&project.server_id, &project.id));
        let subscription = cx.observe(&store, |_, _, cx| cx.notify());
        Self { store, page, project, fields: WordFields::new(window, cx), leaving: false, _subscription: subscription }
    }

    fn close(&self, cx: &mut App) {
        let _ = self.page.update(cx, |page, cx| page.close_project_words(cx));
    }
}

impl Render for ProjectWordsSheet {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let c = colors(cx);
        let key = (self.project.server_id.clone(), self.project.id.clone());
        let voice = &self.store.read(cx).voice;
        let words = voice.project_words.get(&key).cloned().unwrap_or_default();
        let left = voice.words_left(Some(&key));
        let saving = self.store.clone();
        let save = move |words: Vec<Word>, cx: &mut App| {
            saving.update(cx, |store, cx| {
                store.set_project_words(&key.0, &key.1, words);
                cx.notify();
            })
        };
        let mut caption = format!(
            "Used in this project’s threads, with yours. Where both have a word, this one wins. {WORD_EXAMPLE}"
        );
        if left == 0 {
            caption = format!("{caption} {FULL}");
        }
        let rows = word_rows("project-word", &words, &self.fields, left, save, cx);
        let content = div()
            .p(px(20.))
            .flex()
            .flex_col()
            .gap(px(10.))
            .text_color(c.foreground)
            .child(
                div()
                    .text_size(TextSize::Lg)
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(format!("Dictation Dictionary for {}", self.project.name)),
            )
            .child(div().text_size(TextSize::Xxs).text_color(c.muted_foreground).child(caption))
            .child(card_default(div().flex().flex_col(), cx).children(rows))
            .child(
                div().flex().justify_end().child(
                    ActionButton::new("project-words-done", "Done")
                        .primary()
                        .on_click(cx.listener(|this, _, _, cx| this.close(cx))),
                ),
            );
        let close = cx.entity().downgrade();
        modal("project-words", div().id("project-words-scroll").overflow_y_scroll().child(content), move |_, cx| {
            close.update(cx, |this, cx| this.close(cx)).ok();
        })
        .width(560.)
        .leaving(self.leaving)
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use super::{Provider, offers};

    fn provider(id: &str, configured: bool) -> Provider {
        Provider { id: id.into(), configured, ..Default::default() }
    }

    #[test]
    fn offers_each_provider_once_in_the_account_order_of_servers() {
        let order = ["vibe", "ymacb", "studio"].map(String::from);
        let providers = HashMap::from([
            ("studio".to_string(), vec![provider("grok", false)]),
            ("vibe".to_string(), vec![provider("openai", true), provider("elevenlabs", false)]),
            ("ymacb".to_string(), vec![provider("elevenlabs", true), provider("openai", false)]),
            ("gone".to_string(), vec![provider("openrouter", true)]),
        ]);
        let offers: Vec<(String, Vec<String>)> = offers(&order, &providers)
            .into_iter()
            .map(|offer| (offer.id, offer.servers.into_iter().map(|(server, _)| server).collect()))
            .collect();
        let expected =
            [("openai", vec!["vibe", "ymacb"]), ("elevenlabs", vec!["vibe", "ymacb"]), ("grok", vec!["studio"])];
        let expected: Vec<(String, Vec<String>)> = expected
            .into_iter()
            .map(|(id, servers)| (id.to_string(), servers.into_iter().map(String::from).collect()))
            .collect();
        assert_eq!(offers, expected);
    }
}
