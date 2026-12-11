![Voxly](docs/cover.png)

# Voxly

**You need a free [Groq API key](https://console.groq.com/keys). Voxly does not transcribe without it.**

Push-to-talk dictation for Windows. Press a key, speak, and the text is typed into whatever app has focus. Voxly lives in the system tray and has no main window.

Speech is transcribed by Whisper through the [Groq API](https://console.groq.com), with an optional LLM pass that cleans up punctuation and filler words.

Dictation works in any language Whisper supports.

## Screenshots

| Hold to talk | Hands-free | Tray menu |
| :---: | :---: | :---: |
| ![Recording overlay](docs/screenshots/recording.png) | ![Hands-free overlay](docs/screenshots/hands-free.png) | ![Tray menu](docs/screenshots/tray-menu.png) |

## Features

- **Right Alt**: tap to start and tap again to insert, or hold and release (walkie-talkie style)
- `Esc` cancels; `Enter` finishes a hands-free recording
- `Esc` also cancels processing: the request is dropped and the audio is kept for **Retry last recording**
- A small overlay at the bottom of the screen that never steals focus
- Optional AI cleanup, with a fallback to the raw transcript if the result drifts from what you said. Self-corrections ("Monday, no wait, Tuesday") are applied. Clean text with normal punctuation skips the second request, so long dictation inserts faster
- Tone follows the app you are typing into
- The text always stays in the clipboard. If the focus moved to another program, or an admin window is in front, Voxly does not paste and says so
- Tray menu: copy or retry the last result, language, AI cleanup, hotkey, microphone, sounds and start with Windows. Changes apply at once, no restart
- The last recording is kept in `last.wav` until the next one

## Requirements

To use:

- Windows 10 or 11 with WebView2
- A microphone and an internet connection
- A free Groq API key

To build:

- Node.js 20 or newer
- Rust (stable, MSVC toolchain)
- Microsoft C++ Build Tools

## Run from source

```powershell
git clone https://github.com/shainykowfo/voxly.git
cd voxly
npm install
npm run dev
```

Build an installer (output in `src-tauri/target/release/bundle/nsis/`):

```powershell
npm run build
```

Run the tests:

```powershell
npm test
```

## Setup

1. Create a free key at <https://console.groq.com/keys>.
2. Copy it, then click the tray icon and choose **Paste Groq key from clipboard**. Alternatively, set the `GROQ_API_KEY` environment variable.
3. Focus any text field and tap Right Alt.

Voxly enables "start with Windows" on first launch. You can turn it off in the tray menu.

## Settings

`%APPDATA%\io.github.shainykowfo.voxly\settings.json`

Language, AI cleanup and the hotkey are also in the tray menu and take effect immediately. The microphone, sounds and start with Windows are in the tray too; the other fields are read on start.

One recording can be up to 10 minutes.

| Field | Meaning |
| --- | --- |
| `hotkey` | `right_alt` (default), `right_ctrl` or `ctrl_win` |
| `language` | `auto` (default) or a code such as `en`, `de`, `ru` |
| `vocabulary` | Extra names and terms to help recognition |
| `ai_cleanup` | Turn the LLM cleanup pass on or off |
| `stt_model` | Speech-to-text model |
| `llm_model` | Cleanup model |

## Privacy and security

- Recorded audio and the transcript are sent to Groq. The cleanup request also includes the name of the focused program.
- The API key is stored in Windows Credential Manager (`io.github.shainykowfo.voxly/groq`). A key left in `settings.json` by an older version, including the `com.vlad.voxly` folder used before the rename, is moved there on start. Other programs running under your Windows account can still read it.
- The last 30 results are kept locally in `history.json`.
- The last recording is kept in `last.wav` in the same folder so you can retry it. It is replaced by the next recording.
- `voxly.log` does not contain dictated text.
- Voxly uses a low-level keyboard hook to detect the hotkey. Antivirus software may flag unsigned builds.

## Stack

Tauri 2, Rust, and a static HTML overlay.

## License

[MIT](LICENSE). The bundled Geist font is licensed under the [SIL Open Font License](src/fonts/OFL.txt).
