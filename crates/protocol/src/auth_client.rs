//! Calls to the auth server. A linked device signs its requests with its key.

use std::time::Duration;

use anyhow::bail;
use reqwest::Method;
use serde::Serialize;
use serde::de::DeserializeOwned;

use crate::auth_api::{
    ApiError, DevLoginRequest, DevLoginResponse, DeviceKind, DeviceNameRequest, EnrollRequest, EnrollResponse,
    EnrollToken, ExchangeRequest, Me, PushRegistration, PushTarget, PushWork, PushedAlerts, RelayRequest, SealedAlert,
    ServerIconRequest, ServerLink, ServerLinksRequest, ServerSettingsRequest, enroll_message, link_message,
};
use crate::identity::{DeviceKey, sha256_hex, sign_request};
use crate::{APP_REDIRECT, now};

/// How long pushing alerts may take: the auth server answers once its delivery to every phone,
/// tried twice, ended.
const PUSH_ALERTS_WITHIN: Duration = Duration::from_secs(40);

#[derive(Clone)]
pub struct AuthClient {
    base_url: String,
    http: reqwest::Client,
}

pub struct DeviceDescription<'a> {
    pub name: &'a str,
    pub platform: &'a str,
}

impl AuthClient {
    pub fn new(base_url: &str) -> Self {
        crate::tls::install();
        let http =
            reqwest::Client::builder().timeout(Duration::from_secs(15)).build().expect("a TLS backend is built in");
        Self { base_url: base_url.trim_end_matches('/').to_string(), http }
    }

    pub fn base_url(&self) -> &str {
        &self.base_url
    }

    /// The page the browser opens to sign in. It ends at `motile://auth?code=…&state=…`, with `page`
    /// through a page that opens it, as a browser that isn't the client's own stays on Google's.
    pub fn sign_in_url(&self, verifier: &str, state: &str, page: bool) -> String {
        let base = format!("{}/auth/start", self.base_url);
        let parameters = [
            ("challenge", sha256_hex(verifier.as_bytes())),
            ("state", state.to_string()),
            ("redirect", APP_REDIRECT.to_string()),
            ("page", if page { "1" } else { "0" }.to_string()),
        ];
        reqwest::Url::parse_with_params(&base, parameters).map(String::from).unwrap_or(base)
    }

    async fn send<T: DeserializeOwned>(&self, request: reqwest::RequestBuilder) -> anyhow::Result<T> {
        let Ok(response) = request.send().await else {
            bail!("{} can't be reached.", self.base_url);
        };
        let status = response.status();
        if status.is_success() {
            return Ok(response.json().await?);
        }
        match response.json::<ApiError>().await {
            Ok(body) => bail!("{}", body.error),
            Err(_) => bail!("{} answered {status}.", self.base_url),
        }
    }

    fn signed(&self, key: &DeviceKey, method: Method, path: &str, body: &[u8]) -> reqwest::RequestBuilder {
        let authorization = sign_request(key, method.as_str(), path, body, now());
        let request =
            self.http.request(method, format!("{}{path}", self.base_url)).header("authorization", authorization);
        if body.is_empty() {
            return request;
        }
        request.header("content-type", "application/json").body(body.to_vec())
    }

    fn post<B: Serialize>(&self, path: &str, body: &B) -> reqwest::RequestBuilder {
        self.http.post(format!("{}{path}", self.base_url)).json(body)
    }

    pub async fn me(&self, key: &DeviceKey) -> anyhow::Result<Me> {
        self.send(self.signed(key, Method::GET, "/api/me", b"")).await
    }

    /// Links this device to the account that signed in.
    pub async fn exchange(
        &self,
        key: &DeviceKey,
        code: &str,
        verifier: &str,
        device: &DeviceDescription<'_>,
    ) -> anyhow::Result<Me> {
        let request = ExchangeRequest {
            code: code.to_string(),
            verifier: verifier.to_string(),
            public_key: key.public(),
            name: device.name.to_string(),
            platform: device.platform.to_string(),
            signature: key.sign(&link_message(code)),
        };
        self.send(self.post("/api/auth/exchange", &request)).await
    }

    /// Signs in without Google. Only answered by an auth server started with `DEV_LOGIN=1`.
    pub async fn dev_login(&self, verifier: &str, email: &str) -> anyhow::Result<String> {
        let request =
            DevLoginRequest { challenge: sha256_hex(verifier.as_bytes()), email: email.to_string(), web: false };
        let response: DevLoginResponse = self.send(self.post("/api/dev/login", &request)).await?;
        Ok(response.code)
    }

    pub async fn create_enroll_token(&self, key: &DeviceKey) -> anyhow::Result<EnrollToken> {
        self.send(self.signed(key, Method::POST, "/api/enroll-tokens", b"")).await
    }

    pub async fn enroll(
        &self,
        key: &DeviceKey,
        token: &str,
        device: &DeviceDescription<'_>,
    ) -> anyhow::Result<EnrollResponse> {
        self.enroll_as(key, token, device, DeviceKind::Server).await
    }

