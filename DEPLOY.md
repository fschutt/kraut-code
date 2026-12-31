# Deploying & Releasing Kraut Code

Kraut Code uses GitHub Actions ([`.github/workflows/release.yml`](.github/workflows/release.yml)) to build CLI binaries across 5 targets, build unified CLI + static Azul CPU GUI binaries for macOS ARM64 and Linux x86_64, sign releases with an **Azul-compatible two-tier minisign chain**, and deploy `site/` to **`https://krautcode.app`** via GitHub Pages.

No GPG key is required — `kraut` verifies prehashed Ed25519 minisign signatures in pure Rust (`minisign-verify` + `sha2`) with `#![forbid(unsafe_code)]`.

---

## 1. One-Time Signing Key Ceremony (Do Once Offline)

Run the one-shot setup command (auto-installs `minisign` with `-y` via Homebrew/apt/dnf/pacman or `rsign2` via cargo, forces classic **Ed25519** keys compatible with `minisign-verify 0.2`, backs up the encrypted `root.key` into macOS Login Keychain when available, and prints the exact `gh secret set` commands):

```sh
scripts/sign-release.sh setup
```

*(Note: `minisign 2.0.1+` defaults to SLH-DSA `minisign2` keys starting with `U0wN...` instead of Ed25519 `RW...`. `scripts/sign-release.sh` automatically passes `-E` and omits `-H` on `minisign 2.x` so signatures match Rust's `minisign-verify 0.2`. If you previously generated a `U0wN...` key, remove `~/.kraut-release-keys/root.*` and re-run `setup`.)*

Or run the three steps manually:

```sh
# 1. On an OFFLINE machine: create the encrypted Ed25519 ROOT key pair.
#    NEVER upload root.key to GitHub Actions or commit it to git!
scripts/sign-release.sh init-root

# 2. Create the rotatable CI SIGNING key pair (unencrypted so GitHub Actions can sign non-interactively).
scripts/sign-release.sh init-signing --unencrypted

# 3. Use the offline ROOT key to sign a 1-year statement appointing the CI signing key.
scripts/sign-release.sh statement --generation 1 --expires-days 365
```

By default, keys are written to `$KRAUT_RELEASE_KEYS` (falling back to `$AZUL_RELEASE_KEYS`, else `~/.kraut-release-keys`). Store encrypted backups of `root.key` safely offline.

### Pin the Root Public Key

Copy the **second line** (Base64 key) of `~/.kraut-release-keys/root.pub` into `ROOT_PUBLIC_KEYS` in [`crates/kraut-core/src/updater.rs`](crates/kraut-core/src/updater.rs):

```rust
pub const ROOT_PUBLIC_KEYS: &[&str] = &[
    "RW...", // paste line 2 of root.pub here
];
```

Until `ROOT_PUBLIC_KEYS` is populated, `kraut update` verifies `.sha256` sidecars and refuses to install automatically unless the user explicitly passes `--allow-unsigned`. Once populated, **any missing or invalid signature chain is a hard error** (matching Azul's fail-closed posture).

### Add GitHub Actions Secrets

Add these 5 repository secrets under **Settings → Secrets and variables → Actions**:

| Secret | Value |
|---|---|
| `KRAUT_SIGNING_KEY` | Full contents of `~/.kraut-release-keys/signing.key` |
| `KRAUT_SIGNING_PUB` | Full contents of `~/.kraut-release-keys/signing.pub` |
| `KRAUT_ROOT_PUB` | Full contents of `~/.kraut-release-keys/root.pub` |
| `KRAUT_KEY_STATEMENT` | Full contents of `~/.kraut-release-keys/signing-key-statement.txt` |
| `KRAUT_KEY_STATEMENT_SIG` | Full contents of `~/.kraut-release-keys/signing-key-statement.txt.minisig` |

When all 5 secrets are present, `release.yml` automatically signs every archive (`.tar.gz` and `.zip`), writes Azul-compatible sidecars and `*.manifest.json`, and self-checks every signature using the freshly built `kraut update --verify-manifest` binary before publishing the GitHub Release.

---

## 2. Rotating the CI Signing Key

If a signing key expires or is compromised:

1. Generate a new signing key: `scripts/sign-release.sh init-signing --unencrypted` (in a fresh `--keys` directory).
2. Sign a new statement with a higher generation number using your offline root key:
   ```sh
   scripts/sign-release.sh statement --generation 2 --expires-days 365
   ```
3. Update the 4 signing secrets in GitHub (`KRAUT_SIGNING_KEY`, `KRAUT_SIGNING_PUB`, `KRAUT_KEY_STATEMENT`, `KRAUT_KEY_STATEMENT_SIG`).
4. Clients automatically reject the retired generation once they verify any release from generation `2` (or one carrying `min_generation=2`).

To rotate the **root** key itself, temporarily list both the old and new public keys in `ROOT_PUBLIC_KEYS`, ship a release so clients receive the new key, then remove the old key in a later release.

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
