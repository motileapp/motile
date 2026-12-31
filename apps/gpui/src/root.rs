//! The window's content: nothing until the core has said what it remembers, then signing in,
//! connecting a first server, or the sidebar and the thread. Modals lie over it.

use gpui_kit::prelude::*;
use gpui_kit::*;

use crate::main_view::MainView;
use crate::onboarding::{ConnectServer, SignIn};
use crate::settings::GatewayUpdateSheet;
use crate::settings::sign_in_again::SignInAgainSheet;
use crate::sidebar::UpdateByHandSheet;
use crate::store::Store;
use crate::theme::{self, Appearance, TextSize, colors};
use crate::ui::modal::{Answer, Confirmation, confirmation, error_alert, modal};

pub struct Root {
    store: Entity<Store>,
    sign_in: Option<Entity<SignIn>>,
    /// The page for connecting a first server, or the sheet for adding another.
    connect: Option<Entity<ConnectServer>>,
    main: Option<Entity<MainView>>,
    viewer: Option<Entity<crate::media::viewer::MediaViewer>>,
    /// The server's screen over the whole window, while it is.
    full_screen: Option<Entity<crate::screen::picture::ScreenPicture>>,
    panel: Option<Entity<crate::command_panel::CommandPanel>>,
    settings: Option<Entity<crate::settings::SettingsRoute>>,
    snooze_date: Option<Entity<crate::snooze::SnoozeDateSheet>>,
    sign_in_again: Option<Entity<SignInAgainSheet>>,
    appearance: Appearance,
    /// The window is visible: the core has said what it remembers, or something went wrong.
    revealed: bool,
    /// A press in the top bar of a page without one of its own, which moves the window once it
    /// drags.
    moving: std::rc::Rc<std::cell::Cell<bool>>,
    _subscriptions: Vec<Subscription>,
}

impl Root {
    pub fn new(store: Entity<Store>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        crate::transcript::warm_up(window);
        let handle = window.window_handle();
        let subscriptions = vec![
            cx.observe_in(&store, window, |this, _, window, cx| {
                this.follow_store(window, cx);
                crate::windows::save(cx);
                cx.notify();
            }),
            cx.observe_window_appearance(window, |this, window, cx| this.apply_appearance(window, cx)),
            cx.observe_window_activation(window, |this, window, cx| {
                let active = window.is_window_active();
                this.store.update(cx, |store, cx| store.set_app_active(active, cx));
                if active {
                    crate::app_menu::follow_active(cx);
                    crate::windows::activated(window.window_handle(), cx);
                }
            }),
            cx.observe_window_bounds(window, |this, window, cx| {
                let full_screen = window.is_fullscreen();
                this.store.update(cx, |store, cx| {
                    crate::app_window::save_frame(&mut store.prefs, window);
                    if store.full_screen != full_screen {
                        store.full_screen = full_screen;
                        cx.notify();
                    }
                });
                crate::windows::moved(window.window_handle(), window.window_bounds().get_bounds(), cx);
            }),
        ];
        let mut root = Self {
            store,
            sign_in: None,
            connect: None,
            main: None,
            viewer: None,
            full_screen: None,
            panel: None,
            settings: None,
            snooze_date: None,
            sign_in_again: None,
            appearance: Appearance::System,
            revealed: false,
            moving: Default::default(),
            _subscriptions: subscriptions,
        };
        cx.on_release(move |root, cx| {
            root.store.update(cx, |store, cx| store.leave_window(cx));
            crate::windows::closed(handle, &root.store, cx);
        })
        .detach();
        root.apply_appearance(window, cx);
        crate::app_window::hide(window, colors(cx).background);
        window.activate_window();
        root.follow_store(window, cx);
        root
    }

    pub fn apply_appearance(&mut self, window: &mut Window, cx: &mut App) {
        let appearance = self.store.read(cx).prefs.get::<Appearance>("appearance").unwrap_or_default();
        self.appearance = appearance;
        theme::set_app_appearance(appearance);
        let dark = match appearance {
            Appearance::System => theme::appearance_is_dark(window.appearance()),
            Appearance::Light => false,
            Appearance::Dark => true,
        };
        theme::apply(dark, window, cx);
        crate::app_window::set_background(window, colors(cx).background);
        crate::app_window::set_title_bar_dark(window, dark);
    }

