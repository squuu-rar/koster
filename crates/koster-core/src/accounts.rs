use std::fs;
use std::io::ErrorKind;

use md5::{Digest, Md5};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::error::{KosterError, Result};
use crate::fs_util::write_json_atomic_private;
use crate::paths::KosterPaths;

/// Authentication provider type for a launcher account.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum AccountKind {
    Offline,
    ElyBy {
        access_token: Option<String>,
        client_token: String,
    },
    Microsoft {
        msa_refresh_token: String,
        mc_access_token: String,
        expires_at_unix: u64,
        #[serde(default)]
        official_skin_url: Option<String>,
    },
}

/// Minecraft player arm geometry model.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SkinModel {
    #[default]
    Classic,
    Slim,
}

/// Stored Minecraft user account entry.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Account {
    pub id: Uuid,
    pub username: String,
    pub mc_uuid: Uuid,
    pub kind: AccountKind,
    /// Optional local custom skin PNG filename inside `<data_dir>/skins/`.
    #[serde(default)]
    pub skin_file: Option<String>,
    /// Selected arm model (`classic` 4px Steve or `slim` 3px Alex).
    #[serde(default)]
    pub skin_model: SkinModel,
}

/// Computes the exact Minecraft Java Edition offline player UUID.
///
/// Matches Java's `UUID.nameUUIDFromBytes(("OfflinePlayer:" + username).getBytes(UTF_8))`:
/// raw MD5 without a UUID namespace, then version 3 and RFC 4122 variant bits applied.
pub fn offline_minecraft_uuid(username: &str) -> Uuid {
    let mut hasher = Md5::new();
    hasher.update(b"OfflinePlayer:");
    hasher.update(username.as_bytes());
    let digest: [u8; 16] = hasher.finalize().into();
    uuid::Builder::from_md5_bytes(digest).into_uuid()
}

/// Validates a Minecraft username: 3..=16 characters matching `[A-Za-z0-9_]`.
pub fn validate_username(username: &str) -> Result<()> {
    let len = username.len();
    if !(3..=16).contains(&len) {
        return Err(KosterError::InvalidName(format!(
            "Username '{username}' must be between 3 and 16 characters long"
        )));
    }
    if !username
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || b == b'_')
    {
        return Err(KosterError::InvalidName(format!(
            "Username '{username}' may only contain ASCII letters, digits, and underscores"
        )));
    }
    Ok(())
}

/// Persistent store for user accounts.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct AccountStore {
    pub accounts: Vec<Account>,
}

impl AccountStore {
    /// Loads the account store from disk, returning an empty store if the file does not exist.
    pub fn load(paths: &KosterPaths) -> Result<Self> {
        let path = paths.accounts_file();
        match fs::read(&path) {
            Ok(bytes) => {
                let store: Self = serde_json::from_slice(&bytes)?;
                Ok(store)
            }
            Err(err) if err.kind() == ErrorKind::NotFound => Ok(Self::default()),
            Err(err) => Err(err.into()),
        }
    }

    /// Saves the account store atomically to disk with private permissions (`0o600` on Unix).
    pub fn save(&self, paths: &KosterPaths) -> Result<()> {
        write_json_atomic_private(&paths.accounts_file(), self)
    }

    /// Validates a Minecraft username (3..=16 `[A-Za-z0-9_]`).
    pub fn validate_username(username: &str) -> Result<()> {
        validate_username(username)
    }

    /// Adds a new offline account and returns a reference to it.
    pub fn add_offline(&mut self, username: &str) -> Result<&Account> {
        let trimmed = username.trim();
        validate_username(trimmed)?;

        let duplicate = self.accounts.iter().any(|acc| {
            matches!(acc.kind, AccountKind::Offline)
                && acc.username.eq_ignore_ascii_case(trimmed)
        });
        if duplicate {
            return Err(KosterError::InvalidName(format!(
                "Offline account '{trimmed}' already exists"
            )));
        }

        let account = Account {
            id: Uuid::new_v4(),
            username: trimmed.to_string(),
            mc_uuid: offline_minecraft_uuid(trimmed),
            kind: AccountKind::Offline,
            skin_file: None,
            skin_model: SkinModel::Classic,
        };
        self.accounts.push(account);
        self.accounts.last().ok_or_else(|| {
            KosterError::InvalidConfig("Account vector unexpectedly empty after push".to_string())
        })
    }

    /// Adds an Ely.by placeholder account (real HTTP login & authlib-injector land in Sprint 2).
    pub fn add_elyby_placeholder(&mut self, username: &str) -> Result<&Account> {
        let trimmed = username.trim();
        validate_username(trimmed)?;

        let duplicate = self.accounts.iter().any(|acc| {
            matches!(acc.kind, AccountKind::ElyBy { .. })
                && acc.username.eq_ignore_ascii_case(trimmed)
        });
        if duplicate {
            return Err(KosterError::InvalidName(format!(
                "Ely.by account '{trimmed}' already exists"
            )));
        }

        let account = Account {
            id: Uuid::new_v4(),
            username: trimmed.to_string(),
            mc_uuid: offline_minecraft_uuid(trimmed),
            kind: AccountKind::ElyBy {
                access_token: None,
                client_token: Uuid::new_v4().to_string(),
            },
            skin_file: None,
            skin_model: SkinModel::Classic,
        };
        self.accounts.push(account);
        self.accounts.last().ok_or_else(|| {
            KosterError::InvalidConfig("Account vector unexpectedly empty after push".to_string())
        })
    }

