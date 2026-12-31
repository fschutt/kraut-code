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
pub const PQC_ROOT_PUBLIC_KEYS: &[&str] = &[
    "4b7d54b6c346fc4d69bd797425a393f51ee9e70f2af6308bd4f7fcaabd14f231cca267a77f2d0cb74ba5e678f5affa286bb62d5f593e49af7786b9d6dae47f7d0a4fa467e2a9fd93158f0547f383b44a6fd1839e9a5482ae485411cbc4ec1068caa682ca0bb71823101e6c1413c9a1a692a706183238d5277f24876618bf20031ec678c6ae8584ddce6592c448b8ca54ea3ccc5579c500367dbc88e2065f20374e7d5b2b1bfbbf61aaa0a4871b1c185e6367ab46f0b2c339dbccb4245d518ff087a45aaa672852b3432628e93fdb494e1654f94a7230e669470f2b3e1080cb56ef15c00301a9f0105ade1429773089dc4e628ae22ec9be0c28f4b19b127bb490b7d15eea3ecc78b9f97c5462c56abdbaeae8c1eb93a1cc5282865ae0abdf83cc06dde941089ebdc75878e4c9d9acd54fd0109ac21505e1e3cb97c9a7c22f6b5b1cdfd590938b7bd54ac5f8e66860191da7a83e4b3897d119061d17e2f4b280b8cd5d7fcde9b86b510f3a0e19bb6315dd2658334f3ab91e34388364915f5093c15e4d9129d92feaa5bcfe7e85d71421bedfb69d568e988b042a2fb7fc25bc950b19f824888e189ecb65b50984356b2242d069ab6729160550c761ae03f20c189e378dda2001b6c5b09b56f52be773d958d5d7d779b40c60b7d9396e3aa2af4cdf6eff3c09fe7e0409308050119dc3e8958a14feab7f6f5162dd47ad498ba6e124a785af6c136a4b7cc4aeaec47abb2251ca27dd4ae9d7015572f13a0e4911654a711c21f1f12f423619f3df5232bfe107907c09959564a1156788077aa3506e14f2f3be21dac290c96bb7e68739fce4f118cce19d875053042c896ef1b2cb2fb6022ad26ff145600569fb41eb3d92be68d8dcc29ad4740d8101d231aa97b03a0d9d64ccbf554c21f075a005cfe48533bc98561985743857fe225a2879e655d740f61bd5411b571e13b56ca00a93ade5cb16737443b90f83f4f7e05c30682d0300af6529f014013f3f92c82f0e32a584a23dcbe5959df91756ccf5266a90762b542174c04364c3f9357b1cfb081dadf3e1d16aa5764d0d8d942accd592c401eea60a34a427fcd73526fd40e18e5d6332115fdb75ba05077f2e821aa4fbc3973c63400eef9fb8d2ac5c191a92a8e12c19f1d1e93def1afddc15465d1921936460774c5bfa368c25b6c1ac8e425adccf72221a88e9f097232cf66cfdef756e956371ed789895cbfdae7cbe7e24388d279226b1e8847c3fdac6a951f9a6c3fb477abb4c2f120e9086772fd05f06a0847322c4fdfc74cf5e739a56258dcbf5867532150e889f9719925f438ec8b69720470fcdd7b11c345da30acddc24b85e4182b7cf0df78859607a6f5654ab580983106921a49dd527716b0db864cd1cced5a9e56cb2169eef99a195b95396fd8ec760e6dabd86281a4e70d32ef2dec337cf31b1616b81deafe0dbd05f8d36efa92eb4ea6cfb3633e03057afe741fbaefd9a6c1daa71e5a5e3436dd8fc717289c3660b3937eb7cd2f0fb3daa910a5b796b184ab46a1a82217cd4d481355464e50e824c47bb396a13ff50be2dad08e399307493f2f42279aed0d46f558f994fb01edc58959c1b122f6076138e0f4bbad450805a6735adb88b283f335364fb34d2ea6c3eff254f847908fd0184fde1a7e48057969492ce23a8fcd2a3b448e3ab63f3575124119b23ae828a914b95fe850045acdce694abcc4d0a10c0f14613452a17b4f8a3908b0281fc98d3647195e307fae24811ecdb1d163a5e27ec52cdcae11551da44bbedc9cb4cb35aab9f273309c5480b56720987a18568099bef03f0fd8b2f8290ab81b32aeb242b6293115bea1cdba5bbcc9812858e5d4bdd38261400df2a2e1d327b38f51fe3214c9f3c28868404ab95a6c59100d90a03f3ad41747587c0d8dea498ce3f715b3c76f9c269e0cf506fdcb748cc9856e55d332b1d6e020c0ef84182cff66e31fb095f81241dc79c5bbdfba9a0bba487e89483bf7bd62d754100c43d5698b61ccf522b664e7fd3cdd77846cb8371567e2c74379eda01b0f9f1c31cc259503f5ad099d40ca038e3a4b845fc5c84b852d16fc61f86766453721eeeb8f0cb78dffbac2140c1b3b861dd4566cf9b144d0fd54140716845758cd52ebf1ff5f51d8588116e4ab394e3febb900e40a96593ea02448e55cb6c4e639af246e5db6f292b8a8e5335ca3884003c075fbb773625249c6207bd4b6e1ee21c1d4c05dc343fc59b6debf6424907bc8582589fab9a2b8258dc95f61003e524183599dda21d1a5f2072aae05f271af62a7161246475c1e3d2618ed818c1194d1d165c3c31a12f71193577bc3414b6e90c6537e676332da55c21a4fae37b795bd10d3375474a5ca0d4d25b7c735f44192308cdfe1ed5a3d93956d9c1d3d3179f2141fe1c4fa8d3d3f8ea56d5a7527c5b3823b03780bb1a9637a053775ff6540cf339d6773d1e48cba3bfba8817fdfe2183a42d33d6c95bcbf1d53945a333a674a317c9e428ee310cf3233a971019919b69db479a55f81947a4f26dea739d701044d477bdfbc3108eed2fc298c6c3694adddf424b6f70969ef85b1a78178604698d92719f67c7405955bc85f0d3031e2e3842a2f9a1e308f5b8a6b5a82df88747420eb66662ee777ba7e32de34e3c6e0024f1b314ba4234bfb84387df160e0ce8bea9c0da9bd690a3eb453f5a51c8c7a38cf376fbd7443e6ab9bc2cb98478488b97086cda5d7032a8ca5c646db231cee6af2ea220542217ff22adf315c8087adbad771e6e96ecae6a666bfe89c8c1fd0f12c7a7c67a6cd3bd5332d74f75e5c18bbdce1611a54293a176cf27f6eff91108f13eda42e31c94b400198fe8bb3a6a1a8bd5678ceb84021c4161d7cf2dd6ab7be968ec2fd863f581595f7af2dbab5340b205f819abda71850e992888d72f327d6530a1662bbd08cfd1065d6166a0cf57a4279bdad73f7d4815aa3f57675924601a6877c37cdea2de7be9705c09fd5489d7908ee846a730f3b6bea4c85c14e6ce54d781c1487b2fecd5980c783901e7d3eb9f9e1869b1744ff1b18531ae3a1ba7616fb371c9dfeda9a8deac79c88a3cccb6cf1257416dd7d54c1965fa30e0c77635b5572694544a0d0f9748df8e82e06f19164534f2e021a6df7b9f2e0c3983bb8d144d77ac31bbe2b8c65c70583a27de73a16648cfc2af7d3ed4df04585207813ee282525c3ee19dc58e00c122626e4c76bcbc91061061a3ee8a8f012d69181d457464220106e16226862ad8f84b1b4563a99602a9f7f7cec373c2a91f51bbed22719ebd7eb9ef66e82a64aab0d2bda15dea21b99eae8dafa10018511381002618825e79e514569f9a24a1dae34d939b601acfe3ef01e2d723af1661c84ae7a9143d8ee6c4a5e630155c785f0e229c19b72827d053a391197e518e44ec6f6da8d25ffd09cc215d030c6979478e9a378ef6f5fc1384e9a06ceff86ae75ea2c1824698147982d0da4a16aab8f41ee7c4f0177c1261a637cc93f988ad25f0805b3ebeeee7aadfe93a4452c9a5d2e4d91ec6987d10ec60f97981a9656d869b2d0ea89e3b73b1a485def78dc2665870d2863f4fe3180124a409e1c1c47e61a28634b94b41a50aea6cc575b14697d3737cd396275e421ee23aee1dedb40a3a557065172a63a0f2d9d1b11c09eb511aaf3422fdbfe5f570a49fe7a4ee428b6866ea6fed72321ed6c597ce79eee76b3dfeb7d51fdd25113a1eadce378253e931700e9e96159139f4d23bd61ab2a3f2bef515d366f9fcb3cd9f387a7fac77782297b4fc347a33649eb1",
];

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
