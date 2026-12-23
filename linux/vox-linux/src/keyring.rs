//! The app password in the desktop keyring: the Secret Service through `oo7` (in a Flatpak, the Secret portal).
//!
//! Sessions without a keyring (a headless lab session, a minimal window manager) set `VOX_NUBIS_CREDENTIAL_FILE`:
//! the credential is then a file readable only by its owner (mode 0600), refused when anyone else can read it
//! (SECURITY.md).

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
        return store_file(&path, credentials);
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
        return load_file(&path);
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

fn store_file(path: &Path, credentials: &Credentials) -> Result<(), KeyringError> {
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
    file.write_all(encode(credentials).as_bytes())?;
    file.sync_all()?;
    std::fs::rename(&temporary, path)?;
    Ok(())
}

fn load_file(path: &Path) -> Result<Option<Credentials>, KeyringError> {
    use std::os::unix::fs::PermissionsExt;
    let metadata = match std::fs::metadata(path) {
        Ok(metadata) => metadata,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error.into()),
    };
    if metadata.permissions().mode() & 0o077 != 0 {
        return Err(KeyringError::Exposed(path.to_path_buf()));
    }
    Ok(decode(&std::fs::read(path)?))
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
}
