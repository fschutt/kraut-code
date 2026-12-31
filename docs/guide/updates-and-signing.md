# Updates, SHA-384 & PQC Signing

Kraut Code includes a built-in auto-updater and **Azul `azlin-crypto` post-quantum signing** — no GPG or `minisign` binary required.

## Updating Kraut Code

```sh
kraut update --check           # check latest release without installing
kraut update                   # download, verify PQC chain / SHA-384, atomic swap
kraut update --allow-unsigned  # pre-ceremony SHA-384-only install (before root key is pinned)
kraut update --version v0.1.4  # pin a specific tag
kraut update --rollback        # restore <exe>.prev
```

At TUI startup, a lightweight background check runs once every 24 hours. Disable it with any of:
`DISABLE_AUTOUPDATER=1`, `CLAUDE_CODE_DISABLE_AUTO_UPDATE=1`, or `KRAUT_NO_AUTO_UPDATE=1`.

Managed installs (`/usr`, Homebrew Cellar, `/nix/store`, Snap, Flatpak, `WindowsApps`) refuse self-update and clamp to notify-only.

## SHA-384 Integrity (`tools.azlin.io` / `azci` Convention)

Every release publishes `.sha384` (96 lowercase hex digits) and `.sha256` sidecars. Both `install.sh` and `kraut update` verify `.sha384` first. Check the running binary's live SHA-384 inside `/about`.

## Post-Quantum Release Signing (`kraut sign`)

- **Root key — Suite 4 (`root-1024`)**: `Ed25519 + ML-DSA-87 + SLH-DSA-SHAKE-256s` (FIPS 204 + 205), backed up in the OS Keychain.
- **CI signing key — Suite 3 (`strong-1024`)**: `Ed25519 + ML-DSA-87` (FIPS 204), rotatable via `kraut sign statement`.

See `DEPLOY.md` for the one-command `kraut sign setup` ceremony and GitHub Actions secret names.
