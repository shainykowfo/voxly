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
| tauri, tauri-plugin-single-instance, tauri-plugin-notification, tauri-plugin-updater | MIT OR Apache-2.0 |
| serde, serde_json | MIT OR Apache-2.0 |
| chrono | MIT OR Apache-2.0 |
| cpal | Apache-2.0 |
| hound | Apache-2.0 |
| reqwest (rustls) | MIT OR Apache-2.0 |
| arboard | MIT OR Apache-2.0 |
| png | MIT OR Apache-2.0 |
| base64 | MIT OR Apache-2.0 |
| jpeg-encoder | MIT OR Apache-2.0 |
| sysinfo | MIT |
| windows-sys | MIT OR Apache-2.0 |
| windows (0.61, UI Automation / COM / Credential Manager) | MIT OR Apache-2.0 |
| core-foundation, security-framework (macOS) | MIT OR Apache-2.0 |
| objc2, objc2-foundation (macOS) | MIT |
| objc2-app-kit, dispatch2 (macOS) | Zlib OR Apache-2.0 OR MIT |

Transitive dependencies can be listed with `cargo tree` (and their licenses with `cargo license`).

## Freefall (ideas only, MIT)

Voxly 0.3's screen loop follows ideas from Freefall (https://github.com/walidboulanouar/freefall,
MIT License, Copyright (c) 2026 Freefall contributors). No Freefall source code, binaries or
branding are bundled or copied verbatim; the Rust modules below are original Voxly code. Ideas
taken:

- the "look → act → check" agent loop and system-prompt structure (`src-tauri/src/agent.rs`);
- the text format for a UI Automation snapshot (`#id role "name" = "value" @cx,cy WxH [invoke|value]`)
  and the `stale_target` rule that re-checks an element's path, role, name and rect before acting
  (`src-tauri/src/uia.rs`);
- using the user's ChatGPT plan through the locked-down Codex CLI `app-server` (built-in Codex tools,
  MCP servers and web search off, read-only sandbox, ephemeral threads, only Voxly's tools as
  `dynamicTools`) — Freefall's `providers/chatgpt.py` approach, re-implemented in `src-tauri/src/codex.rs`;
- instant commands matched before any model call ("scroll down", "next tab", "open Telegram"),
  after Freefall's `instant.py` (`agent::instant`), with Russian and German phrases added;
- "Esc twice stops the task".

## Own code reused

`src-tauri/src/sys.rs`, `input.rs`, `screen.rs`, `web.rs` and the color math in `ext.rs` come from
earlier Voxly commits (same author and project), not from third parties.

## Services

Speech recognition and dictation run on Groq Whisper (https://groq.com) with the user's own API key.
The agent's model can use Groq, OpenRouter, OpenAI, Anthropic, Gemini or a local Ollama server, only
with the key the user saves (keys live in Windows Credential Manager or the macOS Keychain; Ollama needs none).
Screenshots are sent only when the user turns on "Let the agent see the screen" and only to
vision-capable models; UI text comes from local UI Automation (Windows) or the Accessibility API (macOS). Browser tabs are read
locally through Chrome DevTools Protocol on 127.0.0.1:9222–9232, and only when a browser is started
with remote debugging. Web search in Agent mode queries DuckDuckGo (Bing as fallback) and reads the
top result pages, only when the user asks the agent to search. The tool can be turned off in
Agent → Tools.
