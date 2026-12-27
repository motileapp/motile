use chrono::{DateTime, Duration, Utc};
use motile_protocol::alerts::AlertChoices;
use motile_protocol::auth_api::{
    Device, DeviceKind, Me, PushRegistration, PushService, RemovedServer, ServerLink, User,
};
use sqlx::PgPool;
use uuid::Uuid;

use crate::google::Identity;

pub const SIGN_IN_LIFETIME: Duration = Duration::minutes(10);
pub const ENROLL_TOKEN_LIFETIME: Duration = Duration::minutes(15);
pub const SESSION_LIFETIME: Duration = Duration::days(30);
pub const MAX_DEVICES_PER_USER: i64 = 200;

#[derive(sqlx::FromRow, Clone)]
pub struct UserRow {
    pub id: Uuid,
    pub email: String,
    pub name: Option<String>,
    pub picture: Option<String>,
}

#[derive(sqlx::FromRow)]
struct DeviceRow {
    public_key: String,
    kind: String,
    name: String,
    platform: String,
    created_at: DateTime<Utc>,
    sometimes_off: bool,
    icon: Option<String>,
}

#[derive(sqlx::FromRow)]
struct RemovedRow {
    public_key: String,
    name: String,
    platform: String,
    removed_at: DateTime<Utc>,
    deleted_at: Option<DateTime<Utc>>,
}

#[derive(sqlx::FromRow)]
pub struct SignIn {
    pub id: String,
    pub challenge: String,
    pub app_state: String,
    pub google_verifier: String,
    pub nonce: String,
    pub user_id: Option<Uuid>,
    pub web: bool,
    pub page: bool,
}

pub fn kind_text(kind: DeviceKind) -> &'static str {
    match kind {
        DeviceKind::Server => "server",
        DeviceKind::Client => "client",
        DeviceKind::Gateway => "gateway",
    }
}

fn kind_of(text: &str) -> Option<DeviceKind> {
    [DeviceKind::Server, DeviceKind::Client, DeviceKind::Gateway].into_iter().find(|kind| kind_text(*kind) == text)
}

pub async fn upsert_user(db: &PgPool, identity: &Identity) -> Result<UserRow, sqlx::Error> {
    sqlx::query_as(
        "INSERT INTO users (id, subject, email, name, picture) VALUES ($1, $2, $3, $4, $5)
         ON CONFLICT (subject) DO UPDATE SET
             email = excluded.email,
             name = excluded.name,
             picture = excluded.picture,
             last_sign_in_at = now()
         RETURNING id, email, name, picture",
    )
    .bind(Uuid::new_v4())
    .bind(&identity.subject)
    .bind(&identity.email)
    .bind(&identity.name)
    .bind(&identity.picture)
    .fetch_one(db)
    .await
}

pub async fn user_of_device(db: &PgPool, public_key: &str) -> Result<Option<UserRow>, sqlx::Error> {
    sqlx::query_as(
        "SELECT users.id, users.email, users.name, users.picture
         FROM devices JOIN users ON users.id = devices.user_id
         WHERE devices.public_key = $1",
    )
    .bind(public_key)
    .fetch_optional(db)
    .await
}

pub async fn device_kind(db: &PgPool, public_key: &str) -> Result<Option<DeviceKind>, sqlx::Error> {
    let kind: Option<String> = sqlx::query_scalar("SELECT kind FROM devices WHERE public_key = $1")
        .bind(public_key)
        .fetch_optional(db)
        .await?;
    Ok(kind.as_deref().and_then(kind_of))
}