    /// Inserts or updates an authenticated Ely.by account (matched by `mc_uuid` or username).
    pub fn upsert_elyby(&mut self, account: Account) -> Uuid {
        if let Some(existing) = self.accounts.iter_mut().find(|acc| {
            matches!(acc.kind, AccountKind::ElyBy { .. })
                && (acc.mc_uuid == account.mc_uuid
                    || acc.username.eq_ignore_ascii_case(&account.username))
        }) {
            let kept_id = existing.id;
            existing.username = account.username;
            existing.mc_uuid = account.mc_uuid;
            existing.kind = account.kind;
            return kept_id;
        }

        let new_id = account.id;
        self.accounts.push(account);
        new_id
    }

    /// Inserts or updates a licensed Microsoft account (matched by `mc_uuid`),
    /// preserving any local custom `skin_file` / `skin_model` settings.
    pub fn upsert_microsoft(
        &mut self,
        username: String,
        mc_uuid: Uuid,
        msa_refresh_token: String,
        mc_access_token: String,
        expires_at_unix: u64,
        official_skin_url: Option<String>,
    ) -> &Account {
        if let Some(idx) = self.accounts.iter().position(|acc| {
            matches!(acc.kind, AccountKind::Microsoft { .. }) && acc.mc_uuid == mc_uuid
        }) {
            let existing = &mut self.accounts[idx];
            existing.username = username;
            existing.kind = AccountKind::Microsoft {
                msa_refresh_token,
                mc_access_token,
                expires_at_unix,
                official_skin_url,
            };
            return &self.accounts[idx];
        }

        let idx = self.accounts.len();
        self.accounts.push(Account {
            id: Uuid::new_v4(),
            username,
            mc_uuid,
            kind: AccountKind::Microsoft {
                msa_refresh_token,
                mc_access_token,
                expires_at_unix,
                official_skin_url,
            },
            skin_file: None,
            skin_model: SkinModel::Classic,
        });
        &self.accounts[idx]
    }

    /// Removes an account by its internal `id`.
    pub fn remove(&mut self, id: Uuid) -> Result<Account> {
        let Some(idx) = self.accounts.iter().position(|acc| acc.id == id) else {
            return Err(KosterError::AccountNotFound(id));
        };
        Ok(self.accounts.remove(idx))
    }

    /// Finds an account by its internal `id`.
    pub fn get(&self, id: Uuid) -> Option<&Account> {
        self.accounts.iter().find(|acc| acc.id == id)
    }

    /// Finds a mutable reference to an account by its internal `id`.
    pub fn get_mut(&mut self, id: Uuid) -> Option<&mut Account> {
        self.accounts.iter_mut().find(|acc| acc.id == id)
    }

    /// Lists all stored accounts.
    pub fn list(&self) -> &[Account] {
        &self.accounts
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    #[test]
    fn offline_minecraft_uuid_matches_reference_vectors() {
        assert_eq!(
            offline_minecraft_uuid("Notch").to_string(),
            "b50ad385-829d-3141-a216-7e7d7539ba7f"
        );
        assert_eq!(
            offline_minecraft_uuid("Steve").to_string(),
            "5627dd98-e6be-3c21-b8a8-e92344183641"
        );
    }

    #[test]
    fn username_validation_enforces_minecraft_rules() {
        assert!(validate_username("Steve").is_ok());
        assert!(validate_username("Player_01").is_ok());
        assert!(validate_username("abc").is_ok());
        assert!(validate_username("1234567890123456").is_ok());

        assert!(validate_username("ab").is_err());
        assert!(validate_username("12345678901234567").is_err());
        assert!(validate_username("bad name").is_err());
        assert!(validate_username("Игрок").is_err());
        assert!(validate_username("bad-name").is_err());
    }

    #[test]
    fn account_store_crud_and_partial_json_defaults() {
        let tmp = tempdir().unwrap();
        let paths = KosterPaths::from_root(tmp.path().to_path_buf());

        // Empty when file doesn't exist
        let mut store = AccountStore::load(&paths).unwrap();
        assert!(store.list().is_empty());

        let notch_id = store.add_offline("Notch").unwrap().id;
        let ely_id = store.add_elyby_placeholder("Steve").unwrap().id;
        assert_eq!(store.list().len(), 2);

        store.save(&paths).unwrap();
        let mut reloaded = AccountStore::load(&paths).unwrap();
        assert_eq!(reloaded.list().len(), 2);
        assert_eq!(
            reloaded.get(notch_id).unwrap().mc_uuid.to_string(),
            "b50ad385-829d-3141-a216-7e7d7539ba7f"
        );
        assert!(matches!(
            reloaded.get(ely_id).unwrap().kind,
            AccountKind::ElyBy {
                access_token: None,
                ..
            }
        ));

        reloaded.remove(notch_id).unwrap();
        assert_eq!(reloaded.list().len(), 1);
        assert!(matches!(
            reloaded.remove(notch_id),
            Err(KosterError::AccountNotFound(_))
        ));

        // Partial/empty JSON object falls back cleanly via #[serde(default)]
        fs::write(paths.accounts_file(), "{}").unwrap();
        let from_empty = AccountStore::load(&paths).unwrap();
        assert!(from_empty.list().is_empty());
    }

    #[cfg(unix)]
    #[test]
    fn accounts_save_uses_private_0600_permissions() {
        use std::os::unix::fs::PermissionsExt;

        let tmp = tempdir().unwrap();
        let paths = KosterPaths::from_root(tmp.path().to_path_buf());
        let mut store = AccountStore::default();
        store.add_offline("Steve").unwrap();
        store.save(&paths).unwrap();

        let mode = fs::metadata(paths.accounts_file())
            .unwrap()
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(mode, 0o600);
    }
}
