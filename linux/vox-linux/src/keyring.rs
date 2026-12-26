//! The app password in the desktop keyring: the Secret Service through `oo7` (in a Flatpak, the Secret portal).
//!
//! Sessions without a keyring (a headless lab session, a minimal window manager) set `VOX_NUBIS_CREDENTIAL_FILE`:
//! the credentials are then a file readable only by its owner (mode 0600), refused when anyone else can read it
//! (SECURITY.md). It holds each account's by its key (`{"accounts": {"<key>": {...}}}`); a file with one credential
//! alone (written before more than one account, or by hand for a lab run) is the credential of any account without
//! one of its own.

use std::path::{Path, PathBuf};
use vox_core::talk_api::Credentials;

#[derive(Debug, thiserror::Error)]
pub enum KeyringError {
    #[error("no keyring is available: {0}")]
    Unavailable(String),
    #[error("the keyring refused: {0}")]
    Failed(String),
    #[error("the credential file {0} can be read by others; it must be mode 0600")]
    Exposed(PathBuf),
    #[error("the credential file: {0}")]
    File(#[from] std::io::Error),
}

fn attributes(account_key: &str) -> [(&'static str, &str); 2] {
    [("application", vox_core::product::APP_ID), ("account", account_key)]
}

fn classify(error: oo7::Error) -> KeyringError {
    match error {
        oo7::Error::DBus(oo7::dbus::Error::ZBus(error)) => KeyringError::Unavailable(error.to_string()),
        other => KeyringError::Failed(other.to_string()),
    }
}

/// The credential file, when one is set.
pub fn credential_file() -> Option<PathBuf> {
    std::env::var_os("VOX_NUBIS_CREDENTIAL_FILE").map(PathBuf::from)
}

fn encode(credentials: &Credentials) -> String {
    serde_json::json!({ "loginName": credentials.login_name, "appPassword": credentials.app_password }).to_string()
}

fn decode(secret: &[u8]) -> Option<Credentials> {
    let value: serde_json::Value = serde_json::from_slice(secret).ok()?;
    Some(Credentials {
        login_name: value.get("loginName")?.as_str()?.to_string(),
        app_password: value.get("appPassword")?.as_str()?.to_string(),
    })
}

/// Keeps the credential for an account (replacing one kept before).
pub async fn store(account_key: &str, credentials: &Credentials) -> Result<(), KeyringError> {
    if let Some(path) = credential_file() {
        let mut kept = load_all(&path)?;
        // The account signed in again: the credential kept alone was its old one.
        if kept.get("").is_some_and(|alone| alone.login_name == credentials.login_name) {
            kept.remove("");
        }
        kept.insert(account_key.to_string(), credentials.clone());
        return store_all(&path, &kept);
    }
    let keyring = oo7::Keyring::new().await.map_err(classify)?;
    keyring
        .create_item(&format!("{}: {account_key}", vox_core::product::NAME), &attributes(account_key), encode(credentials), true)
        .await
        .map_err(classify)
}

/// The credential kept for an account, if any.
pub async fn load(account_key: &str) -> Result<Option<Credentials>, KeyringError> {
    if let Some(path) = credential_file() {
        let mut kept = load_all(&path)?;
        return Ok(kept.remove(account_key).or_else(|| kept.remove("")));
    }
    let keyring = oo7::Keyring::new().await.map_err(classify)?;
    let items = keyring.search_items(&attributes(account_key)).await.map_err(classify)?;
    for item in items {
        let secret = item.secret().await.map_err(classify)?;
        if let Some(credentials) = decode(&secret) {
            return Ok(Some(credentials));
        }
    }
    Ok(None)
}

/// Forgets the credential (signing out).
pub async fn remove(account_key: &str) -> Result<(), KeyringError> {
    if let Some(path) = credential_file() {
        let mut kept = load_all(&path)?;
        if kept.remove(account_key).is_none() {
            kept.remove("");
        }
        if !kept.is_empty() {
            return store_all(&path, &kept);
        }
        return match std::fs::remove_file(path) {
            Err(error) if error.kind() != std::io::ErrorKind::NotFound => Err(error.into()),
            _ => Ok(()),
        };
    }
    let keyring = oo7::Keyring::new().await.map_err(classify)?;
    keyring.delete(&attributes(account_key)).await.map_err(classify)
}

/// The keyring (or the credential file) as the core's credential store, which the account's driver keeps the
/// credential in (`vox_core::driver`).
pub struct Keyring;

#[async_trait::async_trait]
impl vox_core::account::CredentialStore for Keyring {
    async fn save(&self, account_key: &str, credentials: &Credentials) -> Result<(), String> {
        store(account_key, credentials).await.map_err(|error| error.to_string())
    }

    async fn load(&self, account_key: &str) -> Result<Option<Credentials>, String> {
        load(account_key).await.map_err(|error| error.to_string())
    }

    async fn delete(&self, account_key: &str) -> Result<(), String> {
        remove(account_key).await.map_err(|error| error.to_string())
    }
}

/// Every credential in the file by account key, the one kept alone under "" (module docs).
fn load_all(path: &Path) -> Result<std::collections::BTreeMap<String, Credentials>, KeyringError> {
    let Some(secret) = read_file(path)? else { return Ok(Default::default()) };
    if let Some(alone) = decode(&secret) {
        return Ok([(String::new(), alone)].into());
    }
    let value: serde_json::Value = serde_json::from_slice(&secret).unwrap_or_default();
    let accounts = value.get("accounts").and_then(serde_json::Value::as_object).cloned().unwrap_or_default();
    Ok(accounts.into_iter().filter_map(|(key, value)| Some((key, decode(value.to_string().as_bytes())?))).collect())
}

fn store_all(path: &Path, kept: &std::collections::BTreeMap<String, Credentials>) -> Result<(), KeyringError> {
    let accounts: serde_json::Map<String, serde_json::Value> =
        kept.iter().map(|(key, credentials)| (key.clone(), serde_json::from_str(&encode(credentials)).unwrap_or_default())).collect();
    write_file(path, &serde_json::json!({ "accounts": accounts }).to_string())
}

#[cfg(test)]
fn store_file(path: &Path, credentials: &Credentials) -> Result<(), KeyringError> {
    write_file(path, &encode(credentials))
}

fn write_file(path: &Path, text: &str) -> Result<(), KeyringError> {
    use std::io::Write;
    use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
    if let Some(parent) = path.parent() {
        std::fs::DirBuilder::new().recursive(true).mode(0o700).create(parent)?;
    }
    // A fresh file at 0600, renamed over the old one: never written into an existing file that others may read,
    // nor through a link someone placed there.
    let temporary = path.with_extension("partial");
    let _ = std::fs::remove_file(&temporary);
    let mut file = std::fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(&temporary)?;
    file.write_all(text.as_bytes())?;
    file.sync_all()?;
    std::fs::rename(&temporary, path)?;
    Ok(())
}

#[cfg(test)]
fn load_file(path: &Path) -> Result<Option<Credentials>, KeyringError> {
    Ok(read_file(path)?.and_then(|secret| decode(&secret)))
}

fn read_file(path: &Path) -> Result<Option<Vec<u8>>, KeyringError> {
    use std::os::unix::fs::PermissionsExt;
    let metadata = match std::fs::metadata(path) {
        Ok(metadata) => metadata,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error.into()),
    };
    if metadata.permissions().mode() & 0o077 != 0 {
        return Err(KeyringError::Exposed(path.to_path_buf()));
    }
    Ok(Some(std::fs::read(path)?))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_file_keeps_the_credential_private() {
        use std::os::unix::fs::PermissionsExt;
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("credential");
        let credentials = Credentials { login_name: "alice".into(), app_password: "secret".into() };
        store_file(&path, &credentials).unwrap();
        assert_eq!(std::fs::metadata(&path).unwrap().permissions().mode() & 0o777, 0o600);
        assert_eq!(load_file(&path).unwrap(), Some(credentials.clone()));
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o644)).unwrap();
        assert!(matches!(load_file(&path), Err(KeyringError::Exposed(_))));
        // Storing again replaces the exposed file with a private one.
        store_file(&path, &credentials).unwrap();
        assert_eq!(std::fs::metadata(&path).unwrap().permissions().mode() & 0o777, 0o600);
        assert_eq!(load_file(&folder.path().join("missing")).unwrap(), None);
    }

    #[test]
    fn the_file_keeps_each_accounts_credential_and_one_kept_alone_is_the_first_accounts() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("credential");
        let ann = Credentials { login_name: "ann".into(), app_password: "one".into() };
        let ben = Credentials { login_name: "ben".into(), app_password: "two".into() };
        // A file of one credential, as before more than one account: any account without its own reads it.
        store_file(&path, &ann).unwrap();
        let mut kept = load_all(&path).unwrap();
        assert_eq!(kept.remove(""), Some(ann.clone()));
        let mut kept = load_all(&path).unwrap();
        kept.insert("ben@other.example".into(), ben.clone());
        store_all(&path, &kept).unwrap();
        let kept = load_all(&path).unwrap();
        assert_eq!(kept.get("ben@other.example"), Some(&ben));
        assert_eq!(kept.get(""), Some(&ann), "the first account's stays where it was");
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(std::fs::metadata(&path).unwrap().permissions().mode() & 0o777, 0o600);
    }
}