pub async fn me(db: &PgPool, user: &UserRow) -> Result<Me, sqlx::Error> {
    let rows: Vec<DeviceRow> = sqlx::query_as(
        "SELECT public_key, kind, name, platform, created_at, sometimes_off, icon FROM devices WHERE user_id = $1
         ORDER BY created_at",
    )
    .bind(user.id)
    .fetch_all(db)
    .await?;
    let devices = rows.into_iter().filter_map(|row| {
        Some(Device {
            kind: kind_of(&row.kind)?,
            public_key: row.public_key,
            name: row.name,
            platform: row.platform,
            created_at: seconds(row.created_at),
            sometimes_off: row.sometimes_off,
            icon: row.icon,
        })
    });
    let gone: Vec<RemovedRow> = sqlx::query_as(
        "SELECT public_key, name, platform, removed_at, deleted_at FROM removed_servers
         WHERE user_id = $1 ORDER BY removed_at",
    )
    .bind(user.id)
    .fetch_all(db)
    .await?;
    let (deleted, removed): (Vec<RemovedRow>, Vec<RemovedRow>) =
        gone.into_iter().partition(|row| row.deleted_at.is_some());
    let relay: Option<String> =
        sqlx::query_scalar("SELECT relay_url FROM users WHERE id = $1").bind(user.id).fetch_one(db).await?;
    let removed = removed.into_iter().map(|row| RemovedServer {
        public_key: row.public_key,
        name: row.name,
        platform: row.platform,
        removed_at: seconds(row.removed_at),
    });
    Ok(Me {
        user: Some(User { email: user.email.clone(), name: user.name.clone(), picture: user.picture.clone() }),
        devices: devices.collect(),
        removed: removed.collect(),
        deleted: deleted.into_iter().map(|row| row.public_key).collect(),
        relay,
        links: server_links(db, user.id).await?,
    })
}

pub async fn server_links(db: &PgPool, user_id: Uuid) -> Result<Vec<ServerLink>, sqlx::Error> {
    let rows: Vec<(String, String)> =
        sqlx::query_as("SELECT from_key, to_key FROM server_links WHERE user_id = $1 ORDER BY from_key, to_key")
            .bind(user_id)
            .fetch_all(db)
            .await?;
    Ok(rows.into_iter().map(|(from, to)| ServerLink { from, to }).collect())
}

/// Replaces the account's links with `links`, keeping when the ones already there were made.
/// `false`, changing nothing, when an end isn't one of the account's servers.
pub async fn set_server_links(db: &PgPool, user_id: Uuid, links: &[ServerLink]) -> Result<bool, sqlx::Error> {
    let mut transaction = db.begin().await?;
    let servers: Vec<String> =
        sqlx::query_scalar("SELECT public_key FROM devices WHERE user_id = $1 AND kind = $2 FOR SHARE")
            .bind(user_id)
            .bind(kind_text(DeviceKind::Server))
            .fetch_all(&mut *transaction)
            .await?;
    let is_server = |key: &String| servers.contains(key);
    if !links.iter().all(|link| is_server(&link.from) && is_server(&link.to)) {
        return Ok(false);
    }
    let froms: Vec<&str> = links.iter().map(|link| link.from.as_str()).collect();
    let tos: Vec<&str> = links.iter().map(|link| link.to.as_str()).collect();
    sqlx::query(
        "DELETE FROM server_links WHERE user_id = $1
         AND (from_key, to_key) NOT IN (SELECT * FROM unnest($2::TEXT[], $3::TEXT[]))",
    )
    .bind(user_id)
    .bind(&froms)
    .bind(&tos)
    .execute(&mut *transaction)
    .await?;
    sqlx::query(
        "INSERT INTO server_links (user_id, from_key, to_key) SELECT $1, * FROM unnest($2::TEXT[], $3::TEXT[])
         ON CONFLICT DO NOTHING",
    )
    .bind(user_id)
    .bind(&froms)
    .bind(&tos)
    .execute(&mut *transaction)
    .await?;
    transaction.commit().await?;
    Ok(true)
}

/// `false` when `public_key` isn't one of the account's servers.
pub async fn set_sometimes_off(
    db: &PgPool,
    user_id: Uuid,
    public_key: &str,
    sometimes_off: bool,
) -> Result<bool, sqlx::Error> {
    let updated =
        sqlx::query("UPDATE devices SET sometimes_off = $3 WHERE user_id = $1 AND public_key = $2 AND kind = $4")
            .bind(user_id)
            .bind(public_key)
            .bind(sometimes_off)
            .bind(kind_text(DeviceKind::Server))
            .execute(db)
            .await?;
    Ok(updated.rows_affected() > 0)
}

pub async fn set_device_name(db: &PgPool, public_key: &str, name: &str) -> Result<(), sqlx::Error> {
    sqlx::query("UPDATE devices SET name = $2 WHERE public_key = $1").bind(public_key).bind(name).execute(db).await?;
    Ok(())
}

/// `false` when `public_key` isn't one of the account's servers.
pub async fn set_server_icon(
    db: &PgPool,
    user_id: Uuid,
    public_key: &str,
    icon: Option<&str>,
) -> Result<bool, sqlx::Error> {
    let updated = sqlx::query("UPDATE devices SET icon = $3 WHERE user_id = $1 AND public_key = $2 AND kind = $4")
        .bind(user_id)
        .bind(public_key)
        .bind(icon)
        .bind(kind_text(DeviceKind::Server))
        .execute(db)
        .await?;
    Ok(updated.rows_affected() > 0)
}