    /// Makes the views the store's state calls for, and lets go of the ones it no longer does.
    fn follow_store(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let store = self.store.read(cx);
        if !self.revealed && (store.ready || store.error_message.is_some()) {
            self.revealed = true;
            crate::app_window::reveal(window);
        }
        let signed_in = store.ready && store.account.signed_in;
        let wants_sign_in = store.ready && !store.account.signed_in;
        let first_server = signed_in && store.servers.is_empty();
        let wants_connect = first_server || (signed_in && store.shows_add_server);
        if wants_sign_in && self.sign_in.is_none() {
            let store = self.store.clone();
            self.sign_in = Some(cx.new(|cx| SignIn::new(store, cx)));
        } else if !wants_sign_in {
            self.sign_in = None;
        }
        if self.store.read(cx).prefs.get::<Appearance>("appearance").unwrap_or_default() != self.appearance {
            self.apply_appearance(window, cx);
        }
        // A page asked for while the panel is open starts it again there.
        let page = self.store.read(cx).panel.clone().map(|page| (page, self.store.read(cx).panel_opened));
        let shown = self.panel.as_ref().map(|panel| (panel.read(cx).start.clone(), panel.read(cx).opened));
        if page != shown {
            let store = self.store.clone();
            if page.is_some() {
                crate::ui::overlay_opened(cx);
            }
            self.panel =
                page.map(|(page, _)| cx.new(|cx| crate::command_panel::CommandPanel::new(store, page, window, cx)));
        }
        let wants_settings = self.store.read(cx).settings.section.is_some();
        if wants_settings && self.settings.is_none() {
            let store = self.store.clone();
            self.settings = Some(cx.new(|cx| crate::settings::SettingsRoute::new(store, window, cx)));
        } else if !wants_settings {
            self.settings = None;
        }
        let snooze = self.store.read(cx).snooze_date.clone();
        match snooze {
            Some(snooze) if self.snooze_date.is_none() => {
                let store = self.store.clone();
                self.snooze_date = Some(cx.new(|cx| crate::snooze::SnoozeDateSheet::new(store, snooze, window, cx)));
            }
            Some(_) => {}
            None => self.snooze_date = None,
        }
        let request = self.store.read(cx).signing_in_thread.clone();
        let shown = self.sign_in_again.as_ref().map(|sheet| sheet.read(cx).request.clone());
        if request != shown {
            let store = self.store.clone();
            self.sign_in_again = request.map(|request| cx.new(|cx| SignInAgainSheet::new(store, request, window, cx)));
        }
        let wants_viewer = self.store.read(cx).viewing.is_some();
        crate::ui::popover_shown("viewer", wants_viewer, cx);
        if wants_viewer && self.viewer.is_none() {
            let store = self.store.clone();
            self.viewer = Some(cx.new(|cx| crate::media::viewer::MediaViewer::new(store, window, cx)));
        } else if !wants_viewer {
            self.viewer = None;
        }
        let full_screen = self.store.read(cx).screens.full_screen.clone();
        let shown = self.full_screen.as_ref().map(|picture| picture.read(cx).server_id().to_string());
        if full_screen != shown {
            // The tab's picture gives back the keyboard, which Esc then leaves with.
            window.blur(cx);
            let store = self.store.clone();
            self.full_screen = full_screen.map(|server_id| {
                cx.new(|cx| {
                    crate::screen::picture::ScreenPicture::new(
                        store,
                        server_id,
                        crate::store::screen::ScreenPlace::FullScreen,
                        window,
                        cx,
                    )
                })
            });
        }
        let store = self.store.read(cx);
        let signed_in = store.ready && store.account.signed_in;
        let first_server = signed_in && store.servers.is_empty();
        let wants_main = signed_in && !first_server;
        if wants_main && self.main.is_none() {
            let store = self.store.clone();
            self.main = Some(cx.new(|cx| MainView::new(store, window, cx)));
        } else if !wants_main {
            self.main = None;
        }
        let shown_first = self.connect.as_ref().map(|connect| connect.read(cx).is_first());
        if wants_connect && shown_first != Some(first_server) {
            let store = self.store.clone();
            self.connect = Some(cx.new(|cx| ConnectServer::new(store, first_server, window, cx)));
            self.store.update(cx, |store, _| store.prepare_to_add_server());
        } else if !wants_connect && self.connect.take().is_some() {
            self.store.update(cx, |store, _| store.stop_adding_server());
        }
    }
}

/// How long the command panel's scrim takes to come and to go.
const PANEL_SCRIM: std::time::Duration = std::time::Duration::from_millis(200);

