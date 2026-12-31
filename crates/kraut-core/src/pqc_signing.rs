//! Post-quantum release signing and verification powered by Azul's `azlin-crypto` crate.
//!
//! Uses **two-tier hybrid PQC signature sets** (exact same suites and `AZXSIG` binary wire format
//! as `../azul/libs/crypto`):
//! - **Root key — Suite 4 (`root-1024`)**: `Ed25519 + ML-DSA-87 + SLH-DSA-SHAKE-256s` (FIPS 204 + 205).
//!   Signs only key-appointment statements (`kraut-pqc-signing-key-v1|...`). Backed up in the OS
//!   Keychain (`keyring`) by default so signing uses system unlock / TouchID.
//! - **CI signing key — Suite 3 (`strong-1024`)**: `Ed25519 + ML-DSA-87` (FIPS 204).
//!   Signs release artifact digests (`sha256:<hex>`) and release statements
//!   (`kraut-pqc-release-v1|...`). Rotatable via a new root-signed statement with higher `generation`.

use crate::updater::{
    ReleaseStatement, SigningKeyStatement, UpdateState, VerifyExpect, compare_versions,
    sha384_file_hex,
};
use azul_crypto::Policy;
use azul_crypto::registry::{SUITE_ROOT_1024, SUITE_STRONG_1024};
use azul_crypto::rng::OsRng;
use azul_crypto::sig::{SigSet, SigningKeys, Verdict, VerifyKeys, sig_keygen, sign, verify};
use base64::Engine;
use serde::{Deserialize, Serialize};
use std::cmp::Ordering;
use std::path::Path;

/// Compiled-in hex public key bundles of **Suite 4 (`root-1024`)** PQC root keys.
/// Populate by running `kraut sign setup` and pasting `root.pub.hex`.
pub const PQC_ROOT_PUBLIC_KEYS: &[&str] = &[];

/// OS keyring account name holding the Suite 4 PQC root secret key hex.
pub const KEYRING_ROOT_ACCOUNT: &str = "pqc-root-key-suite4";

/// Domain separation strings bound into `AZXSIG` preimages.
pub const KEY_STATEMENT_DOMAIN: &str = "kraut-signing-key-statement v1";
pub const RELEASE_ARTIFACT_DOMAIN: &str = "kraut-release-artifact v1";
pub const RELEASE_STATEMENT_DOMAIN: &str = "kraut-release-statement v1";

/// Maximum clock skew allowed for `released=` timestamps.
const MAX_FUTURE_SKEW_SECS: u64 = 300;

/// Maximum serialized `AZXSIG` signature set bytes accepted (Suite 4 is 34,581 bytes).
const MAX_SIGSET_BYTES: usize = 128 * 1024;

/// Maximum JSON manifest bytes accepted.
const MAX_MANIFEST_BYTES: u64 = 1024 * 1024;

/// Top-level JSON manifest produced by `kraut sign release`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PqcReleaseManifest {
    pub latest: PqcSignedReleaseInfo,
}

/// Metadata and Base64-encoded `azlin-crypto` `AZXSIG` signature sets for one release artifact.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct PqcSignedReleaseInfo {
    pub version: String,
    pub download_url: String,
    pub digest: String,
    pub signature_b64: String,
    pub signing_key_statement: String,
    pub signing_key_statement_sig_b64: String,
    pub release_statement: String,
    pub release_statement_sig_b64: String,
}

impl PqcSignedReleaseInfo {
    pub fn has_complete_chain(&self) -> bool {
        !self.signature_b64.trim().is_empty()
            && !self.signing_key_statement.trim().is_empty()
            && !self.signing_key_statement_sig_b64.trim().is_empty()
            && !self.release_statement.trim().is_empty()
            && !self.release_statement_sig_b64.trim().is_empty()
    }
}

pub fn hex_encode_bytes(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        out.push_str(&format!("{b:02x}"));
    }
    out
}

pub fn hex_decode_bytes(text: &str) -> Result<Vec<u8>, String> {
    let s = text.trim();
    if s.is_empty() || !s.is_ascii() || s.len() % 2 != 0 {
        return Err("invalid hex string".into());
    }
    let mut out = Vec::with_capacity(s.len() / 2);
    for pair in s.as_bytes().chunks(2) {
        let hi = char::from(pair[0])
            .to_digit(16)
            .ok_or_else(|| "invalid hex digit".to_string())?;
        let lo = char::from(pair[1])
            .to_digit(16)
            .ok_or_else(|| "invalid hex digit".to_string())?;
        out.push(((hi << 4) | lo) as u8);
    }
    Ok(out)
}

