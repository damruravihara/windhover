//! Passwords and sign-in tokens live in the operating system's credential
//! store (Windows Credential Manager), never in the database.

use crate::error::{AppError, AppResult};
use crate::legacy::OLD_ID;
use std::sync::{Mutex, MutexGuard};

const SERVICE: &str = "desktop.windhover.mail";
/// Windows limits one credential to 2560 bytes and stores text as UTF-16.
/// Microsoft refresh tokens can be longer, so long secrets are split.
const CHUNK: usize = 1000;

/// Windows reports success but can lose a change when two threads use the store
/// at once, so a removed sign-in could stay behind. Every access takes a turn.
static STORE: Mutex<()> = Mutex::new(());

fn turn() -> MutexGuard<'static, ()> {
    STORE
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn entry(service: &str, key: &str) -> AppResult<keyring::Entry> {
    keyring::Entry::new(service, key).map_err(|error| {
        AppError::Credentials(format!(
            "Windows Credential Manager could not be opened: {error}"
        ))
    })
}

fn set(key: &str, value: &str) -> AppResult<()> {
    let _turn = turn();
    entry(SERVICE, key)?
        .set_password(value)
        .map_err(|error| AppError::Credentials(format!("The sign-in could not be saved: {error}")))
}

fn read(service: &str, key: &str) -> AppResult<keyring::Result<String>> {
    let _turn = turn();
    Ok(entry(service, key)?.get_password())
}

fn get(key: &str) -> AppResult<String> {
    let found = read(SERVICE, key)?;
    if matches!(found, Err(keyring::Error::NoEntry)) {
        // Saved before the app was renamed.
        if let Ok(value) = read(OLD_ID, key)? {
            set(key, &value)?;
            return Ok(value);
        }
    }
    found.map_err(|error| {
        AppError::Credentials(format!(
            "No saved sign-in was found for this account: {error}"
        ))
    })
}

fn delete(key: &str) -> AppResult<()> {
    let _turn = turn();
    for service in [OLD_ID, SERVICE] {
        match entry(service, key)?.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => {}
            Err(error) => {
                return Err(AppError::Credentials(format!(
                    "The saved sign-in could not be removed: {error}"
                )))
            }
        }
    }
    Ok(())
}

pub fn save_password(account_id: &str, password: &str) -> AppResult<()> {
    set(account_id, password)
}

pub fn load_password(account_id: &str) -> AppResult<String> {
    get(account_id)
}

fn chunk_key(account_id: &str, index: usize) -> String {
    format!("{account_id}.{index}")
}

fn chunk_count(account_id: &str) -> Option<usize> {
    get(account_id).ok()?.strip_prefix("chunks:")?.parse().ok()
}

pub fn save_long_secret(account_id: &str, secret: &str) -> AppResult<()> {
    let previous = chunk_count(account_id).unwrap_or(0);
    let characters: Vec<char> = secret.chars().collect();
    let mut count = 0;
    for chunk in characters.chunks(CHUNK) {
        set(
            &chunk_key(account_id, count),
            &chunk.iter().collect::<String>(),
        )?;
        count += 1;
    }
    set(account_id, &format!("chunks:{count}"))?;
    for index in count..previous {
        delete(&chunk_key(account_id, index))?;
    }
    Ok(())
}

pub fn load_long_secret(account_id: &str) -> AppResult<String> {
    let count = chunk_count(account_id).ok_or_else(|| {
        AppError::Credentials("No saved sign-in was found. Sign in again.".into())
    })?;
    (0..count)
        .map(|index| get(&chunk_key(account_id, index)))
        .collect()
}

/// Remove a password or a long secret, whichever the account has.
pub fn delete_secret(account_id: &str) -> AppResult<()> {
    for index in 0..chunk_count(account_id).unwrap_or(0) {
        delete(&chunk_key(account_id, index))?;
    }
    delete(account_id)
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;

    #[test]
    fn long_secrets_survive_the_windows_size_limit() {
        let id = format!("test-{}", uuid::Uuid::new_v4().simple());
        let long = "abcdefghij".repeat(420);
        save_long_secret(&id, &long).unwrap();
        assert_eq!(load_long_secret(&id).unwrap(), long);
        // A shorter replacement leaves no stale pieces behind.
        save_long_secret(&id, "short").unwrap();
        assert_eq!(load_long_secret(&id).unwrap(), "short");
        assert!(get(&chunk_key(&id, 1)).is_err());
        delete_secret(&id).unwrap();
        assert!(load_long_secret(&id).is_err());
        assert!(get(&chunk_key(&id, 0)).is_err());
    }

    #[test]
    fn sign_ins_from_before_the_rename_are_found_and_fully_removed() {
        let id = format!("test-{}", uuid::Uuid::new_v4().simple());
        let save_old = |key: &str, value: &str| {
            let _turn = turn();
            entry(OLD_ID, key).unwrap().set_password(value).unwrap();
        };
        save_old(&id, "chunks:2");
        save_old(&chunk_key(&id, 0), "first-");
        save_old(&chunk_key(&id, 1), "second");
        assert_eq!(load_long_secret(&id).unwrap(), "first-second");
        // Now stored under the new name as well.
        let copied = read(SERVICE, &chunk_key(&id, 1)).unwrap();
        assert_eq!(copied.unwrap(), "second");
        delete_secret(&id).unwrap();
        for key in [id.clone(), chunk_key(&id, 0), chunk_key(&id, 1)] {
            assert!(read(OLD_ID, &key).unwrap().is_err());
        }
        assert!(load_long_secret(&id).is_err());
    }

    #[test]
    fn removals_last_when_several_accounts_are_busy() {
        let ids: Vec<String> = (0..4)
            .map(|_| format!("test-{}", uuid::Uuid::new_v4().simple()))
            .collect();
        std::thread::scope(|scope| {
            for id in &ids {
                scope.spawn(move || {
                    save_long_secret(id, &"x".repeat(CHUNK * 4)).unwrap();
                    delete_secret(id).unwrap();
                });
            }
        });
        // This process would not notice a lost removal, so ask Windows from another.
        let listed = std::process::Command::new("cmdkey")
            .arg("/list")
            .output()
            .unwrap();
        let listed = String::from_utf8_lossy(&listed.stdout);
        assert!(listed.contains("Target:"));
        let left = ids.iter().filter(|id| listed.contains(id.as_str())).count();
        assert_eq!(left, 0, "accounts with something left behind");
    }
}