impl Render for Root {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let c = colors(cx);
        let store = self.store.read(cx);
        let ready = store.ready;
        let first_server = store.account.signed_in && store.servers.is_empty();
        let error = store.error_message.clone();
        let stopping = store.stopping.clone();
        let clearing_goal = store.clearing_goal.clone();
        let moving = store.moving.clone();
        let ui_confirm = store.ui_confirm.clone();
        let closing_terminal = store.terminals.closing.clone();
        let asked_reset = store.usage.asked_reset.clone();
        let thread_card = crate::transcript::thread_links::card(store, window, cx);
        let mention_card = crate::transcript::mention_cards::card(&self.store, window, cx);
        let updating_by_hand = store.updating_by_hand.clone();
        let explaining_gateway_update = store.gateway.explaining_update.clone();
        let error = crate::ui::modal::presented("error", error, window, cx);
        let stopping = crate::ui::modal::presented("stop", stopping, window, cx);
        let clearing_goal = crate::ui::modal::presented("clear-goal", clearing_goal, window, cx);
        let moving = crate::ui::modal::presented("move-thread", moving, window, cx);
        let ui_confirm = crate::ui::modal::presented("ui-confirm", ui_confirm, window, cx);
        let closing_terminal = crate::ui::modal::presented("close-terminal", closing_terminal, window, cx);
        let asked_reset = crate::ui::modal::presented("use-reset", asked_reset, window, cx);
        let adding_server = self.connect.clone().filter(|_| !first_server);
        let adding_server = crate::ui::modal::presented("add-server", adding_server, window, cx);
        let snooze_date = crate::ui::modal::presented("snooze-date", self.snooze_date.clone(), window, cx);
        let sign_in_again = crate::ui::modal::presented("sign-in-again", self.sign_in_again.clone(), window, cx);
        let adding_provider = crate::ui::modal::present_sheet(
            "add-provider",
            self.sign_in_again.as_ref().and_then(|sheet| sheet.read(cx).adding(cx)),
            |sheet, leaving| sheet.leaving = leaving,
            window,
            cx,
        );
        let updating_by_hand = crate::ui::modal::presented("update-by-hand", updating_by_hand, window, cx);
        let explaining_gateway_update =
            crate::ui::modal::presented("gateway-update", explaining_gateway_update, window, cx);
        // One scrim for every page of the command panel, which fades as it opens and closes.
        let panel_scrim = crate::ui::motion::eased_on(
            "command-panel-scrim",
            0.,
            if self.panel.is_some() { 1. } else { 0. },
            PANEL_SCRIM,
            crate::ui::motion::ease_in_out,
            window,
            cx,
        );
        let page: AnyElement = if !ready {
            div().into_any_element()
        } else if let Some(sign_in) = &self.sign_in {
            sign_in.clone().into_any_element()
        } else if let (true, Some(connect)) = (first_server, &self.connect) {
            connect.clone().into_any_element()
        } else if let Some(main) = &self.main {
            main.clone().into_any_element()
        } else {
            div().into_any_element()
        };
        let own_top_bar = self.main.is_some() && self.sign_in.is_none() && !first_server;
        let store_handle = self.store.clone();
        let held = self.store.clone();
        div()
            .size_full()
            .relative()
            .track_focus(&crate::ui::rich_text::selection_focus(cx))
            // Before any row says a press fell in it.
            .capture_any_mouse_down(|event, _, cx| {
                if event.button == MouseButton::Left {
                    crate::ui::rich_text::press_row(None, cx);
                }
            })
            .bg(c.background)
            .text_color(c.foreground)
            .font_family(theme::UI_FONT)
            .text_size(TextSize::Sm)
            .line_height(relative(theme::LINE_HEIGHT))
            // First, so that no press, move or scroll is stopped before it counts as the user's.
            .child(canvas(|_, _, _| {}, |_, _, window, _| watch_input(window)).absolute().size_0())
            .when(!own_top_bar, |root| {
                root.child(crate::ui::window_drag_strip("page-top-bar", theme::TOP_BAR, &self.moving))
            })
            .child(page)
            .children(self.settings.clone())
            .children(crate::window_frame::buttons(window, cx))
            .when_some(adding_server, |root, (connect, leaving)| {
                let store = self.store.clone();
                root.child(
                    modal("add-server", connect, move |_, cx| {
                        store.update(cx, |store, cx| {
                            store.shows_add_server = false;
                            cx.notify();
                        })
                    })
                    .width(620.)
                    .leaving(leaving),
                )
            })
            .when_some(snooze_date, |root, (sheet, leaving)| {
                let (store, submit) = (self.store.clone(), sheet.downgrade());
                root.child(
                    modal("snooze-date", sheet, move |_, cx| {
                        store.update(cx, |store, cx| {
                            store.snooze_date = None;
                            cx.notify();
                        })
                    })
                    .width(400.)
                    .leaving(leaving)
                    .on_return(move |_, cx| {
                        let _ = submit.update(cx, |sheet, cx| sheet.submit(cx));
                    }),
                )
            })
            .when_some(sign_in_again, |root, (sheet, leaving)| {
                let (store, submit) = (self.store.clone(), sheet.downgrade());
                root.child(
                    modal("sign-in-again", sheet, move |_, cx| {
                        store.update(cx, |store, cx| {
                            store.signing_in_thread = None;
                            cx.notify();
                        })
                    })
                    .width(460.)
                    .leaving(leaving)
                    .on_return(move |window, cx| {
                        let _ = submit.update(cx, |sheet, cx| sheet.press_return(window, cx));
                    }),
                )
            })
            .children(adding_provider)
            .when_some(updating_by_hand, |root, (request, leaving)| {
                let (closes, returns) = (self.store.clone(), self.store.clone());
                root.child(
                    modal("update-by-hand", UpdateByHandSheet::new(self.store.clone(), request), move |_, cx| {
                        UpdateByHandSheet::close(&closes, cx)
                    })
                    .width(460.)
                    .leaving(leaving)
                    .on_return(move |_, cx| UpdateByHandSheet::close(&returns, cx)),
                )
            })
            .when_some(explaining_gateway_update, |root, (latest, leaving)| {
                let (closes, returns) = (self.store.clone(), self.store.clone());
                let sheet = GatewayUpdateSheet::new(self.store.clone(), latest);
                root.child(
                    modal(
                        "gateway-update",
                        div().id("gateway-update-scroll").overflow_y_scroll().child(sheet),
                        move |_, cx| GatewayUpdateSheet::close(&closes, cx),
                    )
                    .width(540.)
                    .leaving(leaving)
                    .on_return(move |_, cx| GatewayUpdateSheet::close(&returns, cx)),
                )
            })
            .when(panel_scrim > 0., |root| {
                let size = crate::window_frame::content_size(window);
                let scrim = div().w(size.width).h(size.height).bg(c.scrim).opacity(panel_scrim);
                let origin = crate::window_frame::content_origin(window);
                root.child(deferred(anchored().position(origin).child(scrim)).with_priority(1))
            })
            .children(thread_card)
            .children(mention_card)
            .children(self.panel.clone())
            .children(self.viewer.clone())
            .children(crate::transcript::openui::full_screen_page(&self.moving, window, cx))
            .children(
                self.full_screen
                    .as_ref()
                    .map(|picture| crate::screen::full_screen::cover(picture, &self.store, &self.moving, window, cx)),
            )
            .children(crate::ui::menu::layer(window, cx))
            .when_some(error, |root, (error, leaving)| {
                let (title, message) = error_alert(&error);
                let shown = Confirmation::new(title).message(message).dismissal("OK");
                root.child(
                    confirmation(
                        "error",
                        shown,
                        move |_, cx| {
                            store_handle.update(cx, |store, cx| {
                                store.error_message = None;
                                cx.notify();
                            })
                        },
                        cx,
                    )
                    .leaving(leaving),
                )
            })
            .when_some(stopping, |root, (stopping, leaving)| {
                let (stops, closes) = (self.store.clone(), self.store.clone());
                let shown = Confirmation::new(stopping.question)
                    .message("What they did so far stays in their threads.")
                    .answer(
                        Answer::new("Stop", move |_, cx| {
                            stops.update(cx, |store, _| store.stop_now(&stopping.thread_id));
                        })
                        .danger(),
                    );
                let close = move |_: &mut Window, cx: &mut App| {
                    closes.update(cx, |store, cx| {
                        store.stopping = None;
                        cx.notify();
                    })
                };
                root.child(confirmation("stop", shown, close, cx).leaving(leaving))
            })
            .when_some(clearing_goal, |root, (clearing, leaving)| {
                let (clears, closes) = (self.store.clone(), self.store.clone());
                let shown = Confirmation::new("Clear the Goal?").message(clearing.consequence).answer(
                    Answer::new("Clear", move |_, cx| {
                        clears.update(cx, |store, cx| {
                            store.clear_goal_now(&clearing.thread_id);
                            cx.notify();
                        })
                    })
                    .danger(),
                );
                let close = move |_: &mut Window, cx: &mut App| {
                    closes.update(cx, |store, cx| {
                        store.clearing_goal = None;
                        cx.notify();
                    })
                };
                root.child(confirmation("clear-goal", shown, close, cx).leaving(leaving))
            })
            .when_some(moving, |root, (moving, leaving)| {
                let (moves, closes) = (self.store.clone(), self.store.clone());
                let shown = Confirmation::new(moving.question()).message(moving.message()).answer(Answer::new(
                    moving.answer(),
                    move |_, cx| {
                        moves.update(cx, |store, cx| {
                            store.move_to_server(moving.clone());
                            cx.notify();
                        })
                    },
                ));
                let close = move |_: &mut Window, cx: &mut App| {
                    closes.update(cx, |store, cx| {
                        store.moving = None;
                        cx.notify();
                    })
                };
                root.child(confirmation("move-thread", shown, close, cx).leaving(leaving))
            })
            .when_some(closing_terminal, |root, (closing, leaving)| {
                let (closes, cancels) = (self.store.clone(), self.store.clone());
                let shown = Confirmation::new("Close the Terminal?")
                    .message(format!("“{}” is still running in it.", closing.program))
                    .answer(
                        Answer::new("Close", move |_, cx| {
                            closes.update(cx, |store, cx| {
                                store.close_terminal_now();
                                cx.notify();
                            })
                        })
                        .danger(),
                    );
                let close = move |_: &mut Window, cx: &mut App| {
                    cancels.update(cx, |store, cx| {
                        store.terminals.closing = None;
                        cx.notify();
                    })
                };
                root.child(confirmation("close-terminal", shown, close, cx).leaving(leaving))
            })
            .when_some(ui_confirm, |root, (asked, leaving)| {
                let (allows, refuses) = (self.store.clone(), self.store.clone());
                let shown = Confirmation::new("Run This Command?")
                    .message(asked.command)
                    .dismissal("Don't Run")
                    .answer(Answer::new("Run", move |_, cx| {
                        allows.update(cx, |store, cx| {
                            store.answer_ui_confirm(true);
                            cx.notify();
                        })
                    }));
                let close = move |_: &mut Window, cx: &mut App| {
                    refuses.update(cx, |store, cx| {
                        store.answer_ui_confirm(false);
                        cx.notify();
                    })
                };
                root.child(confirmation("ui-confirm", shown, close, cx).leaving(leaving))
            })
            .when_some(asked_reset, |root, (asked, leaving)| {
                let (uses, closes) = (self.store.clone(), self.store.clone());
                let shown = Confirmation::new(asked.option.question.clone())
                    .message(asked.option.consequence.clone())
                    .answer(Answer::new("Use Reset", move |_, cx| {
                        uses.update(cx, |store, cx| {
                            store.use_limit_reset(&asked.resets, &asked.option.id, asked.used);
                            cx.notify();
                        })
                    }));
                let close = move |_: &mut Window, cx: &mut App| {
                    closes.update(cx, |store, cx| {
                        store.usage.asked_reset = None;
                        cx.notify();
                    })
                };
                root.child(confirmation("use-reset", shown, close, cx).leaving(leaving))
            })
            .child(crate::ui::modal::Scrim)
            .child(
                canvas(
                    |_, window, cx| {
                        crate::ui::modal::end_frame(window, cx);
                        crate::keyboard::end_frame(cx);
                    },
                    // Every press and release, wherever it lands, for the tooltips and the selection.
                    move |_, _, window, _| {
                        window.on_mouse_event(|_: &MouseDownEvent, phase, _, cx| {
                            if phase == DispatchPhase::Capture {
                                crate::ui::mouse_pressed(cx);
                            }
                        });
                        crate::ui::rich_text::watch_releases(window);
                        crate::keyboard::watch_modifiers_in(&held, window);
                    },
                )
                .absolute()
                .size_0(),
            )
    }
}

/// Every press, move and scroll in the window, for the user's time.
fn watch_input(window: &mut Window) {
    window.on_mouse_event(|_: &MouseDownEvent, phase, _, _| {
        if phase == DispatchPhase::Capture {
            crate::store::engaged::touched();
        }
    });
    window.on_mouse_event(|_: &MouseMoveEvent, phase, _, _| {
        if phase == DispatchPhase::Capture {
            crate::store::engaged::moved();
        }
    });
    window.on_mouse_event(|_: &ScrollWheelEvent, phase, _, _| {
        if phase == DispatchPhase::Capture {
            crate::store::engaged::touched();
        }
    });
}