/// Generates a **Suite 4 (`root-1024`)** root key pair: `Ed25519 + ML-DSA-87 + SLH-DSA-SHAKE-256s`.
pub fn generate_pqc_root_keypair() -> Result<(VerifyKeys, SigningKeys), String> {
    let mut rng = OsRng;
    sig_keygen(SUITE_ROOT_1024, &mut rng).map_err(|e| format!("root keygen failed: {e:?}"))
}

/// Generates a **Suite 3 (`strong-1024`)** CI signing key pair: `Ed25519 + ML-DSA-87`.
pub fn generate_pqc_signing_keypair() -> Result<(VerifyKeys, SigningKeys), String> {
    let mut rng = OsRng;
    sig_keygen(SUITE_STRONG_1024, &mut rng).map_err(|e| format!("signing keygen failed: {e:?}"))
}

/// Formats and signs a `kraut-pqc-signing-key-v1` statement with the **Suite 4** root key.
pub fn sign_pqc_key_statement(
    root_keys: &SigningKeys,
    signing_pub: &VerifyKeys,
    expires_unix: u64,
    generation: u64,
    now_unix: u64,
) -> Result<(String, String), String> {
    if root_keys.suite() != SUITE_ROOT_1024 {
        return Err("root key must be Suite 4 (root-1024: Ed25519 + ML-DSA-87 + SLH-DSA)".into());
    }
    if signing_pub.suite != SUITE_STRONG_1024 {
        return Err("signing key must be Suite 3 (strong-1024: Ed25519 + ML-DSA-87)".into());
    }
    let pub_hex = hex_encode_bytes(&signing_pub.to_bytes());
    let statement = format!(
        "kraut-pqc-signing-key-v1|suite=3|pubkey={pub_hex}|expires={expires_unix}|generation={generation}"
    );
    let policy = Policy::strongest().at(now_unix);
    let mut rng = OsRng;
    let sigset = sign(
        &policy,
        root_keys,
        KEY_STATEMENT_DOMAIN,
        statement.as_bytes(),
        &mut rng,
    )
    .map_err(|e| format!("sign key statement failed: {e:?}"))?;
    let sig_b64 = base64::engine::general_purpose::STANDARD.encode(sigset.to_bytes());
    Ok((statement, sig_b64))
}

/// Signs an artifact's SHA-256 digest and its `kraut-pqc-release-v1` statement with a **Suite 3** signing key.
#[allow(clippy::too_many_arguments)]
pub fn sign_pqc_release_artifact(
    signing_keys: &SigningKeys,
    key_statement: &str,
    key_statement_sig_b64: &str,
    artifact_path: &Path,
    app: &str,
    version: &str,
    platform: &str,
    download_url: &str,
    min_generation: u64,
    now_unix: u64,
) -> Result<PqcSignedReleaseInfo, String> {
    if signing_keys.suite() != SUITE_STRONG_1024 {
        return Err("signing key must be Suite 3 (strong-1024: Ed25519 + ML-DSA-87)".into());
    }
    let sha_hex = sha384_file_hex(artifact_path)
        .map_err(|e| format!("hash artifact {}: {e}", artifact_path.display()))?;
    let digest = format!("sha384:{sha_hex}");
    let policy = Policy::strongest().at(now_unix);
    let mut rng = OsRng;

    let art_sigset = sign(
        &policy,
        signing_keys,
        RELEASE_ARTIFACT_DOMAIN,
        digest.as_bytes(),
        &mut rng,
    )
    .map_err(|e| format!("sign artifact digest failed: {e:?}"))?;
    let sig_b64 = base64::engine::general_purpose::STANDARD.encode(art_sigset.to_bytes());

    let rel_statement = format!(
        "kraut-pqc-release-v1|app={app}|version={version}|platform={platform}|sha384={sha_hex}|released={now_unix}|min_generation={min_generation}"
    );
    let rel_sigset = sign(
        &policy,
        signing_keys,
        RELEASE_STATEMENT_DOMAIN,
        rel_statement.as_bytes(),
        &mut rng,
    )
    .map_err(|e| format!("sign release statement failed: {e:?}"))?;
    let rel_sig_b64 = base64::engine::general_purpose::STANDARD.encode(rel_sigset.to_bytes());

    Ok(PqcSignedReleaseInfo {
        version: version.to_string(),
        download_url: download_url.to_string(),
        digest,
        signature_b64: sig_b64,
        signing_key_statement: key_statement.to_string(),
        signing_key_statement_sig_b64: key_statement_sig_b64.to_string(),
        release_statement: rel_statement,
        release_statement_sig_b64: rel_sig_b64,
    })
}

