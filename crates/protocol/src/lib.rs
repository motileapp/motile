//! What the clients, the server and the auth server agree on: the messages on an iroh stream,
//! the auth server's JSON, and how a device proves who it is.

pub mod activity;
pub mod alerts;
pub mod ask;
pub mod attachment_marks;
pub mod auth_api;
#[cfg(feature = "auth-client")]
pub mod auth_client;
pub mod bot_mentions;
pub mod file_links;
pub mod frame;
pub mod gateway_wire;
pub mod highlights;
pub mod identity;
pub mod labels;
pub mod link;
pub mod media;
pub mod model_mentions;
pub mod models;
pub mod paths;
pub mod quotes;
pub mod relay;
pub mod resets;
pub mod screen;
pub mod search;
pub mod select;
pub mod server_groups;
pub mod server_mentions;
pub mod skills;
pub mod terminal;
pub mod thread_links;
#[cfg(feature = "auth-client")]
pub mod tls;
pub mod voice;
pub mod wire;

pub const ALPN: &[u8] = b"motile/1";
/// `ALPN` where the server compresses the longer messages it sends (`frame::write_frame_packed`)
/// and says a streamed block is whole with `TextDone` instead of sending it again.
pub const PACKED_ALPN: &[u8] = b"motile/2";
/// What servers and clients speak to the account's gateway.
pub const GATEWAY_ALPN: &[u8] = b"motile-gateway/1";
/// `GATEWAY_ALPN` where a server's HTTP requests come with their bodies compressed with zstd.
pub const GATEWAY_ALPN_ZSTD: &[u8] = b"motile-gateway/2";
/// `GATEWAY_ALPN_ZSTD` where a WebSocket's longer messages go compressed both ways
/// (`frame::write_frame_packed`), and a client is answered so. The first gateways of
/// `GATEWAY_ALPN_ZSTD` can't read them, and those of 9 December 2026 answer to it without either.
pub const GATEWAY_ALPN_PACKED: &[u8] = b"motile-gateway/3";
pub const PROTOCOL_VERSION: u32 = 70;
/// The first protocol whose servers answer what the user asks in the command panel.
pub const ASK_PROTOCOL: u32 = 70;
/// The first protocol whose servers keep highlights.
pub const HIGHLIGHTS_PROTOCOL: u32 = 69;
/// The first protocol whose servers fork threads and merge the forks back.
pub const FORKS_PROTOCOL: u32 = 68;
/// The first protocol whose servers count what agents sent with `send_to_user` among a thread's media.
pub const SENT_MEDIA_PROTOCOL: u32 = 67;
/// The first protocol whose servers take the model a message was written for with the message.
pub const RUNS_WITH_PROTOCOL: u32 = 66;
/// The first protocol whose servers pick the account for new threads and switch accounts at usage
/// limits themselves.
pub const ACCOUNT_SWITCHING_PROTOCOL: u32 = 61;
/// The first protocol whose servers push the phones nothing while the user is active on a client.
pub const ACTIVE_PROTOCOL: u32 = 60;
/// The first protocol whose servers keep bots.
pub const BOTS_PROTOCOL: u32 = 57;
/// The first protocol whose servers link to each other and keep the links canvas.
pub const LINKS_PROTOCOL: u32 = 49;
/// The first protocol whose servers keep the updates asked for while another server was off.
pub const QUEUED_UPDATES_PROTOCOL: u32 = 50;
/// The first protocol whose servers look for a release at once when a client found one.
pub const RELEASES_PROTOCOL: u32 = 51;
/// The first protocol whose servers delete a removed server's thread from their copies.
pub const DELETE_COPY_PROTOCOL: u32 = 53;
/// The first protocol whose servers copy the bots and take over a removed server's.
pub const RESTORE_BOTS_PROTOCOL: u32 = 62;
/// The first protocol whose servers search the files of a thread's folder, by path and by contents.
pub const PROJECT_SEARCH_PROTOCOL: u32 = 63;
pub const DEFAULT_AUTH_URL: &str = "https://auth.motile.app";
/// The QUIC application close code a server hangs up with before restarting into a new process.
pub const RESTARTING_CLOSE: u32 = 1012;
/// How a server's refusal to update starts when it can't put the new program in place of its own.
pub const CANT_REPLACE_PROGRAM: &str = "This server can't replace";
/// Updates a server that can't update itself, run on its machine as the user it runs as. A linked
/// server needs no code.
pub const REINSTALL_COMMAND: &str = "curl -fsSL https://motile.app/i | sh";
/// `REINSTALL_COMMAND` for a Windows server, in PowerShell.
pub const REINSTALL_COMMAND_WINDOWS: &str = "irm https://motile.app/w | iex";

/// The command that updates a server that can't update itself, for the OS it says it runs.
pub fn reinstall_command(platform: &str) -> &'static str {
    match platform {
        "windows" => REINSTALL_COMMAND_WINDOWS,
        _ => REINSTALL_COMMAND,
    }
}
/// Where the auth server sends the browser once a sign-in is done; the client owns this scheme.
pub const APP_REDIRECT: &str = "motile://auth";
/// Where Linear sends the browser once the user has approved a connection.
pub const LINEAR_REDIRECT: &str = "motile://linear";
/// Where Ricrac sends the browser once the user has approved a connection.
pub const RICRAC_REDIRECT: &str = "motile://ricrac";

pub fn now() -> f64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs_f64()).unwrap_or(0.0)
}

/// An error and its causes as sentences a client can show, the first one saying what went wrong.
#[cfg(feature = "auth-client")]
pub fn error_text(error: &anyhow::Error) -> String {
    error.chain().map(ToString::to_string).collect::<Vec<_>>().join(" ")
}
