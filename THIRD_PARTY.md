# Third-party notices

Voxly bundles or links the following third-party work.

## Bundled assets

| Asset | Files | License | Source |
|---|---|---|---|
| Geist, Geist Mono (Vercel) | `src/fonts/*.woff2` (via `@fontsource/geist`, `@fontsource/geist-mono`) | SIL Open Font License 1.1 | https://github.com/vercel/geist-font |
| Lucide icons (subset) | `src/icons.js` (path data from `lucide-static`) | ISC | https://lucide.dev |

## Rust crates (linked into the app)

Direct dependencies; all are MIT and/or Apache-2.0 licensed (some dual-licensed).

| Crate | License |
|---|---|
| tauri, tauri-plugin-single-instance, tauri-plugin-updater | MIT OR Apache-2.0 |
| serde, serde_json | MIT OR Apache-2.0 |
| chrono | MIT OR Apache-2.0 |
| cpal | Apache-2.0 |
| hound | Apache-2.0 |
| reqwest (rustls) | MIT OR Apache-2.0 |
| arboard | MIT OR Apache-2.0 |
| png | MIT OR Apache-2.0 |
| base64 | MIT OR Apache-2.0 |
| tokio | MIT |
| windows-sys | MIT OR Apache-2.0 |
| core-foundation, security-framework (macOS) | MIT OR Apache-2.0 |
| objc2, objc2-foundation (macOS) | MIT |
| objc2-app-kit, dispatch2 (macOS) | Zlib OR Apache-2.0 OR MIT |

Transitive dependencies can be listed with `cargo tree` (and their licenses with `cargo license`).

## Services

Speech recognition and text editing run on Groq (https://groq.com) with the user's own API key, which is kept in
Windows Credential Manager or the macOS Keychain. Nothing else is contacted except GitHub for updates.
