![Voxly](docs/media/cover.webp)

# Voxly

Dictation and a voice agent for Windows and macOS. Hold a key, speak, and the text is typed into the app you are using. Hold another key and Voxly does the task for you: opens an app, finds a file, writes a message.

**[Download](https://github.com/shainykowfo/voxly/releases/latest)** · Windows 10/11 · macOS 11 or newer · free, MIT · needs a free [Groq API key](https://console.groq.com/keys)

## Why it exists

Speaking is about three times faster than typing, but raw dictation leaves you with text you have to fix. Voxly gives you one key that works in every program, understands several languages without switching, and inserts finished text.

## Keys

| Key | Action |
|---|---|
| Hold `Right Alt` | Dictate, release to insert |
| Double-tap `Right Alt` | Hands-free dictation until the next tap |
| `Left Ctrl` + `Left Alt` | Edit the selected text by voice: "make it shorter", "translate to German" |
| Hold `Left Ctrl` + `Win` | Give the agent a task |
| `Esc` | Cancel |

On a Mac, `Alt` is `Option` and `Win` is `Command`. All keys can be changed in Settings.

## What it does

- **Clean text.** Filler words and false starts are removed, punctuation is fixed, and "Monday, no wait, Tuesday" becomes "Tuesday". If the result drifts from what you said, Voxly inserts the original.
- **Style per app.** Short in chats, full sentences in email, exact terms in code editors. You can edit the styles.
- **Dictionary and snippets.** Teach it names and terms, or say "my signature" to insert a block of text.
- **Agent.** It reads the window you are in through the accessibility interface of the system, acts, and checks the result. It asks before it sends, deletes or closes anything.
- **Your choice of model for the agent.** Groq, OpenAI, Anthropic, Gemini, OpenRouter, a local Ollama server, or your ChatGPT plan through the Codex CLI. MCP servers can add more tools.
- **Extensions.** Clipboard history, color picker, keep awake and a process list. All are off until you turn them on.

![Agent page with recent tasks and reminders](docs/media/agent.webp)

![Formatting styles for each kind of app](docs/media/formatting.webp)

![Searchable dictation history](docs/media/history.webp)

## Install

**Windows.** Run `…-windows-x64-setup.exe` from [Releases](https://github.com/shainykowfo/voxly/releases/latest). The installer is not code-signed, so SmartScreen may warn you: **More info → Run anyway**.

**macOS.** Open `…-macos-universal.dmg` and drag the app to Applications. The app is not notarized by Apple, so the first start is blocked. Open **System Settings → Privacy & Security** and choose **Open Anyway**. Then allow the microphone and turn on Voxly under **Accessibility**: without it, macOS lets no app notice a global shortcut or paste text.

Then create a free key at [console.groq.com/keys](https://console.groq.com/keys) and paste it on the first screen.

Voxly watches the keyboard to detect its hotkey, and it types text into other programs. Some antivirus products flag unsigned programs that do this. If that worries you, read the code and build it yourself.

The macOS version is new. Every release is built and started on a Mac in GitHub Actions, but it has had little everyday use. If something does not work, please [open an issue](https://github.com/shainykowfo/voxly/issues).

### Updates

Voxly asks GitHub for a new version when it starts and every four hours. It downloads the update, checks its signature, and installs it when you quit, when the computer has been idle for ten minutes, or right away if you press **Restart to update** in Settings.

## Privacy

- Your recording goes to Groq for transcription. The cleanup step also sends the text and the name of the focused program.
- The agent sends the task and the text it reads in the active window to the model provider you chose. Screenshots are off by default.
- API keys are stored in Windows Credential Manager or the macOS Keychain.
- History stays on your computer. You can switch it off or set how long it is kept. Audio is not kept unless you turn that on.
- There is no account, no Voxly server and no telemetry. The update check only asks GitHub for the latest version.

Do not dictate other people's personal data unless you are allowed to share it with these providers.

## Build from source

You need Node.js 20 or newer and Rust (stable). On Windows, add the Microsoft C++ Build Tools; on macOS, the Xcode Command Line Tools.

```powershell
git clone https://github.com/shainykowfo/voxly.git
cd voxly
npm install
npm run dev
npm test
npm run build   # installer in src-tauri/target/release/bundle/
```

## How it is built

Tauri 2 and Rust for audio, hotkeys and the agent loop. Reading other windows goes through UI Automation on Windows and the Accessibility API on macOS. The windows are static HTML, CSS and JavaScript without a framework.

## License

[MIT](LICENSE). Third-party components are listed in [THIRD_PARTY.md](THIRD_PARTY.md).