pub async fn set_relay(db: &PgPool, user_id: Uuid, url: Option<&str>) -> Result<(), sqlx::Error> {
    sqlx::query("UPDATE users SET relay_url = $2 WHERE id = $1").bind(user_id).bind(url).execute(db).await?;
    Ok(())
}

fn seconds(at: DateTime<Utc>) -> f64 {
    at.timestamp_millis() as f64 / 1000.0
}

/// Links the device to the user, taking it from another account if it was linked there: the
/// caller has proven it holds the key. A gateway replaces the account's previous one. `false` when it
/// can't be linked.
pub async fn link_device(
    db: &PgPool,
    user_id: Uuid,
    public_key: &str,
    kind: DeviceKind,
    name: &str,
    platform: &str,
) -> Result<bool, sqlx::Error> {
    let mut transaction = db.begin().await?;
    if kind == DeviceKind::Gateway {
        sqlx::query("DELETE FROM devices WHERE user_id = $1 AND kind = $2 AND public_key <> $3")
            .bind(user_id)
            .bind(kind_text(DeviceKind::Gateway))
            .bind(public_key)
            .execute(&mut *transaction)
            .await?;
    }
    let count: i64 = sqlx::query_scalar("SELECT count(*) FROM devices WHERE user_id = $1")
        .bind(user_id)
        .fetch_one(&mut *transaction)
        .await?;
    if count >= MAX_DEVICES_PER_USER {
        return Ok(false);
    }
    // A phone that moves to another account takes no pushes until it registers there.
    sqlx::query(
        "DELETE FROM push_registrations
         WHERE device = $1 AND device IN (SELECT public_key FROM devices WHERE user_id <> $2)",
    )
    .bind(public_key)
    .bind(user_id)
    .execute(&mut *transaction)
    .await?;
    let linked = sqlx::query(
        "INSERT INTO devices (public_key, user_id, kind, name, platform) VALUES ($1, $2, $3, $4, $5)
         ON CONFLICT (public_key) DO UPDATE SET
             user_id = excluded.user_id,
             name = excluded.name,
             platform = excluded.platform
         WHERE devices.kind = excluded.kind",
    )
    .bind(public_key)
    .bind(user_id)
    .bind(kind_text(kind))
    .bind(name)
    .bind(platform)
    .execute(&mut *transaction)
    .await?;
    if linked.rows_affected() != 1 {
        return Ok(false);
    }
    // A server that moves to another account leaves its links behind.
    sqlx::query("DELETE FROM server_links WHERE (from_key = $1 OR to_key = $1) AND user_id <> $2")
        .bind(public_key)
        .bind(user_id)
        .execute(&mut *transaction)
        .await?;
    // A server linked again, even after it was deleted completely, is an ordinary server again.
    sqlx::query("DELETE FROM removed_servers WHERE user_id = $1 AND public_key = $2")
        .bind(user_id)
        .bind(public_key)
        .execute(&mut *transaction)
        .await?;
    transaction.commit().await?;
    Ok(true)
}

/// Removes the device; a server is remembered as removed, with its name.
pub async fn remove_device(db: &PgPool, user_id: Uuid, public_key: &str) -> Result<bool, sqlx::Error> {
    let mut transaction = db.begin().await?;
    let removed: Option<(String, String, String)> =
        sqlx::query_as("DELETE FROM devices WHERE public_key = $1 AND user_id = $2 RETURNING kind, name, platform")
            .bind(public_key)
            .bind(user_id)
            .fetch_optional(&mut *transaction)
            .await?;
    let Some((kind, name, platform)) = removed else { return Ok(false) };
    if kind == kind_text(DeviceKind::Server) {
        sqlx::query(
            "INSERT INTO removed_servers (user_id, public_key, name, platform) VALUES ($1, $2, $3, $4)
             ON CONFLICT (user_id, public_key) DO UPDATE SET
                 name = excluded.name, platform = excluded.platform, removed_at = now(), deleted_at = NULL",
        )
        .bind(user_id)
        .bind(public_key)
        .bind(&name)
        .bind(&platform)
        .execute(&mut *transaction)
        .await?;
    }
    transaction.commit().await?;
    Ok(true)
}