    /// Links a server or the account's gateway with the code a client made.
    pub async fn enroll_as(
        &self,
        key: &DeviceKey,
        token: &str,
        device: &DeviceDescription<'_>,
        kind: DeviceKind,
    ) -> anyhow::Result<EnrollResponse> {
        let request = EnrollRequest {
            kind,
            token: token.to_string(),
            public_key: key.public(),
            name: device.name.to_string(),
            platform: device.platform.to_string(),
            signature: key.sign(&enroll_message(token)),
        };
        self.send(self.post("/api/enroll", &request)).await
    }

    /// Removes the server from the account and drops every copy of its threads.
    pub async fn delete_server_completely(&self, key: &DeviceKey, public_key: &str) -> anyhow::Result<()> {
        let path = format!("/api/servers/{public_key}");
        let _: serde_json::Value = self.send(self.signed(key, Method::DELETE, &path, b"")).await?;
        Ok(())
    }

    /// Says whether one of the account's servers is off some of the time.
    pub async fn set_sometimes_off(
        &self,
        key: &DeviceKey,
        public_key: &str,
        sometimes_off: bool,
    ) -> anyhow::Result<()> {
        let path = format!("/api/servers/{public_key}");
        let body = serde_json::to_vec(&ServerSettingsRequest { sometimes_off })?;
        let _: serde_json::Value = self.send(self.signed(key, Method::PUT, &path, &body)).await?;
        Ok(())
    }

    /// Chooses the icon one of the account's servers is shown with; `None` goes back to the one its
    /// machine says it is.
    pub async fn set_server_icon(&self, key: &DeviceKey, public_key: &str, icon: Option<&str>) -> anyhow::Result<()> {
        let path = format!("/api/servers/{public_key}/icon");
        let body = serde_json::to_vec(&ServerIconRequest { icon: icon.map(str::to_string) })?;
        let _: serde_json::Value = self.send(self.signed(key, Method::PUT, &path, &body)).await?;
        Ok(())
    }

    /// Renames the device that asks, as its machine is named now.
    pub async fn set_name(&self, key: &DeviceKey, name: &str) -> anyhow::Result<()> {
        let body = serde_json::to_vec(&DeviceNameRequest { name: name.to_string() })?;
        let _: serde_json::Value = self.send(self.signed(key, Method::PUT, "/api/devices/self/name", &body)).await?;
        Ok(())
    }

    /// Sets the account's relay; `None` goes back to Motile's relay.
    pub async fn set_relay(&self, key: &DeviceKey, url: Option<&str>) -> anyhow::Result<()> {
        let body = serde_json::to_vec(&RelayRequest { url: url.map(str::to_string) })?;
        let _: serde_json::Value = self.send(self.signed(key, Method::PUT, "/api/relay", &body)).await?;
        Ok(())
    }

    /// Replaces the account's links between its servers, and answers with them as kept.
    pub async fn set_server_links(&self, key: &DeviceKey, links: &[ServerLink]) -> anyhow::Result<Vec<ServerLink>> {
        let body = serde_json::to_vec(&ServerLinksRequest { links: links.to_vec() })?;
        self.send(self.signed(key, Method::PUT, "/api/server-links", &body)).await
    }

    /// Removes a device from the account; `public_key` may be the caller's own.
    pub async fn remove_device(&self, key: &DeviceKey, public_key: &str) -> anyhow::Result<()> {
        let path = format!("/api/devices/{public_key}");
        let _: serde_json::Value = self.send(self.signed(key, Method::DELETE, &path, b"")).await?;
        Ok(())
    }

    /// Has the auth server push to this phone, or changes how.
    pub async fn set_push(&self, key: &DeviceKey, registration: &PushRegistration) -> anyhow::Result<()> {
        let body = serde_json::to_vec(registration)?;
        let _: serde_json::Value = self.send(self.signed(key, Method::PUT, "/api/push", &body)).await?;
        Ok(())
    }

    /// Stops the pushes to this phone.
    pub async fn remove_push(&self, key: &DeviceKey) -> anyhow::Result<()> {
        let _: serde_json::Value = self.send(self.signed(key, Method::DELETE, "/api/push", b"")).await?;
        Ok(())
    }

    /// The account's phones that take pushes, for a server.
    pub async fn push_targets(&self, key: &DeviceKey) -> anyhow::Result<Vec<PushTarget>> {
        self.send(self.signed(key, Method::GET, "/api/push/targets", b"")).await
    }

    /// Pushes alerts a server sealed for the account's phones, and gives back the phones it couldn't.
    pub async fn push_alerts(&self, key: &DeviceKey, alerts: &[SealedAlert]) -> anyhow::Result<Vec<String>> {
        let body = serde_json::to_vec(alerts)?;
        let request = self.signed(key, Method::POST, "/api/push/alerts", &body).timeout(PUSH_ALERTS_WITHIN);
        let pushed: PushedAlerts = self.send(request).await?;
        Ok(pushed.failed)
    }

    /// Pushes what a server's agents are doing to the account's phones.
    pub async fn push_work(&self, key: &DeviceKey, work: &PushWork) -> anyhow::Result<()> {
        let body = serde_json::to_vec(work)?;
        let _: serde_json::Value = self.send(self.signed(key, Method::POST, "/api/push/work", &body)).await?;
        Ok(())
    }
}
