# Android Companion APK (reusing `azlin-review-link` + `iroh`)

Kraut Code directly depends on `azlin-review-link` (`../azul/libs/review-link`) and enables the `iroh` + `link-static` Cargo features on `azul-dll` inside `crates/kraut-gui/Cargo.toml`:
- `azlin-review-link` (`default-features = false` in `kraut-core`, `features = ["azul"]` in `kraut-gui`)
- `azul-dll` (`features = ["link-static", "iroh"]` in `kraut-gui`)

## Shared Wire & Pairing (Zero Copied Code)
- Frame constants, pairing offers (`azrv2:...`), OS entropy (`OsEntropy`), HMAC-SHA256 proofs (`proof` / `verify_proof`), 6-digit SAS codes (`confirmation_code` / `format_code`), and `FileStore` come directly from `azlin-review-link`.
- Kraut Code adds only its session/prompt/approval extension frames on reserved tags `27..=34` in `crates/kraut-core/src/remote_control.rs`:
  - `27`: `LIST_SESSIONS` (phone → desktop)
  - `28`: `SESSION_LIST` (desktop → phone)
  - `29`: `SUBMIT_PROMPT` (phone → desktop)
  - `30`: `TRANSCRIPT_DELTA` (desktop → phone)
  - `31`: `PERMISSION_REQUEST` (desktop → phone)
  - `32`: `PERMISSION_DECISION` (phone → desktop)
  - `33`: `INTERRUPTED` (desktop → phone)
  - `34`: `VOICE_TEXT` (phone → desktop, fed by Azul `Speech::listen_blocking`)

## Pairing from Desktop
- **GUI (live iroh ticket)**: launch `kraut gui` and click **Pair Mobile (LAN)** — calls `IrohLink::bind(&IrohOptions::default())` (relay OFF, local-network mDNS/Bonjour discovery ON) and saves the `azrv2:...` offer to `~/.kraut/companion-offer.txt`.
- **CLI**: `kraut remote-control --name "Work Laptop"` generates and saves an `azrv2:...` pairing offer and prints the formatted `XXX XXX` SAS code.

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
