//! Uses the logins that the `connectstack` and `spinstack` commands keep
//! (ADR-0002 §2). Their stores are made to be shared: one refresh at a time,
//! whichever program does it.
//!
//! The remembered password is never read, so nothing here can log in. When
//! a session ends, a person logs in again with the command.

use std::path::{Path, PathBuf};

use serde::Deserialize;
use serde::de::DeserializeOwned;

/// Why there is no session to use.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum SessionError {
    /// The command was never used to log in here.
    #[error("not logged in: a person runs `{0} auth login`")]
    NotLoggedIn(&'static str),
    /// The command's files are not as expected.
    #[error("the login kept by `{command}` cannot be used: {why}")]
    Unusable {
        /// Which command.
        command: &'static str,
        /// What is wrong. Never holds a secret.
        why: String,
    },
}

#[derive(Deserialize, Clone, Copy)]
#[serde(rename_all = "lowercase")]
enum Kept {
    Keychain,
    Encrypted,
}

#[derive(Deserialize)]
struct GarminSettings {
    /// Names the Keychain entry, so only macOS reads it.
    #[cfg(target_os = "macos")]
    username: String,
    store: Kept,
}

#[derive(Deserialize)]
struct PelotonSettings {
    /// Names the Keychain entry, so only macOS reads it.
    #[cfg(target_os = "macos")]
    username: String,
    client_id: String,
    user_agent: String,
    auth0_client: Option<String>,
    store: Kept,
}

/// One command's files.
struct Login {
    command: &'static str,
    config: PathBuf,
    state: PathBuf,
}

impl Login {
    /// The same folders the commands use.
    fn of(command: &'static str, home_variable: &str) -> Result<Self, SessionError> {
        if let Some(home) = env(home_variable) {
            return Ok(Self {
                command,
                state: home.join("state"),
                config: home,
            });
        }
        let home = env("HOME").ok_or(SessionError::NotLoggedIn(command))?;
        Ok(Self::platform(command, &home))
    }

    #[cfg(target_os = "macos")]
    fn platform(command: &'static str, home: &Path) -> Self {
        let config = home.join("Library/Application Support").join(command);
        Self {
            command,
            state: config.join("state"),
            config,
        }
    }

    #[cfg(not(target_os = "macos"))]
    fn platform(command: &'static str, home: &Path) -> Self {
        let place = |variable, default| {
            env(variable)
                .unwrap_or_else(|| home.join(default))
                .join(command)
        };
        Self {
            command,
            config: place("XDG_CONFIG_HOME", ".config"),
            state: place("XDG_STATE_HOME", ".local/state"),
        }
    }

    fn unusable(&self, why: &(impl ToString + ?Sized)) -> SessionError {
        SessionError::Unusable {
            command: self.command,
            why: why.to_string(),
        }
    }

    fn read(&self, path: &Path) -> Result<Vec<u8>, SessionError> {
        std::fs::read(path).map_err(|err| match err.kind() {
            std::io::ErrorKind::NotFound => SessionError::NotLoggedIn(self.command),
            _ => self.unusable(&format!("{}: {err}", path.display())),
        })
    }

    fn settings<T: DeserializeOwned>(&self) -> Result<T, SessionError> {
        let bytes = self.read(&self.config.join("config.json"))?;
        // The parser's message can quote a value, so only say where.
        serde_json::from_slice(&bytes).map_err(|err| {
            self.unusable(&format!(
                "config.json, line {}: not as expected",
                err.line()
            ))
        })
    }

    fn key(&self) -> Result<String, SessionError> {
        String::from_utf8(self.read(&self.state.join("key"))?)
            .map(|key| key.trim().to_owned())
            .map_err(|_| self.unusable("its key is not text"))
    }

    #[cfg(not(target_os = "macos"))]
    fn no_keychain(&self) -> SessionError {
        self.unusable("it names the macOS Keychain, which this system does not have")
    }
}

fn env(name: &str) -> Option<PathBuf> {
    std::env::var_os(name)
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
}

/// A Garmin client on the `connectstack` command's session.
///
/// # Errors
///
/// [`SessionError`] if there is none, or it cannot be read. Nothing is
/// requested yet.
pub fn garmin() -> Result<connectstack::Client, SessionError> {
    use connectstack::store::{EncryptedFileStore, EncryptionKey};

    let login = Login::of("connectstack", "CONNECTSTACK_HOME")?;
    let settings: GarminSettings = login.settings()?;
    let identity = login.read(&login.config.join("identity.json"))?;
    let identity =
        connectstack::AppIdentity::from_json(&identity).map_err(|err| login.unusable(&err))?;
    let builder = connectstack::Client::builder(identity);
    let builder = match settings.store {
        Kept::Encrypted => {
            let key = EncryptionKey::from_base64(&login.key()?.into())
                .map_err(|err| login.unusable(&err))?;
            builder.token_store(EncryptedFileStore::new(
                login.state.join("session.enc"),
                key,
            ))
        }
        #[cfg(target_os = "macos")]
        Kept::Keychain => builder.token_store(connectstack::store::KeychainStore::new(
            "connectstack session",
            &settings.username,
            &login.state,
        )),
        #[cfg(not(target_os = "macos"))]
        Kept::Keychain => return Err(login.no_keychain()),
    };
    builder.build().map_err(|err| login.unusable(&err))
}

/// A Peloton client on the `spinstack` command's session.
///
/// # Errors
///
/// As [`garmin`].
pub fn peloton() -> Result<spinstack::Client, SessionError> {
    use spinstack::store::{EncryptedFileStore, EncryptionKey};

    let login = Login::of("spinstack", "SPINSTACK_HOME")?;
    let settings: PelotonSettings = login.settings()?;
    let mut auth = spinstack::auth::AuthConfig::new(&settings.client_id, &settings.user_agent);
    if let Some(value) = &settings.auth0_client {
        auth = auth.with_auth0_client(value);
    }
    let builder = spinstack::Client::builder(auth);
    let builder = match settings.store {
        Kept::Encrypted => {
            let key = EncryptionKey::from_base64(&login.key()?.into())
                .map_err(|err| login.unusable(&err))?;
            builder.token_store(EncryptedFileStore::new(login.state.join("tokens.enc"), key))
        }
        #[cfg(target_os = "macos")]
        Kept::Keychain => builder.token_store(spinstack::store::KeychainStore::new(
            "spinstack tokens",
            &settings.username,
            &login.state,
        )),
        #[cfg(not(target_os = "macos"))]
        Kept::Keychain => return Err(login.no_keychain()),
    };
    builder.build().map_err(|err| login.unusable(&err))
}
