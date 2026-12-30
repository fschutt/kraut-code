//! OS keyring credential storage for Kraut Code provider API keys.
//!
//! Uses service name `"kraut-code"` with the canonical provider id as the entry account name.

use keyring::{Entry, Error as KeyringError};

const SERVICE_NAME: &str = "kraut-code";

/// Store an API key for `provider` in the OS keyring.
pub fn set_api_key(provider: &str, key: &str) -> Result<(), String> {
    let provider = provider.trim();
    if provider.is_empty() {
        return Err("provider id cannot be empty".to_string());
    }
    let key = key.trim();
    if key.is_empty() {
        return Err("API key cannot be empty".to_string());
    }
    let entry = Entry::new(SERVICE_NAME, provider).map_err(|e| e.to_string())?;
    entry.set_password(key).map_err(|e| e.to_string())
}

/// Retrieve an API key for `provider` from the OS keyring.
///
/// Returns `None` cleanly if the entry is missing, empty, or the keyring is unavailable.
pub fn get_api_key(provider: &str) -> Option<String> {
    let provider = provider.trim();
    if provider.is_empty() {
        return None;
    }
    let entry = Entry::new(SERVICE_NAME, provider).ok()?;
    match entry.get_password() {
        Ok(value) => {
            let trimmed = value.trim();
            if trimmed.is_empty() {
                None
            } else {
                Some(trimmed.to_string())
            }
        }
        Err(_) => None,
    }
}

/// Delete the stored API key for `provider` from the OS keyring.
///
/// Deleting a missing entry succeeds as a no-op.
pub fn delete_api_key(provider: &str) -> Result<(), String> {
    let provider = provider.trim();
    if provider.is_empty() {
        return Err("provider id cannot be empty".to_string());
    }
    let entry = Entry::new(SERVICE_NAME, provider).map_err(|e| e.to_string())?;
    match entry.delete_credential() {
        Ok(()) | Err(KeyringError::NoEntry) => Ok(()),
        Err(e) => Err(e.to_string()),
    }
}

/// Return the subset of `candidates` that currently have a non-empty entry in the OS keyring,
/// without returning any secret values.
pub fn list_configured_providers(candidates: &[&str]) -> Vec<String> {
    candidates
        .iter()
        .filter(|id| get_api_key(id).is_some())
        .map(|id| (*id).to_string())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    #[test]
    fn get_api_key_returns_none_for_nonexistent_provider() {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let id = format!("__kraut_nonexistent_{}_{}", std::process::id(), nanos);
        assert_eq!(get_api_key(&id), None);
        assert!(list_configured_providers(&[id.as_str()]).is_empty());
    }
}