/// Removes the server if it is still linked and marks it deleted completely. `false` when the
/// account has no such server, linked or removed.
pub async fn delete_server_completely(db: &PgPool, user_id: Uuid, public_key: &str) -> Result<bool, sqlx::Error> {
    let kind: Option<String> = sqlx::query_scalar("SELECT kind FROM devices WHERE public_key = $1 AND user_id = $2")
        .bind(public_key)
        .bind(user_id)
        .fetch_optional(db)
        .await?;
    let kind = kind.as_deref().and_then(kind_of);
    if kind.is_some_and(|kind| kind != DeviceKind::Server) {
        return Ok(false);
    }
    if kind.is_some() {
        remove_device(db, user_id, public_key).await?;
    }
    let deleted = sqlx::query(
        "UPDATE removed_servers SET deleted_at = COALESCE(deleted_at, now()) WHERE user_id = $1 AND public_key = $2",
    )
    .bind(user_id)
    .bind(public_key)
    .execute(db)
    .await?;
    Ok(deleted.rows_affected() == 1)
}

pub struct NewSignIn<'a> {
    pub id: &'a str,
    pub challenge: &'a str,
    pub app_state: &'a str,
    pub google_verifier: &'a str,
    pub nonce: &'a str,
    pub web: bool,
    /// It ends on a page that opens the client.
    pub page: bool,
}

pub async fn create_sign_in(db: &PgPool, sign_in: &NewSignIn<'_>) -> Result<(), sqlx::Error> {
    sqlx::query(
        "INSERT INTO sign_ins (id, challenge, app_state, google_verifier, nonce, web, page, expires_at)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8)",
    )
    .bind(sign_in.id)
    .bind(sign_in.challenge)
    .bind(sign_in.app_state)
    .bind(sign_in.google_verifier)
    .bind(sign_in.nonce)
    .bind(sign_in.web)
    .bind(sign_in.page)
    .bind(Utc::now() + SIGN_IN_LIFETIME)
    .execute(db)
    .await?;
    Ok(())
}

/// The sign-in waiting for Google's answer.
pub async fn pending_sign_in(db: &PgPool, id: &str) -> Result<Option<SignIn>, sqlx::Error> {
    sqlx::query_as(
        "SELECT id, challenge, app_state, google_verifier, nonce, user_id, web, page FROM sign_ins
         WHERE id = $1 AND code_hash IS NULL AND expires_at > now()",
    )
    .bind(id)
    .fetch_optional(db)
    .await
}

pub async fn complete_sign_in(db: &PgPool, id: &str, user_id: Uuid, code_hash: &str) -> Result<(), sqlx::Error> {
    sqlx::query("UPDATE sign_ins SET user_id = $2, code_hash = $3 WHERE id = $1")
        .bind(id)
        .bind(user_id)
        .bind(code_hash)
        .execute(db)
        .await?;
    Ok(())
}

/// Takes the sign-in the code belongs to. A code works once, and only for what it was started
/// for: `web` to open a session, otherwise to link a client.
pub async fn take_sign_in(db: &PgPool, code_hash: &str, web: bool) -> Result<Option<SignIn>, sqlx::Error> {
    sqlx::query_as(
        "DELETE FROM sign_ins WHERE code_hash = $1 AND web = $2 AND expires_at > now()
         RETURNING id, challenge, app_state, google_verifier, nonce, user_id, web, page",
    )
    .bind(code_hash)
    .bind(web)
    .fetch_optional(db)
    .await
}

pub async fn create_session(db: &PgPool, user_id: Uuid, token_hash: &str) -> Result<DateTime<Utc>, sqlx::Error> {
    let expires_at = Utc::now() + SESSION_LIFETIME;
    sqlx::query("INSERT INTO sessions (token_hash, user_id, expires_at) VALUES ($1, $2, $3)")
        .bind(token_hash)
        .bind(user_id)
        .bind(expires_at)
        .execute(db)
        .await?;
    Ok(expires_at)
}

pub async fn user_of_session(db: &PgPool, token_hash: &str) -> Result<Option<UserRow>, sqlx::Error> {
    sqlx::query_as(
        "SELECT users.id, users.email, users.name, users.picture
         FROM sessions JOIN users ON users.id = sessions.user_id
         WHERE sessions.token_hash = $1 AND sessions.expires_at > now()",
    )
    .bind(token_hash)
    .fetch_optional(db)
    .await
}

pub async fn end_session(db: &PgPool, token_hash: &str) -> Result<(), sqlx::Error> {
    sqlx::query("DELETE FROM sessions WHERE token_hash = $1").bind(token_hash).execute(db).await?;
    Ok(())
}

