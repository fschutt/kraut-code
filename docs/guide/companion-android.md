# Android Companion APK (Azlin Companion / `iroh` LAN)

Kraut Code's remote-control protocol (`crates/kraut-core/src/remote_control.rs`) shares the exact binary wire header, caps, and local-network-only posture of `../azul/libs/review-link` and `../azul/apps/companion`.

## Wire Protocol Compatibility
- Magic byte: `0xA7`, Wire version: `1`
- ALPN: `kraut/companion/1` (local LAN discovery via `IrohLink::bind`, **no relay binding by default**)
- Reserved tags `1..=26`: `azlin-review-link` (AzReview viewport, pen, files, quick buttons)
- Kraut extension tags `27..=34`:
  - `27`: `LIST_SESSIONS` (phone → desktop)
  - `28`: `SESSION_LIST` (desktop → phone)
  - `29`: `SUBMIT_PROMPT` (phone → desktop)
  - `30`: `TRANSCRIPT_DELTA` (desktop → phone)
  - `31`: `PERMISSION_REQUEST` (desktop → phone)
  - `32`: `PERMISSION_DECISION` (phone → desktop)
  - `33`: `INTERRUPTED` (desktop → phone)
  - `34`: `VOICE_TEXT` (phone → desktop, fed by Azul `Speech::listen_blocking`)

## Pairing from Desktop
```sh
kraut remote-control --name "Work Laptop"
```
This generates a fresh 256-bit OS-CSPRNG pairing offer (`kraut-pair://v1/...`), saves it to `~/.kraut/companion.json`, and prints the 6-digit SAS verification code (`HMAC-SHA256`) used during phone handshake.

## Reusing `../azul/apps/companion` for an Android APK
Mirror the `azlin-companion` crate layout (`../azul/apps/companion/Cargo.toml` + `src/lib.rs`):
1. Set `crate-type = ["rlib", "cdylib"]` and add `[target.'cfg(target_os = "android")'.dependencies] ctor = "1.0"`.
2. Add the Android entry point:
   ```rust
   #[cfg(target_os = "android")]
   #[ctor::ctor(unsafe)]
   fn azul_android_init() {
       kraut_gui::run_gui();
   }
   ```
3. **Defer `IrohLink::bind` until `on_window_ready`** (never inside `System.loadLibrary`, because Android's context is not initialized yet during `ctor`).
4. On the desktop/phone UI, reuse `azul::speech::{Speech, HeardStatus}` for push-to-talk dictation — already wired in `crates/kraut-gui/src/lib.rs` (`Dictate (Voice)` button) — and send recognized text as a `CompanionFrame::VoiceText` frame.