fn parse_pqc_key_statement(statement: &str) -> Result<SigningKeyStatement, String> {
    let mut parts = statement.trim().split('|');
    if parts.next() != Some("kraut-pqc-signing-key-v1") {
        return Err("PQC signing-key statement: expected `kraut-pqc-signing-key-v1|...`".into());
    }
    let mut suite: Option<u16> = None;
    let mut pubkey = None;
    let mut expires_unix = None;
    let mut generation = None;
    for part in parts {
        if let Some(v) = part.strip_prefix("suite=") {
            suite = Some(v.parse::<u16>().map_err(|e| format!("suite: {e}"))?);
        } else if let Some(v) = part.strip_prefix("pubkey=") {
            pubkey = Some(v.to_string());
        } else if let Some(v) = part.strip_prefix("expires=") {
            expires_unix = Some(v.parse::<u64>().map_err(|e| format!("expires: {e}"))?);
        } else if let Some(v) = part.strip_prefix("generation=") {
            generation = Some(v.parse::<u64>().map_err(|e| format!("generation: {e}"))?);
        } else {
            return Err(format!("PQC signing-key statement: unknown field '{part}'"));
        }
    }
    if suite != Some(SUITE_STRONG_1024.0) {
        return Err(format!(
            "PQC signing-key statement must appoint Suite 3 (strong-1024), got {suite:?}"
        ));
    }
    Ok(SigningKeyStatement {
        pubkey_b64: pubkey.ok_or_else(|| "missing pubkey=".to_string())?,
        expires_unix: expires_unix.ok_or_else(|| "missing expires=".to_string())?,
        generation: generation.ok_or_else(|| "missing generation=".to_string())?,
    })
}

fn parse_pqc_release_statement(statement: &str) -> Result<ReleaseStatement, String> {
    let mut parts = statement.trim().split('|');
    if parts.next() != Some("kraut-pqc-release-v1") {
        return Err("PQC release statement: expected `kraut-pqc-release-v1|...`".into());
    }
    let mut app = None;
    let mut version = None;
    let mut platform = None;
    let mut sha256_hex = None;
    let mut released_unix = None;
    let mut min_generation = None;

    for part in parts {
        let Some((k, v)) = part.split_once('=') else {
            return Err(format!("PQC release statement: field '{part}' has no '='"));
        };
        let dup = || format!("PQC release statement: duplicate field '{k}'");
        match k {
            "app" => {
                if app.replace(v.to_string()).is_some() {
                    return Err(dup());
                }
            }
            "version" => {
                if version.replace(v.to_string()).is_some() {
                    return Err(dup());
                }
            }
            "platform" => {
                if platform.replace(v.to_string()).is_some() {
                    return Err(dup());
                }
            }
            "sha384" | "sha256" => {
                if sha256_hex.replace(v.to_ascii_lowercase()).is_some() {
                    return Err(dup());
                }
            }
            "released" => {
                let parsed = v.parse::<u64>().map_err(|e| format!("released: {e}"))?;
                if released_unix.replace(parsed).is_some() {
                    return Err(dup());
                }
            }
            "min_generation" => {
                let parsed = v
                    .parse::<u64>()
                    .map_err(|e| format!("min_generation: {e}"))?;
                if min_generation.replace(parsed).is_some() {
                    return Err(dup());
                }
            }
            other => return Err(format!("PQC release statement: unknown field '{other}'")),
        }
    }

    Ok(ReleaseStatement {
        app: app.ok_or_else(|| "missing app=".to_string())?,
        version: version.ok_or_else(|| "missing version=".to_string())?,
        platform: platform.ok_or_else(|| "missing platform=".to_string())?,
        sha256_hex: sha256_hex.ok_or_else(|| "missing sha384=".to_string())?,
        released_unix: released_unix.ok_or_else(|| "missing released=".to_string())?,
        min_generation: min_generation.ok_or_else(|| "missing min_generation=".to_string())?,
    })
}

