//! Motile, the command center for coding agents, drawn with GPUI.
// Without a console window on Windows, but while debugging.
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod app_menu;
mod app_window;
mod assets;
mod bot;
mod bridge;
mod command_panel;
mod composer;
mod dev_drive;
mod dictation;
mod fonts;
mod format;
mod git;
#[cfg(not(target_os = "macos"))]
mod instance;
mod keyboard;
mod lifecycle;
mod main_view;
mod media;
mod models;
mod notifier;
mod onboarding;
mod panel;
mod prefs;
mod root;
mod screen;
mod settings;
mod sidebar;
mod sign_in;
mod snooze;
mod store;
mod theme;
mod thread;
mod tokens;
mod transcript;
mod ui;
mod updater;
mod usage;
mod window_frame;
mod windows;

use futures::StreamExt;
use gpui_kit::prelude::*;
use gpui_kit::*;

use crate::store::Store;

fn main() {
    #[cfg(target_os = "linux")]
    if std::env::args().skip(1).any(|arg| arg == instance::REGISTER) {
        instance::register_scheme();
        return;
    }
    #[cfg(not(target_os = "macos"))]
    if !updater::relaunched() && instance::hand_over(&instance::opened_urls()) {
        return;
    }
    motile_core::log::init(&store::data_dir());
    updater::remove_replaced();
    let app = gpui_kit::application().with_assets(assets::Assets);
    let (url_sender, mut opened_urls) = futures::channel::mpsc::unbounded::<Vec<String>>();
    #[cfg(not(target_os = "macos"))]
    {
        instance::listen(url_sender.clone());
        let opened = instance::opened_urls();
        if !opened.is_empty() {
            let _ = url_sender.unbounded_send(opened);
        }
        if option_env!("MOTILE_PACKAGED").is_none() {
            std::thread::spawn(instance::register_scheme);
        }
    }
    app.on_open_urls(move |urls| {
        let _ = url_sender.unbounded_send(urls);
    });
    app.run(move |cx| {
        gpui_kit::init(cx);
        // Windows shows a toast only of an app it knows by its AppUserModelID.
        cx.set_app_identity(notifier::APP_ID, "Motile");
        cx.set_quit_mode(QuitMode::LastWindowClosed);
        let fonts = assets::FONTS.iter().map(|bytes| std::borrow::Cow::Borrowed(*bytes)).collect();
        if let Err(error) = cx.text_system().add_fonts(fonts) {
            tracing::error!("the fonts couldn't be loaded: {error:#}");
        }
        fonts::load();
        panel::code_view::bind_keys(cx);

        let store = cx.new(|cx| {
            let mut store = Store::new(cx);
            store.start(cx);
            store
        });
        windows::set_primary(&store, cx);
        app_menu::install(&store, cx);
        keyboard::install(cx);
        dev_drive::start(&store, cx);
        lifecycle::start(&store, cx);
        // The browser sends a sign-in back to `motile://auth`, Linear's to `motile://linear` and
        // Ricrac's to `motile://ricrac`, which the system hands to the app. A launch with nothing
        // to hand over opens a window or brings one forward.
        let signing_in = store.downgrade();
        cx.spawn(async move |cx| {
            while let Some(urls) = opened_urls.next().await {
                if urls.is_empty() {
                    cx.update(windows::launched_again);
                    continue;
                }
                cx.update(app_window::bring_forward);
                for url in urls {
                    if crate::transcript::thread_links::is_link(&url) {
                        cx.update(|cx| {
                            let Some(store) = windows::front_store(cx) else { return };
                            store.update(cx, |store, cx| {
                                store.open_link(&url, cx);
                                cx.notify();
                            });
                        });
                        continue;
                    }
                    if sign_in::deliver(&url) || !url.starts_with(motile_protocol::APP_REDIRECT) {
                        continue;
                    }
                    let _ = signing_in.update(cx, |store, cx| {
                        store.complete_sign_in(url);
                        cx.notify();
                    });
                }
            }
        })
        .detach();
        windows::open(store.clone(), None, cx);
        cx.on_app_quit(move |cx| {
            store.update(cx, |store, _| {
                store.save_deletion_offer();
                store.prefs.write_now();
            });
            store.read(cx).stop();
            async {}
        })
        .detach();
        cx.activate(true);
    });
}
