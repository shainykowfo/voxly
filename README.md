![Voxly: raw speech turns into a finished letter](docs/media/cover.webp)

# Voxly

Dictation for Windows and macOS. Hold a key, speak, and finished text appears in the app you are using: with commas, without "uh", and laid out as a letter when it is one.

**[Download](https://github.com/shainykowfo/voxly/releases/latest)** · Windows 10/11 · macOS 11 or newer · free, MIT · works offline for Russian and English, other languages need a free [Groq API key](https://console.groq.com/keys)

## What it does with your words

| You say | Voxly writes |
|---|---|
| "hi john thanks for the call yesterday um i will send you the proposal by friday best regards anna" | Hi John,<br><br>Thanks for the call yesterday. I will send you the proposal by Friday.<br><br>Best regards,<br>Anna |
| "three things first book the ticket second write to the landlord third cancel the insurance" | Three things:<br>1. Book the ticket.<br>2. Write to the landlord.<br>3. Cancel the insurance. |
| "let's meet on Monday, no wait, on Tuesday" | Let's meet on Tuesday. |
| A Russian letter that ends with "Liebe Grüße" | The German sign-off stays German, on its own line |

- **It knows what you are writing.** Greeting and sign-off are recognized in English, German and Russian, in any app, also mixed in one letter.
- **It keeps your meaning.** The result is compared with what you said. If words went missing or something was added, Voxly uses the plain transcript with light fixes instead.
- **It fits the app.** Short in chats, full sentences in email, exact terms in code editors. You can edit the styles.
- **It learns your words.** Fix a name in the history, and Voxly offers to write it that way from now on. Snippets insert whole blocks of text.
- **It listens on your own computer.** Russian and English are recognized by the open [GigaAM v4](https://github.com/salute-developers/GigaAM) model: no daily limit, no internet, less than half the mistakes of Whisper large v3 on our Russian recordings.
- **It mixes languages.** A German or English phrase inside Russian speech is heard separately and stays in its own language.
- **It copes with pauses.** Think for ten seconds in the middle of a sentence: long silence is taken out before recognition, and a part that was skipped is heard again.
- **It does not lose a recording.** If the internet or the free limit is gone, the audio stays on your computer and you can try again later.

![History: every dictation with the text that was heard](docs/media/history.webp)

![Writing: styles for each kind of app](docs/media/writing.webp)

## Keys

| Key | Action |
|---|---|
| Hold `Right Alt` | Dictate, release to insert |
| Double-tap `Right Alt` | Hands-free until the next tap or `Enter` |
| `Right Alt` + `Space` | Hands-free with one press |
| `Esc` | Cancel |
| Say "press enter" at the end | Paste and send |

Prefer one key for everything? In Settings → Shortcuts, set Hands-free to **Same key as Dictate**: tap to start, tap again to finish, or hold and talk.

On a Mac, `Alt` is `Option`. All keys can be changed in Settings.

## Install

**Windows.** Run `…-windows-x64-setup.exe` from [Releases](https://github.com/shainykowfo/voxly/releases/latest). The installer is not code-signed, so SmartScreen may warn you: **More info → Run anyway**.

**macOS.** Open `…-macos-universal.dmg` and drag the app to Applications. The app is not notarized by Apple, so the first start is blocked. Open **System Settings → Privacy & Security** and choose **Open Anyway**. Then allow the microphone and turn on Voxly under **Accessibility**: without it, macOS lets no app notice a global shortcut or paste text.

On the first screen, download the speech model (167 MB, Russian and English), add a free key from [console.groq.com/keys](https://console.groq.com/keys), or do both. Both together work best: Groq adds the other languages, unfamiliar names and tidying up of long texts. Groq's free plan allows about 100 requests a day for each model. Voxly uses two models for speech and three for text, switches between them, and shows what is left in **Settings → Groq**.

Voxly watches the keyboard to detect its hotkey, and it types text into other programs. Some antivirus products flag unsigned programs that do this. If that worries you, read the code and build it yourself.

The macOS version is newer than the Windows one. Every release is built and started on a Mac in GitHub Actions, but it has had little everyday use. If something does not work, please [open an issue](https://github.com/shainykowfo/voxly/issues).

### Updates

Voxly asks GitHub for a new version when it starts and every four hours. It downloads the update, checks its signature, and installs it when you quit, when the computer has been idle for ten minutes, or right away if you press **Update** in the sidebar.

The voice agent, "Edit with voice" and the extensions from 0.3 are gone since 0.5. If you need them, [0.3.6](https://github.com/shainykowfo/voxly/releases/tag/v0.3.6) stays available.

## Privacy

- With the speech model installed, Russian and English are recognized on your computer. If there is also a Groq key, the recording goes to Groq too, to check names and other languages. Remove the key, and no recording leaves your computer.
- Without the model, your recording goes to Groq to be turned into text. If "Fix punctuation and wording" is on, the text and your word list go to Groq too.
- The key is stored in Windows Credential Manager or the macOS Keychain.
- History stays on your computer. You can switch it off or set how long it is kept. Recordings are kept only if you turn that on, or when a dictation failed and you may want to retry it.
- To continue your text, Voxly reads up to 40 characters before the cursor. They stay in memory, are never sent or saved, and password fields are skipped. You can switch this off.
- There is no account, no Voxly server and no telemetry. The update check and the model download only go to GitHub.
- **Settings → Data and privacy → Delete everything** removes all of it, including the key.

Do not dictate other people's personal data unless you are allowed to share it with Groq.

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

Tauri 2 and Rust for audio, hotkeys, the text pipeline and pasting. The windows are static HTML, CSS and JavaScript without a framework. The letter layout and the check of the model's answer are plain rules with tests in [`compose.rs`](src-tauri/src/compose.rs).

## License

[MIT](LICENSE). Third-party components are listed in [THIRD_PARTY.md](THIRD_PARTY.md).