fn decode_sigset(b64: &str, policy: &Policy) -> Result<SigSet, String> {
    let clean: String = b64.chars().filter(|c| !c.is_whitespace()).collect();
    let raw = base64::engine::general_purpose::STANDARD
        .decode(&clean)
        .map_err(|e| format!("base64 decode signature set: {e}"))?;
    if raw.len() > MAX_SIGSET_BYTES {
        return Err("signature set exceeds 128 KiB safety cap".into());
    }
    SigSet::from_bytes(&raw, &policy.limits).map_err(|e| format!("parse AZXSIG set: {e:?}"))
}

fn verify_with_any_pqc_root(
    policy: &Policy,
    roots_hex: &[&str],
    domain: &str,
    message: &[u8],
    sigset: &SigSet,
) -> Result<(), String> {
    if sigset.suite != SUITE_ROOT_1024 {
        return Err(format!(
            "root key statement must use Suite 4 (root-1024), got suite {}",
            sigset.suite.0
        ));
    }
    let mut last_err = String::from("no matching PQC root key");
    for root_hex in roots_hex {
        let bytes = match hex_decode_bytes(root_hex) {
            Ok(b) => b,
            Err(e) => {
                last_err = format!("invalid root public key hex: {e}");
                continue;
            }
        };
        let keys = match VerifyKeys::from_bytes(SUITE_ROOT_1024, &bytes) {
            Ok(k) => k,
            Err(e) => {
                last_err = format!("invalid Suite 4 root bundle: {e:?}");
                continue;
            }
        };
        match verify(policy, &keys, domain, message, sigset) {
            Verdict::Verified(v) if v.suite == SUITE_ROOT_1024 && v.post_quantum => {
                return Ok(());
            }
            Verdict::Verified(_) => {
                last_err = "verified without required post-quantum Suite 4".into();
            }
            Verdict::Unverified(f) => {
                last_err = format!("{:?}", f.reason);
            }
        }
    }
    Err(last_err)
}

