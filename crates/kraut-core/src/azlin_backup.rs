//! Encrypted session archive backup to Azlin Drive (S3-compatible), reusing `azlin-cloud-kit`
//! and `azlin-storage::sigv4` directly (zero duplicated signing or session code).
//!
//! Configuration layers:
//! - Session JSON: `AZLIN_SESSION_JSON` env var, else OS keyring account `azlin-drive-session`
//! - S3 endpoint: `AZLIN_S3_ENDPOINT` env var, else `~/.azlin/config.json` (`endpoints.s3`)
//! - Bucket: `AZLIN_S3_BUCKET` env var (required when uploading)

use azcloud_kit::session::AzlinSession;
use azul_storage::sigv4::{SigningParams, sha256_hex, sign};
use chrono::Utc;
use reqwest::Client;
use std::path::Path;

/// OS keyring account holding the serialized `azlin-cloud-kit` [`AzlinSession`] JSON.
pub const KEYRING_AZLIN_SESSION: &str = "azlin-drive-session";

/// Status summary for Azlin Drive archive backups.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AzlinBackupStatus {
    pub has_session: bool,
    pub drive_id: Option<String>,
    pub needs_refresh: bool,
    pub endpoint: Option<String>,
    pub bucket: Option<String>,
}

/// Loads an [`AzlinSession`] from `AZLIN_SESSION_JSON` or the OS keyring.
pub fn load_azlin_session() -> Result<AzlinSession, String> {
    let raw = std::env::var("AZLIN_SESSION_JSON")
        .ok()
        .filter(|s| !s.trim().is_empty())
        .or_else(|| kraut_config::keyring_store::get_named_secret(KEYRING_AZLIN_SESSION))
        .ok_or_else(|| {
            format!(
                "no Azlin Drive session found (set AZLIN_SESSION_JSON or store keyring entry '{KEYRING_AZLIN_SESSION}')"
            )
        })?;
    AzlinSession::from_keyring_secret(&raw).map_err(|e| format!("invalid Azlin session: {e}"))
}

/// Resolves the Azlin S3 endpoint from `AZLIN_S3_ENDPOINT` or `~/.azlin/config.json`.
pub fn resolve_azlin_s3_endpoint() -> Option<String> {
    if let Ok(v) = std::env::var("AZLIN_S3_ENDPOINT") {
        let trimmed = v.trim();
        if !trimmed.is_empty() {
            return Some(trimmed.trim_end_matches('/').to_string());
        }
    }
    let path = dirs::home_dir()?.join(".azlin").join("config.json");
    let raw = std::fs::read_to_string(path).ok()?;
    let val: serde_json::Value = serde_json::from_str(&raw).ok()?;
    val.get("endpoints")?
        .get("s3")?
        .as_str()
        .map(|s| s.trim().trim_end_matches('/').to_string())
        .filter(|s| !s.is_empty())
}

/// Resolves the target bucket from `AZLIN_S3_BUCKET`.
pub fn resolve_azlin_bucket() -> Option<String> {
    std::env::var("AZLIN_S3_BUCKET")
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
}

/// Returns a non-failing status snapshot for CLI/TUI/GUI displays.
pub fn azlin_backup_status() -> AzlinBackupStatus {
    let now = u64::try_from(Utc::now().timestamp().max(0)).unwrap_or(0);
    match load_azlin_session() {
        Ok(session) => AzlinBackupStatus {
            has_session: true,
            drive_id: Some(session.drive_id.clone()),
            needs_refresh: session.needs_refresh(now),
            endpoint: resolve_azlin_s3_endpoint(),
            bucket: resolve_azlin_bucket(),
        },
        Err(_) => AzlinBackupStatus {
            has_session: false,
            drive_id: None,
            needs_refresh: false,
            endpoint: resolve_azlin_s3_endpoint(),
            bucket: resolve_azlin_bucket(),
        },
    }
}

