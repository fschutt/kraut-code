//! Programmatic Web3 wallet sign-in for Venice AI (`api.venice.ai`).
//!
//! Flow:
//! 1. `GET https://api.venice.ai/api/v1/api_keys/generate_web3_key?address=<0x...>`
//!    returns a short-lived challenge token/message bound to the wallet address.
//! 2. Sign the message with a local EVM wallet (`KRAUT_EVM_SIGNER`, Foundry `cast wallet sign`,
//!    or user-supplied `--signature` from MetaMask/Rabby/hardware wallet).
//! 3. `POST https://api.venice.ai/api/v1/api_keys/generate_web3_key` exchanges
//!    `{ address, token, signature, apiKeyType, description }` for a Bearer API key.

use serde_json::{Value, json};
use std::time::Duration;
use tokio::process::Command;

const VENICE_WEB3_KEY_URL: &str = "https://api.venice.ai/api/v1/api_keys/generate_web3_key";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Web3KeyChallenge {
    pub address: String,
    pub token: String,
    pub message: String,
}

pub fn parse_challenge_json(val: &Value, address: &str) -> Result<Web3KeyChallenge, String> {
    let data = val.get("data").unwrap_or(val);
    let token = data
        .get("token")
        .or_else(|| val.get("token"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| "Venice challenge response missing 'token' field".to_string())?;
    let message = data
        .get("message")
        .or_else(|| val.get("message"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(token);
    Ok(Web3KeyChallenge {
        address: address.to_string(),
        token: token.to_string(),
        message: message.to_string(),
    })
}

pub fn parse_minted_key_json(val: &Value) -> Result<String, String> {
    let data = val.get("data").unwrap_or(val);
    for key in ["apiKey", "api_key", "key"] {
        if let Some(s) = data
            .get(key)
            .or_else(|| val.get(key))
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            return Ok(s.to_string());
        }
    }
    Err("Venice Web3 key response missing 'apiKey' field".to_string())
}

pub async fn request_web3_key_challenge(address: &str) -> anyhow::Result<Web3KeyChallenge> {
    let addr = address.trim();
    if !addr.starts_with("0x") || addr.len() != 42 {
        anyhow::bail!("Expected a 42-char 0x-prefixed EVM address (got '{addr}')");
    }
    crate::ensure_tls_provider();
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(20))
        .build()?;
    let resp = client
        .get(VENICE_WEB3_KEY_URL)
        .query(&[("address", addr)])
        .header("Accept", "application/json")
        .send()
        .await?;
    let status = resp.status();
    let text = resp.text().await?;
    if !status.is_success() {
        anyhow::bail!("Venice Web3 challenge HTTP {status}: {text}");
    }
    let val: Value = serde_json::from_str(&text)?;
    parse_challenge_json(&val, addr).map_err(anyhow::Error::msg)
}

/// Attempt to sign an EIP-191 personal message using a locally installed signer CLI
/// (`KRAUT_EVM_SIGNER`, Foundry `cast`, or `purl`). Never reads raw private keys.
pub async fn sign_message_with_local_wallet(message: &str) -> Option<(String, String)> {
    let mut candidates: Vec<(String, Vec<String>)> = Vec::new();
    if let Ok(custom) = std::env::var("KRAUT_EVM_SIGNER")
        && !custom.trim().is_empty()
    {
        candidates.push((custom.trim().to_string(), vec![message.to_string()]));
    }
    candidates.push((
        "cast".to_string(),
        vec!["wallet".into(), "sign".into(), message.into()],
    ));
    candidates.push((
        "purl".to_string(),
        vec!["--sign-message".into(), message.into()],
    ));

    for (bin, args) in candidates {
        let out = tokio::time::timeout(
            Duration::from_secs(15),
            Command::new(&bin).args(&args).output(),
        )
        .await
        .ok()?
        .ok();
        let Some(output) = out else {
            continue;
        };
        if !output.status.success() {
            continue;
        }
        let sig = String::from_utf8_lossy(&output.stdout).trim().to_string();
        if sig.starts_with("0x") && sig.len() >= 130 {
            return Some((sig, bin));
        }
    }
    None
}

pub async fn mint_venice_web3_key(
    address: &str,
    token: &str,
    signature: &str,
    description: &str,
) -> anyhow::Result<String> {
    crate::ensure_tls_provider();
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(20))
        .build()?;
    let payload = json!({
        "address": address.trim(),
        "token": token.trim(),
        "signature": signature.trim(),
        "apiKeyType": "INFERENCE",
        "description": description,
    });
    let resp = client
        .post(VENICE_WEB3_KEY_URL)
        .header("Accept", "application/json")
        .json(&payload)
        .send()
        .await?;
    let status = resp.status();
    let text = resp.text().await?;
    if !status.is_success() {
        anyhow::bail!("Venice Web3 key mint HTTP {status}: {text}");
    }
    let val: Value = serde_json::from_str(&text)?;
    parse_minted_key_json(&val).map_err(anyhow::Error::msg)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_challenge_and_minted_key_shapes() {
        let ch = json!({
            "data": { "token": "jwt-tok-123" }
        });
        let parsed =
            parse_challenge_json(&ch, "0x1111111111111111111111111111111111111111").unwrap();
        assert_eq!(parsed.token, "jwt-tok-123");
        assert_eq!(parsed.message, "jwt-tok-123");

        let ch_msg = json!({
            "token": "tok-abc",
            "message": "Sign in to Venice"
        });
        let parsed2 =
            parse_challenge_json(&ch_msg, "0x1111111111111111111111111111111111111111").unwrap();
        assert_eq!(parsed2.message, "Sign in to Venice");

        let minted = json!({ "data": { "apiKey": "vn_sk_secret_test" } });
        assert_eq!(parse_minted_key_json(&minted).unwrap(), "vn_sk_secret_test");
        assert!(parse_minted_key_json(&json!({"data": {}})).is_err());
    }
}