/// Verifies a full two-tier **post-quantum** `azlin-crypto` release chain:
/// 1. Suite 4 root key (`Ed25519 + ML-DSA-87 + SLH-DSA-SHAKE-256s`) verifies the key statement.
/// 2. Appointed Suite 3 signing key (`Ed25519 + ML-DSA-87`) verifies the artifact SHA-256 digest.
/// 3. Same Suite 3 signing key verifies the release statement binding `app`, `platform`, `version`,
///    `sha256`, `released`, and `min_generation`.
/// 4. Anti-rollback marks advance **only** after every check passes.
pub fn verify_pqc_release_chain(
    artifact_path: &Path,
    release: &PqcSignedReleaseInfo,
    roots_hex: &[&str],
    expect: &VerifyExpect,
    state: &mut UpdateState,
    now_unix: u64,
) -> Result<String, String> {
    if roots_hex.is_empty() {
        return Err("no PQC root public keys configured".into());
    }
    if !release.has_complete_chain() {
        return Err("PQC release is missing part of the signature chain".into());
    }
    let now_unix = now_unix.max(state.clock_floor_unix);
    let policy = Policy::strongest().at(now_unix);

    // 1. Suite 4 root verifies signing-key statement.
    let stmt_sigset = decode_sigset(&release.signing_key_statement_sig_b64, &policy)?;
    verify_with_any_pqc_root(
        &policy,
        roots_hex,
        KEY_STATEMENT_DOMAIN,
        release.signing_key_statement.as_bytes(),
        &stmt_sigset,
    )
    .map_err(|e| format!("PQC signing-key statement rejected: {e}"))?;

    let key_stmt = parse_pqc_key_statement(&release.signing_key_statement)?;
    if now_unix >= key_stmt.expires_unix {
        return Err(format!(
            "PQC signing-key statement expired at unix {} (now {now_unix})",
            key_stmt.expires_unix
        ));
    }
    if key_stmt.generation < state.key_generation {
        return Err(format!(
            "PQC signing-key generation rollback: statement {}, accepted {}",
            key_stmt.generation, state.key_generation
        ));
    }

    // 2. Suite 3 signing key verifies SHA-256 digest of the artifact bytes.
    let signing_bytes = hex_decode_bytes(&key_stmt.pubkey_b64)
        .map_err(|e| format!("invalid Suite 3 signing pubkey hex: {e}"))?;
    let signing_pub = VerifyKeys::from_bytes(SUITE_STRONG_1024, &signing_bytes)
        .map_err(|e| format!("invalid Suite 3 signing key bundle: {e:?}"))?;

    let actual_sha = sha384_file_hex(artifact_path)
        .map_err(|e| format!("read artifact {}: {e}", artifact_path.display()))?;
    let actual_digest = format!("sha384:{actual_sha}");
    if !release.digest.trim().is_empty() {
        let pin = release.digest.trim().to_ascii_lowercase();
        let expected_pin = if pin.starts_with("sha384:") {
            pin
        } else {
            format!("sha384:{pin}")
        };
        if expected_pin != actual_digest {
            return Err(format!(
                "manifest digest mismatch: expected {expected_pin}, got {actual_digest}"
            ));
        }
    }

    let art_sigset = decode_sigset(&release.signature_b64, &policy)?;
    if art_sigset.suite != SUITE_STRONG_1024 {
        return Err(format!(
            "artifact signature must use Suite 3 (strong-1024), got suite {}",
            art_sigset.suite.0
        ));
    }
    match verify(
        &policy,
        &signing_pub,
        RELEASE_ARTIFACT_DOMAIN,
        actual_digest.as_bytes(),
        &art_sigset,
    ) {
        Verdict::Verified(v) if v.suite == SUITE_STRONG_1024 && v.post_quantum => {}
        Verdict::Verified(_) => {
            return Err("artifact signature verified without post-quantum Suite 3".into());
        }
        Verdict::Unverified(f) => {
            return Err(format!("artifact PQC signature invalid: {:?}", f.reason));
        }
    }

    // 3. Same Suite 3 signing key verifies the release statement binding identity & hash.
    let rel_sigset = decode_sigset(&release.release_statement_sig_b64, &policy)?;
    if rel_sigset.suite != SUITE_STRONG_1024 {
        return Err(format!(
            "release statement signature must use Suite 3 (strong-1024), got suite {}",
            rel_sigset.suite.0
        ));
    }
    match verify(
        &policy,
        &signing_pub,
        RELEASE_STATEMENT_DOMAIN,
        release.release_statement.as_bytes(),
        &rel_sigset,
    ) {
        Verdict::Verified(v) if v.suite == SUITE_STRONG_1024 && v.post_quantum => {}
        Verdict::Verified(_) => {
            return Err("release statement verified without post-quantum Suite 3".into());
        }
        Verdict::Unverified(f) => {
            return Err(format!(
                "release statement PQC signature invalid: {:?}",
                f.reason
            ));
        }
    }

    let rel_stmt = parse_pqc_release_statement(&release.release_statement)?;
    if rel_stmt.app != expect.app {
        return Err(format!(
            "release statement app mismatch: expected '{}', got '{}'",
            expect.app, rel_stmt.app
        ));
    }
    if rel_stmt.platform != expect.platform {
        return Err(format!(
            "release statement platform mismatch: expected '{}', got '{}'",
            expect.platform, rel_stmt.platform
        ));
    }
    if !release.version.is_empty() && rel_stmt.version != release.version {
        return Err(format!(
            "release statement version mismatch: manifest '{}', statement '{}'",
            release.version, rel_stmt.version
        ));
    }
    if rel_stmt.sha256_hex != actual_sha {
        return Err(format!(
            "release statement sha256 mismatch: expected {}, got {actual_sha}",
            rel_stmt.sha256_hex
        ));
    }
    if rel_stmt.released_unix > now_unix.saturating_add(MAX_FUTURE_SKEW_SECS) {
        return Err(format!(
            "release statement dated in the future: {} (now {now_unix})",
            rel_stmt.released_unix
        ));
    }
    if rel_stmt.min_generation > key_stmt.generation {
        return Err(format!(
            "release requires signing-key generation >= {}, statement is {}",
            rel_stmt.min_generation, key_stmt.generation
        ));
    }
    if !state.highest_version.is_empty()
        && compare_versions(&rel_stmt.version, &state.highest_version) == Ordering::Less
    {
        return Err(format!(
            "release version rollback: signed {} < highest verified {}",
            rel_stmt.version, state.highest_version
        ));
    }

    // 4. Advance monotonic anti-rollback marks.
    state.key_generation = state
        .key_generation
        .max(key_stmt.generation)
        .max(rel_stmt.min_generation);
    if state.highest_version.is_empty()
        || compare_versions(&rel_stmt.version, &state.highest_version) == Ordering::Greater
    {
        state.highest_version = rel_stmt.version.clone();
    }
    state.clock_floor_unix = state.clock_floor_unix.max(now_unix);

    Ok(actual_sha)
}

