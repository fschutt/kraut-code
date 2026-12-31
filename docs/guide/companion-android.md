# Remote Control & QR Pairing

Pair your phone or another device directly with Kraut Code over your local network — no cloud account required.

## Pairing from Desktop

- **GUI**: run `kraut gui` and click **Pair Mobile (LAN)**. This starts a local listener with mDNS/Bonjour discovery (relay off by default) and saves the pairing offer to `~/.kraut/companion-offer.txt`.
- **CLI**: run `kraut remote-control --name "Work Laptop"` to print a pairing offer, QR code, and 6-digit verification code.

Set `KRAUT_IROH_RELAY` if you want to connect across networks instead of LAN-only:
- `off` (default): local network only
- `default`: public relay for quick testing
- `https://your-relay`: your own self-hosted relay

## What You Can Do from a Paired Device

- Browse local sessions on your desktop
- Send prompts and stream replies in real time
- Approve or deny permission requests
- Interrupt a running turn
- Use push-to-talk voice dictation (also available directly in `kraut gui` via the **Dictate (Voice)** button)

## Android Companion

The companion protocol shares pairing, verification codes, and encrypted frames with the Azlin mobile app. Your phone pairs directly with your machine over the local network by default — no cloud account required.
