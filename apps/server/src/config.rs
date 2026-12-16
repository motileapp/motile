//! Where the server keeps its files, and which account it belongs to.

use std::path::{Path, PathBuf};

use anyhow::Context;
use motile_protocol::identity::DeviceKey;
use serde::{Deserialize, Serialize};

use crate::relocate;

#[derive(Clone)]
pub struct DataDir(PathBuf);

/// Written by `setup`: the auth server this server asks for its account's devices.
#[derive(Serialize, Deserialize, Clone)]
pub struct Account {
    pub auth_url: String,
    pub email: String,
    /// The name given with `setup --name`. Without one, the server is named as its machine is.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
}

impl DataDir {
    /// The server's folder. The one from before `~/.motile` is used where it is until the server
    /// runs and moves it, or for good when it is a link to a folder kept elsewhere.
    pub fn new(explicit: Option<PathBuf>) -> anyhow::Result<Self> {
        Self::open(explicit, false)
    }

    /// The server's folder for the server to run in, moved to `~/.motile` first when it was in the
    /// place from before.
    pub fn for_server(explicit: Option<PathBuf>) -> anyhow::Result<Self> {
        Self::open(explicit, true)
    }

    fn open(explicit: Option<PathBuf>, moves: bool) -> anyhow::Result<Self> {
        let path = match explicit {
            Some(path) if !relocate::is_former(&path) => path,
            _ => {
                let target = relocate::default_folder().context("HOME isn't set; pass --data-dir.")?;
                match (relocate::linked_elsewhere(&target), relocate::waiting(&target)) {
                    (Some(linked), _) => linked,
                    (None, Some(former)) if !moves => former,
                    (None, Some(former)) => {
                        relocate::move_folders(&former, &target)?;
                        target
                    }
                    (None, None) => target,
                }
            }
        };
        std::fs::create_dir_all(&path).with_context(|| format!("{} can't be created.", path.display()))?;
        let path =
            crate::platform::canonicalize(&path).with_context(|| format!("{} can't be opened.", path.display()))?;
        if let Some(former) = moves.then(|| relocate::finish(&path, &home()?)).transpose()?.flatten() {
            relocate::point_service(&former, &path);
        }
        if moves {
            relocate::remove_former_links(&path);
        }
        Ok(Self(path))
    }

    pub fn path(&self) -> &Path {
        &self.0
    }

    pub fn database(&self) -> PathBuf {
        self.0.join("motile.sqlite")
    }

    pub fn attachments(&self) -> PathBuf {
        self.0.join("attachments")
    }

    /// The git worktrees of the threads that work in one of their own.
    pub fn worktrees(&self) -> PathBuf {
        self.0.join("worktrees")
    }

    /// The folders of the threads started without a project, one each.
    pub fn no_project(&self) -> PathBuf {
        self.0.join("no-project")
    }

    /// The copies of the images and videos that threads show.
    pub fn media(&self) -> PathBuf {
        self.0.join("media")
    }

    /// The computer use driver, and what it keeps.
    pub fn computer_use(&self) -> PathBuf {
        self.0.join("computer-use")
    }

    /// Dictation's models and the keys of its cloud providers.
    pub fn voice(&self) -> PathBuf {
        self.0.join("voice")
    }

    /// The account's clients and its gateway, as the auth server last listed them.
    pub fn account_keys(&self) -> PathBuf {
        self.0.join("account-keys.json")
    }

    /// The folders of the Gateway accounts, where their agents keep their things. Those the proxy's
    /// accounts kept, before it was the gateway, move there.
    pub fn gateway_accounts(&self) -> PathBuf {
        let folder = self.0.join("gateway");
        let old = self.0.join("proxy");
        if old.is_dir() && !folder.exists() {
            for agent in ["claude", "codex"] {
                let _ = std::fs::rename(old.join(format!("proxy-{agent}")), old.join(format!("gateway-{agent}")));
            }
            if let Err(error) = std::fs::rename(&old, &folder) {
                tracing::warn!("couldn't move the proxy's accounts to the gateway's: {error:#}");
            }
        }
        folder
    }

    pub fn device_key(&self) -> anyhow::Result<DeviceKey> {
        DeviceKey::load_or_create(&self.0.join("device.key")).context("The device key can't be read.")
    }

    pub fn account(&self) -> Option<Account> {
        let text = std::fs::read_to_string(self.0.join("account.json")).ok()?;
        serde_json::from_str(&text).ok()
    }

    pub fn save_account(&self, account: &Account) -> anyhow::Result<()> {
        std::fs::write(self.0.join("account.json"), serde_json::to_string_pretty(account)?)?;
        Ok(())
    }

    /// The UDP port this server last bound, reused across restarts so clients reconnect directly.
    pub fn port(&self) -> Option<u16> {
        std::fs::read_to_string(self.0.join("port")).ok()?.trim().parse().ok().filter(|port| *port != 0)
    }

    pub fn save_port(&self, port: u16) {
        if port == 0 {
            return;
        }
        let _ = std::fs::write(self.0.join("port"), port.to_string());
    }
}

fn home() -> anyhow::Result<PathBuf> {
    relocate::home().context("HOME isn't set; pass --data-dir.")
}