pub async fn create_enroll_token(db: &PgPool, user_id: Uuid, token_hash: &str) -> Result<DateTime<Utc>, sqlx::Error> {
    let expires_at = Utc::now() + ENROLL_TOKEN_LIFETIME;
    sqlx::query("INSERT INTO enroll_tokens (token_hash, user_id, expires_at) VALUES ($1, $2, $3)")
        .bind(token_hash)
        .bind(user_id)
        .bind(expires_at)
        .execute(db)
        .await?;
    Ok(expires_at)
}

/// Marks the token as used by the server and returns whose it is. A token works for one server.
pub async fn use_enroll_token(db: &PgPool, token_hash: &str, public_key: &str) -> Result<Option<Uuid>, sqlx::Error> {
    sqlx::query_scalar(
        "UPDATE enroll_tokens SET used_by = $2
         WHERE token_hash = $1 AND expires_at > now() AND (used_by IS NULL OR used_by = $2)
         RETURNING user_id",
    )
    .bind(token_hash)
    .bind(public_key)
    .fetch_optional(db)
    .await
}

pub async fn user_by_id(db: &PgPool, id: Uuid) -> Result<Option<UserRow>, sqlx::Error> {
    sqlx::query_as("SELECT id, email, name, picture FROM users WHERE id = $1").bind(id).fetch_optional(db).await
}

pub async fn cleanup(db: &PgPool) -> Result<(), sqlx::Error> {
    sqlx::query("DELETE FROM sign_ins WHERE expires_at < now()").execute(db).await?;
    sqlx::query("DELETE FROM enroll_tokens WHERE expires_at < now()").execute(db).await?;
    sqlx::query("DELETE FROM sessions WHERE expires_at < now()").execute(db).await?;
    sqlx::query("DELETE FROM push_work WHERE at < now() - interval '2 hours'").execute(db).await?;
    Ok(())
}

/// A phone of an account that takes pushes.
#[derive(Clone, Debug)]
pub struct Phone {
    pub device: String,
    pub registration: PushRegistration,
}

#[derive(sqlx::FromRow)]
struct PhoneRow {
    device: String,
    service: String,
    topic: Option<String>,
    sandbox: bool,
    token: String,
    choices: String,
    live: bool,
    live_start_token: Option<String>,
    live_token: Option<String>,
}

impl PhoneRow {
    fn phone(self) -> Option<Phone> {
        let service = match self.service.as_str() {
            "apns" => PushService::Apns { topic: self.topic?, sandbox: self.sandbox },
            "fcm" => PushService::Fcm,
            _ => return None,
        };
        let choices: AlertChoices = serde_json::from_str(&self.choices).ok()?;
        let registration = PushRegistration {
            service,
            token: self.token,
            choices,
            live: self.live,
            live_start_token: self.live_start_token,
            live_token: self.live_token,
        };
        Some(Phone { device: self.device, registration })
    }
}

/// What a server's agents are doing, sealed for one phone.
#[derive(sqlx::FromRow, Clone, Debug)]
pub struct WorkPart {
    pub server: String,
    pub sealed: String,
    pub working: i64,
    pub waiting: i64,
    pub at: DateTime<Utc>,
}

impl WorkPart {
    /// The threads that work or wait for the user.
    pub fn active(&self) -> i64 {
        self.working + self.waiting
    }
}

/// Keeps the phone's registration. Its push token is its app's install, so an older device of that
/// install, whose key the phone no longer has, loses it.
pub async fn set_push(db: &PgPool, device: &str, registration: &PushRegistration) -> Result<(), sqlx::Error> {
    let (service, topic, sandbox) = match &registration.service {
        PushService::Apns { topic, sandbox } => ("apns", Some(topic.as_str()), *sandbox),
        PushService::Fcm => ("fcm", None, false),
    };
    let choices = serde_json::to_string(&registration.choices).expect("choices are JSON");
    let mut transaction = db.begin().await?;
    sqlx::query("DELETE FROM push_registrations WHERE token = $1 AND device <> $2")
        .bind(&registration.token)
        .bind(device)
        .execute(&mut *transaction)
        .await?;
    sqlx::query(
        "INSERT INTO push_registrations
             (device, service, topic, sandbox, token, choices, live, live_start_token, live_token)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9)
         ON CONFLICT (device) DO UPDATE SET
             service = excluded.service,
             topic = excluded.topic,
             sandbox = excluded.sandbox,
             token = excluded.token,
             choices = excluded.choices,
             live = excluded.live,
             live_start_token = excluded.live_start_token,
             live_token = excluded.live_token,
             updated_at = now()",
    )
    .bind(device)
    .bind(service)
    .bind(topic)
    .bind(sandbox)
    .bind(&registration.token)
    .bind(choices)
    .bind(registration.live)
    .bind(&registration.live_start_token)
    .bind(&registration.live_token)
    .execute(&mut *transaction)
    .await?;
    transaction.commit().await
}