/// Uploads a local `.zip` archive to an Azlin S3 drive via path-style SigV4 `PUT`.
pub async fn upload_archive_to_azlin_drive(
    archive_path: &Path,
    bucket: &str,
    prefix: &str,
    endpoint: &str,
    region: &str,
    session: &AzlinSession,
) -> Result<String, String> {
    let now = u64::try_from(Utc::now().timestamp().max(0)).unwrap_or(0);
    if session.needs_refresh(now) {
        return Err("Azlin Drive credentials need refresh before upload".to_string());
    }
    let bytes = std::fs::read(archive_path)
        .map_err(|e| format!("failed to read {}: {e}", archive_path.display()))?;
    let file_name = archive_path
        .file_name()
        .and_then(|n| n.to_str())
        .ok_or_else(|| "archive path missing valid UTF-8 filename".to_string())?;
    let clean_prefix = prefix.trim_matches('/');
    let key = if clean_prefix.is_empty() {
        file_name.to_string()
    } else {
        format!("{clean_prefix}/{file_name}")
    };
    let clean_endpoint = endpoint.trim_end_matches('/');
    let host = clean_endpoint
        .strip_prefix("https://")
        .or_else(|| clean_endpoint.strip_prefix("http://"))
        .and_then(|rest| rest.split('/').next())
        .ok_or_else(|| format!("invalid S3 endpoint URL: {endpoint}"))?;
    let canonical_uri = format!("/{bucket}/{key}");
    let url = format!("{clean_endpoint}{canonical_uri}");
    let payload_hash = sha256_hex(&bytes);
    let amz_date = Utc::now().format("%Y%m%dT%H%M%SZ").to_string();

    let creds = session.credentials();
    let mut sign_headers = vec![
        ("host".to_string(), host.to_string()),
        ("content-type".to_string(), "application/zip".to_string()),
        ("x-amz-date".to_string(), amz_date.clone()),
        ("x-amz-content-sha256".to_string(), payload_hash.clone()),
    ];
    if let Some(ref tok) = creds.session_token {
        sign_headers.push(("x-amz-security-token".to_string(), tok.clone()));
    }
    let signed = sign(
        &SigningParams {
            access_key_id: &creds.access_key_id,
            secret_access_key: &creds.secret_access_key,
            region,
            service: "s3",
            amz_date: &amz_date,
        },
        "PUT",
        &canonical_uri,
        &[],
        &sign_headers,
        &payload_hash,
    );

    crate::ensure_tls_provider();
    let mut req = Client::new()
        .put(&url)
        .header("content-type", "application/zip")
        .header("x-amz-date", amz_date)
        .header("x-amz-content-sha256", payload_hash)
        .header("authorization", signed.authorization);
    if let Some(ref tok) = creds.session_token {
        req = req.header("x-amz-security-token", tok.as_str());
    }
    let resp = req
        .body(bytes)
        .send()
        .await
        .map_err(|e| format!("Azlin Drive upload failed: {e}"))?;
    if !resp.status().is_success() {
        let st = resp.status();
        let body = resp.text().await.unwrap_or_default();
        return Err(format!("Azlin Drive PUT returned {st}: {body}"));
    }
    Ok(url)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_azlin_session_via_azcloud_kit_and_signs_s3_put() {
        let json = r#"{
            "drive_id": "drv-123",
            "drive_token": "tok-abc",
            "access_key_id": "AKIA_AZLIN",
            "secret_access_key": "SECRET_AZLIN"
        }"#;
        let sess = AzlinSession::from_keyring_secret(json).expect("parse session");
        assert_eq!(sess.drive_id, "drv-123");
        let creds = sess.credentials();
        assert_eq!(creds.access_key_id, "AKIA_AZLIN");
        let hash = sha256_hex(b"zipbytes");
        let signed = sign(
            &SigningParams {
                access_key_id: &creds.access_key_id,
                secret_access_key: &creds.secret_access_key,
                region: "auto",
                service: "s3",
                amz_date: "20261231T020000Z",
            },
            "PUT",
            "/my-bucket/kraut-archives/test.zip",
            &[],
            &[
                ("host".into(), "s3.azlin.io".into()),
                ("x-amz-date".into(), "20261231T020000Z".into()),
                ("x-amz-content-sha256".into(), hash.clone()),
            ],
            &hash,
        );
        assert!(signed.authorization.contains("Credential=AKIA_AZLIN/"));
        assert!(signed.authorization.contains("/s3/aws4_request"));
    }
}
