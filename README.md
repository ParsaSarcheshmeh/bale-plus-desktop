# Bale Client (Unofficial Privacy-First Desktop App)

Unofficial desktop client for **Bale** (`bale.ai`) built in **Rust + Tauri v2** with a Persian-first RTL interface, spring animations, and zero-telemetry network enforcement.

## Privacy & Telemetry Blocking
- **Strict Host Allowlist:** Only `next-ws.bale.ai`, `beta-ws.bale.ai`, `maviz-ws.bale.ai`, `web.bale.ai`, `bale.ai`, `assets.bale.ai`, and `tapi.bale.ai` are permitted.
- **Blocked Telemetry & Trackers:** Blocks `bale.fanoos.v1.fanoos` (internal Bale analytics RPC), `sentry.hamravesh.com`, `najva-1104.firebaseio.com`, `www.googletagmanager.com`, `www.google-analytics.com`, `firebase*.googleapis.com`, `fetch.adivery.com`, and `flags.ble.ir`.
- **Anti-Fingerprinting & Ghost Mode:** Anonymizes device hashes and suppresses typing/read indicators when Ghost Mode is active.
- **Local Session Security:** Stored with `0600` permissions on Unix and includes one-click wipe.

## Build & Run
```bash
npm install
npm run build
cd src-tauri && cargo test
cargo build --release
```