/// Verifies a `*.pqc-manifest.json` file against an artifact and root public key hex string.
pub fn verify_pqc_manifest_file(
    manifest_path: &Path,
    artifact_path: &Path,
    root_pub_hex: &str,
    app: &str,
    platform: &str,
    now_unix: u64,
) -> Result<String, String> {
    let meta = std::fs::metadata(manifest_path)
        .map_err(|e| format!("stat manifest {}: {e}", manifest_path.display()))?;
    if meta.len() > MAX_MANIFEST_BYTES {
        return Err("PQC manifest exceeds 1 MiB safety cap".into());
    }
    let text = std::fs::read_to_string(manifest_path)
        .map_err(|e| format!("read manifest {}: {e}", manifest_path.display()))?;
    let manifest: PqcReleaseManifest =
        serde_json::from_str(&text).map_err(|e| format!("parse PQC manifest JSON: {e}"))?;
    let mut state = UpdateState::default();
    let roots = [root_pub_hex];
    verify_pqc_release_chain(
        artifact_path,
        &manifest.latest,
        &roots,
        &VerifyExpect {
            app: app.to_string(),
            platform: platform.to_string(),
        },
        &mut state,
        now_unix,
    )
}

/// Save a secret key bundle hex string with owner-only (`0600`) permissions on Unix.
pub fn write_secret_file(path: &Path, content: &str) -> std::io::Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let mut opts = std::fs::OpenOptions::new();
    opts.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
    }
    use std::io::Write;
    let mut f = opts.open(path)?;
    f.write_all(content.as_bytes())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn full_pqc_suite4_root_to_suite3_signing_chain_roundtrip_and_rejections() {
        let tmp = std::env::temp_dir().join(format!("kraut-pqc-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&tmp).unwrap();
        let art = tmp.join("kraut-test.tar.gz");
        std::fs::write(&art, b"real-kraut-binary-payload").unwrap();

        let now = 1_750_000_000u64;
        let (root_pub, root_sec) = generate_pqc_root_keypair().unwrap();
        assert_eq!(root_pub.suite, SUITE_ROOT_1024);
        let (sign_pub, sign_sec) = generate_pqc_signing_keypair().unwrap();
        assert_eq!(sign_pub.suite, SUITE_STRONG_1024);

        let (key_stmt, key_stmt_sig) =
            sign_pqc_key_statement(&root_sec, &sign_pub, now + 86_400 * 365, 2, now).unwrap();
        let info = sign_pqc_release_artifact(
            &sign_sec,
            &key_stmt,
            &key_stmt_sig,
            &art,
            "kraut",
            "0.2.0",
            "macos-aarch64",
            "https://example.com/kraut.tar.gz",
            2,
            now,
        )
        .unwrap();

        let root_hex = hex_encode_bytes(&root_pub.to_bytes());
        let expect = VerifyExpect {
            app: "kraut".into(),
            platform: "macos-aarch64".into(),
        };
        let mut state = UpdateState::default();
        let sha =
            verify_pqc_release_chain(&art, &info, &[&root_hex], &expect, &mut state, now).unwrap();
        assert_eq!(sha.len(), 96);
        assert_eq!(state.key_generation, 2);
        assert_eq!(state.highest_version, "0.2.0");
        assert_eq!(state.clock_floor_unix, now);

        // Wrong platform must fail closed.
        let wrong_plat = VerifyExpect {
            app: "kraut".into(),
            platform: "linux-x86_64".into(),
        };
        assert!(
            verify_pqc_release_chain(&art, &info, &[&root_hex], &wrong_plat, &mut state, now)
                .is_err()
        );

        // Expired statement must fail closed.
        assert!(
            verify_pqc_release_chain(
                &art,
                &info,
                &[&root_hex],
                &expect,
                &mut state,
                now + 86_400 * 400
            )
            .is_err()
        );

        // Tampered artifact bytes must fail closed.
        std::fs::write(&art, b"tampered-binary").unwrap();
        assert!(
            verify_pqc_release_chain(&art, &info, &[&root_hex], &expect, &mut state, now).is_err()
        );

        // Version rollback must fail closed even on a validly signed older release.
        std::fs::write(&art, b"real-kraut-binary-payload").unwrap();
        let older = sign_pqc_release_artifact(
            &sign_sec,
            &key_stmt,
            &key_stmt_sig,
            &art,
            "kraut",
            "0.1.9",
            "macos-aarch64",
            "https://example.com/kraut.tar.gz",
            2,
            now,
        )
        .unwrap();
        assert!(
            verify_pqc_release_chain(&art, &older, &[&root_hex], &expect, &mut state, now).is_err()
        );

        let _ = std::fs::remove_dir_all(&tmp);
    }
}
