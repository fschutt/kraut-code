# Updates & Release Verification

Kraut Code ships a built-in auto-updater and verifies every downloaded binary before swapping it in — no GPG or `minisign` needed.

## Updating Kraut Code

```sh
kraut update --check           # check for a newer release without installing
kraut update                   # download, verify checksum & signature, swap atomically
kraut update --allow-unsigned  # SHA-384-only install before a signing key is pinned
kraut update --version v0.1.8  # pin a specific release tag
kraut update --rollback        # restore the previous binary
```

When the TUI starts, it runs a lightweight update check once every 24 hours. Turn it off with `DISABLE_AUTOUPDATER=1`, `CLAUDE_CODE_DISABLE_AUTO_UPDATE=1`, or `KRAUT_NO_AUTO_UPDATE=1`.

Package-managed installs (`/usr`, Homebrew Cellar, `/nix/store`, Snap, Flatpak, `WindowsApps`) never overwrite themselves and only notify you when an update is out.

## Checksum & Signature Verification

Every release ships `.sha384` and `.sha256` sidecars. Both `install.sh` and `kraut update` verify `.sha384` first. Run `/about` inside the TUI to see the live checksum of your running binary.

Releases can also be signed with a two-tier post-quantum key chain via `kraut sign`:
- A long-lived root key stored in your OS Keychain (`Ed25519 + ML-DSA-87 + SLH-DSA-SHAKE-256s`).
- A rotatable CI signing key (`Ed25519 + ML-DSA-87`).

See [DEPLOY.md on GitHub](https://github.com/fschutt/kraut-code/blob/main/DEPLOY.md) for setting up `kraut sign setup` in CI.