/// Drops the phone's registration and what was kept for it.
pub async fn remove_push(db: &PgPool, device: &str) -> Result<(), sqlx::Error> {
    sqlx::query("DELETE FROM push_registrations WHERE device = $1").bind(device).execute(db).await?;
    Ok(())
}

/// Drops the registration whose token the push service no longer takes, unless the phone has
/// registered another since.
pub async fn drop_push(db: &PgPool, device: &str, token: &str) -> Result<(), sqlx::Error> {
    sqlx::query("DELETE FROM push_registrations WHERE device = $1 AND token = $2")
        .bind(device)
        .bind(token)
        .execute(db)
        .await?;
    Ok(())
}

/// Forgets a Live Activity token that ended or that APNs no longer takes.
pub async fn forget_live_token(db: &PgPool, device: &str, token: &str) -> Result<(), sqlx::Error> {
    sqlx::query(
        "UPDATE push_registrations
         SET live_token = NULLIF(live_token, $2), live_start_token = NULLIF(live_start_token, $2)
         WHERE device = $1",
    )
    .bind(device)
    .bind(token)
    .execute(db)
    .await?;
    Ok(())
}

/// Whether a Live Activity may be started on the phone now, at most once a minute; marks it started.
pub async fn claim_live_start(db: &PgPool, device: &str) -> Result<bool, sqlx::Error> {
    let claimed = sqlx::query(
        "UPDATE push_registrations SET live_started_at = now()
         WHERE device = $1 AND (live_started_at IS NULL OR live_started_at < now() - interval '60 seconds')",
    )
    .bind(device)
    .execute(db)
    .await?;
    Ok(claimed.rows_affected() == 1)
}

/// The registered phones of the account.
pub async fn phones_of(db: &PgPool, user_id: Uuid) -> Result<Vec<Phone>, sqlx::Error> {
    let rows: Vec<PhoneRow> = sqlx::query_as(
        "SELECT push.device, push.service, push.topic, push.sandbox, push.token, push.choices, push.live,
                push.live_start_token, push.live_token
         FROM push_registrations push JOIN devices ON devices.public_key = push.device
         WHERE devices.user_id = $1 AND devices.kind = $2
         ORDER BY devices.created_at",
    )
    .bind(user_id)
    .bind(kind_text(DeviceKind::Client))
    .fetch_all(db)
    .await?;
    Ok(rows.into_iter().filter_map(PhoneRow::phone).collect())
}

pub async fn store_work(
    db: &PgPool,
    device: &str,
    server: &str,
    working: u32,
    waiting: u32,
    sealed: &str,
) -> Result<(), sqlx::Error> {
    let count = |count: u32| count.min(i32::MAX as u32) as i32;
    sqlx::query(
        "INSERT INTO push_work (device, server, working, waiting, sealed) VALUES ($1, $2, $3, $4, $5)
         ON CONFLICT (device, server) DO UPDATE SET
             working = excluded.working, waiting = excluded.waiting, sealed = excluded.sealed, at = now()",
    )
    .bind(device)
    .bind(server)
    .bind(count(working))
    .bind(count(waiting))
    .bind(sealed)
    .execute(db)
    .await?;
    Ok(())
}

/// What the account's servers said their agents are doing in the last two hours, sealed for the
/// phone, by server.
pub async fn fresh_work(db: &PgPool, device: &str, user_id: Uuid) -> Result<Vec<WorkPart>, sqlx::Error> {
    sqlx::query_as(
        "SELECT work.server, work.sealed, work.working::BIGINT AS working, work.waiting::BIGINT AS waiting, work.at
         FROM push_work work JOIN devices ON devices.public_key = work.server
         WHERE work.device = $1 AND devices.user_id = $2 AND work.at > now() - interval '2 hours'
         ORDER BY work.server",
    )
    .bind(device)
    .bind(user_id)
    .fetch_all(db)
    .await
}
