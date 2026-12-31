# Remote Control & QR Pairing

Pair your phone or another device directly with Kraut Code over a **peer-to-peer** connection — no cloud account required.

Session traffic never passes through a server. On the same local network, devices connect directly. When connecting across different networks, only the initial NAT handshake may use a relay; once connected, traffic flows directly between your devices.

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
