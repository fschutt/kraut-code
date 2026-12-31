# Deploying & Releasing Kraut Code

Kraut Code uses GitHub Actions ([`.github/workflows/release.yml`](.github/workflows/release.yml)) to build CLI binaries across 5 targets, build unified CLI + static Azul CPU GUI binaries for macOS ARM64 and Linux x86_64, sign releases with **Azul's pure-Rust post-quantum `azlin-crypto` crate**, and deploy `site/` to **`https://krautcode.app`** via GitHub Pages.

No GPG or `minisign` CLI is required — signing and verification are built directly into `kraut`:

- **Root key — Suite 4 (`root-1024`)**: `Ed25519 + ML-DSA-87 + SLH-DSA-SHAKE-256s` (FIPS 204 + 205), backed up in the OS Keychain (macOS Keychain / TouchID, Windows Credential Manager, Linux Secret Service).
- **CI signing key — Suite 3 (`strong-1024`)**: `Ed25519 + ML-DSA-87` (FIPS 204), rotatable via a new root-signed statement.

*(Legacy `minisign-verify` support remains available in `crates/kraut-core/src/updater.rs` and `scripts/sign-release.sh` for backward compatibility.)*

---

## 1. One-Time PQC Key Ceremony (Zero External Tools)

```sh
kraut sign setup
```

This single command:
1. Generates your **Suite 4 (`root-1024`)** root key pair and stores the secret key in your **OS Keychain** (`kraut-code` / `pqc-root-key-suite4`) + `~/.kraut-release-keys/root.key` (`0600`).
2. Generates your rotatable **Suite 3 (`strong-1024`)** CI signing key pair.
3. Signs a 1-year `kraut-pqc-signing-key-v1` statement appointing the CI signing key.
4. Prints the root public key hex and the exact `gh secret set` commands.

### Pin the Root Public Key

Paste the printed hex string (`root.pub.hex`) into `PQC_ROOT_PUBLIC_KEYS` in [`crates/kraut-core/src/pqc_signing.rs`](crates/kraut-core/src/pqc_signing.rs):

```rust
pub const PQC_ROOT_PUBLIC_KEYS: &[&str] = &[
    "...", // contents of ~/.kraut-release-keys/root.pub.hex
];
```

Until `PQC_ROOT_PUBLIC_KEYS` is populated, `kraut update` verifies `.sha256` sidecars and refuses automatic installs unless the user passes `--allow-unsigned`. Once populated, **every missing or invalid PQC signature chain is a hard error**.

### Add GitHub Actions Secrets

| Secret | Value |
|---|---|
| `KRAUT_PQC_SIGNING_KEY_HEX` | `~/.kraut-release-keys/signing.key` |
| `KRAUT_PQC_SIGNING_PUB_HEX` | `~/.kraut-release-keys/signing.pub.hex` |
| `KRAUT_PQC_ROOT_PUB_HEX` | `~/.kraut-release-keys/root.pub.hex` |
| `KRAUT_PQC_KEY_STATEMENT` | `~/.kraut-release-keys/pqc-signing-key-statement.txt` |
| `KRAUT_PQC_KEY_STATEMENT_SIG_B64` | `~/.kraut-release-keys/pqc-signing-key-statement.pqc.sig` |

When all 5 secrets are set, `release.yml` automatically signs every archive directly with the built Linux `kraut sign release` binary and self-checks every archive with `kraut sign verify`.

---

## 2. Rotating the CI Signing Key

```sh
kraut sign statement --generation 2 --expires-days 365
```

This pulls your Suite 4 root key from the OS Keychain (falling back to `~/.kraut-release-keys/root.key`), signs a new statement, and writes `pqc-signing-key-statement.txt` + `.pqc.sig`. Update the `KRAUT_PQC_KEY_STATEMENT` and `KRAUT_PQC_KEY_STATEMENT_SIG_B64` GitHub secrets (and signing key secrets if you generated a new Suite 3 key).

---

## 3. Cutting a Release

```sh
git checkout main && git pull
git tag -a v0.1.4 -m "Kraut Code v0.1.4 — summary of changes"
git push origin v0.1.4
```

What `release.yml` does automatically:

- Stamps `Cargo.toml` and `crates/kraut-gui/Cargo.toml` with the tag version (so `kraut --version` always matches the tag, e.g. `v0.1.4` → `kraut 0.1.4`).
- Builds **5 CLI binaries**: `aarch64-apple-darwin`, `x86_64-apple-darwin`, `aarch64-unknown-linux-gnu`, `x86_64-unknown-linux-gnu`, `x86_64-pc-windows-msvc`.
- Builds **2 unified binaries (CLI + static Azul CPU GUI, GPU disabled)**: `kraut-with-gui-aarch64-apple-darwin.tar.gz` and `kraut-with-gui-x86_64-unknown-linux-gnu.tar.gz`.
- Generates `.sha256` checksums for all archives.
- Signs all archives with `scripts/sign-release.sh` (when the 5 secrets are configured) and self-verifies with `kraut update --verify-manifest`.
- Publishes all artifacts + release notes on GitHub Releases.

---

## 4. Website Deployment (`krautcode.app`)

Every push to `main` runs the `deploy-pages` job in `release.yml`, publishing `site/` (including `index.html`, `features.html`, `releases.html`, `install.sh`, `screenshots/`, and `fonts/`) to GitHub Pages. Tag pushes intentionally skip `deploy-pages` to satisfy GitHub Pages environment protection rules.

---

## 5. Installing & Updating

```sh
# Preferred installer (downloads unified CLI + GUI binary when available, verifies SHA-256, swaps atomically)
curl -fsSL https://krautcode.app/install.sh | sh

# Force CLI-only binary
curl -fsSL https://krautcode.app/install.sh | KRAUT_NO_GUI=1 sh

# Built-in updater commands
kraut update --check           # check latest release without installing
kraut update                   # download, verify minisign chain (or SHA-256 w/ --allow-unsigned), atomic swap
kraut update --version v0.1.4  # pin a specific tag
kraut update --rollback        # restore <exe>.prev
```

To disable the 24-hour background update check at TUI startup, set any of:
`DISABLE_AUTOUPDATER=1`, `CLAUDE_CODE_DISABLE_AUTO_UPDATE=1`, or `KRAUT_NO_AUTO_UPDATE=1`.
