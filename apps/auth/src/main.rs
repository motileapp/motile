mod api;
mod config;
mod db;
#[cfg(test)]
mod e2e;
mod error;
mod google;
mod limits;
mod pages;
mod push;
mod sign_in;

use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

use axum::Router;
use axum::http::HeaderValue;
use axum::http::header::{REFERRER_POLICY, X_CONTENT_TYPE_OPTIONS, X_FRAME_OPTIONS};
use axum::routing::{delete, get, post, put};
use sqlx::postgres::PgPoolOptions;
use tower_http::set_header::SetResponseHeaderLayer;
use tower_http::trace::TraceLayer;

use crate::config::Config;

pub struct Inner {
    pub config: Config,
    pub db: sqlx::PgPool,
    pub http: reqwest::Client,
    pub enroll_failures: limits::EnrollFailures,
    pub push: push::Pusher,
}

pub type AppState = Arc<Inner>;

fn router(state: AppState) -> Router {
    let header = |name, value| SetResponseHeaderLayer::if_not_present(name, HeaderValue::from_static(value));
    Router::new()
        .route("/healthz", get(|| async { "ok" }))
        .route("/fonts/dm-sans.woff2", get(pages::font))
        .route("/auth/start", get(sign_in::start))
        .route("/auth/google/callback", get(sign_in::google_callback))
        .route(pages::DONE, get(pages::done))
        .route("/mcp/callback", get(sign_in::mcp_callback))
        .route("/api/auth/exchange", post(api::exchange))
        .route("/api/sessions", post(api::create_session))
        .route("/api/sessions/current", delete(api::end_session))
        .route("/api/dev/login", post(api::dev_login))
        .route("/api/me", get(api::me))
        .route("/api/enroll-tokens", post(api::create_enroll_token))
        .route("/api/enroll", post(api::enroll))
        .route("/api/devices/{public_key}", delete(api::remove_device))
        .route("/api/devices/self/name", put(api::set_own_name))
        .route("/api/servers/{public_key}", delete(api::delete_server_completely).put(api::set_server))
        .route("/api/servers/{public_key}/icon", put(api::set_server_icon))
        .route("/api/relay", put(api::set_relay))
        .route("/api/server-links", put(api::set_server_links))
        .route("/api/push", put(api::set_push).delete(api::remove_push))
        .route("/api/push/targets", get(api::push_targets))
        .route("/api/push/alerts", post(api::push_alerts))
        .route("/api/push/work", post(api::push_work))
        .fallback(pages::not_found)
        .layer(header(X_CONTENT_TYPE_OPTIONS, "nosniff"))
        .layer(header(X_FRAME_OPTIONS, "DENY"))
        .layer(header(REFERRER_POLICY, "no-referrer"))
        .layer(TraceLayer::new_for_http())
        .with_state(state)
}

async fn shutdown_signal() {
    let ctrl_c = async { tokio::signal::ctrl_c().await.expect("ctrl-c handler") };
    let mut term = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()).expect("SIGTERM handler");
    tokio::select! {
        _ = ctrl_c => {},
        _ = term.recv() => {},
    }
}

#[tokio::main]
async fn main() {
    tracing_subscriber::fmt()
        .with_env_filter(tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| "info".into()))
        .init();

    motile_protocol::tls::install();
    let config = Config::from_env().unwrap_or_else(|err| {
        eprintln!("config error: {err}");
        std::process::exit(1);
    });
    if config.dev_login {
        tracing::warn!("DEV_LOGIN is on: anyone can sign in as anyone. Never set it in production.");
    }
    let db = PgPoolOptions::new().max_connections(10).connect(&config.database_url).await.expect("connect to Postgres");
    sqlx::migrate!().run(&db).await.expect("run migrations");
    let http = reqwest::Client::builder().timeout(Duration::from_secs(15)).build().expect("HTTP client");
    let push = push::Pusher::new(&config.push);
    let state = Arc::new(Inner { config, db, http, enroll_failures: Default::default(), push });

    let cleanup_state = state.clone();
    tokio::spawn(async move {
        let mut interval = tokio::time::interval(Duration::from_secs(60));
        loop {
            interval.tick().await;
            if let Err(err) = db::cleanup(&cleanup_state.db).await {
                tracing::warn!("cleanup failed: {err}");
            }
        }
    });

    let address = format!("0.0.0.0:{}", state.config.port);
    let listener = tokio::net::TcpListener::bind(&address).await.expect("bind port");
    tracing::info!("Motile auth listening on {address} as {}", state.config.public_url);
    let service = router(state).into_make_service_with_connect_info::<SocketAddr>();
    axum::serve(listener, service).with_graceful_shutdown(shutdown_signal()).await.expect("server");
}
