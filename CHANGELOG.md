# Changelog

## 0.6.0

**Shortcuts**
- You can set Hands-free to the same key as Dictate. Tap the key to start listening, tap it again to finish, or hold it and talk
- Every shortcut row now has a list of ready-made keys next to it, without recording anything
- The shortcut is shown while you press the keys
- Recording a shortcut cancels when you press Esc, click outside, leave the page or switch to another window. It also cancels by itself after 8 seconds, so the keyboard never stays blocked
- A mistake is shown right under the shortcut row that caused it

**Recognition**
- Long pauses inside a hands-free recording are shortened before sending, so long speech fits the limit
- Made-up subtitle credits are removed even when they appear in the middle of the text
- Speech missed after a long pause is sent again and put back in its place
- Almost correct names from your dictionary are fixed by their sound
- Cleaned text keeps your words closer when there is no self-correction

**Dictation**
- After you release push-to-talk, Voxly records a moment more, so the last word is not cut off
- With a hands-free recording, Right Alt plus another key (for example AltGr+Q for @) types the symbol and does not stop the recording
- Tap and hold timings are calmer: in one-tap mode a hold under 400 ms starts hands-free listening, in double-tap mode the second tap is waited for 450 ms

## 0.5.1

- Update button in the sidebar: check, download and install without opening GitHub

## 0.5.0

Voxly does one thing now: dictation. It got smarter about text and lighter in the background.

**New**
- Letters: a greeting and a sign-off are recognized by themselves and laid out on their own lines, in any app. Mixed languages work, so a Russian letter can end with "Liebe Grüße"
- Punctuation, lists, corrections ("no wait, Tuesday") and run-on speech are handled by a better model, and every answer is checked against what you said
- Automatic choice of the model: the fastest one for short phrases, the most accurate one for longer speech. When a free limit runs out, Voxly takes the next model
- Failed dictations are saved and can be tried again from the history
- History: fix a text and paste it again, see what was heard, select and delete several, undo, full keyboard control
- Voxly offers to remember a word after you fix it
- The next dictation in the same field continues with a space
- Settings can be exported, imported and reset. One button deletes everything
- New, simpler window that also works at 200% zoom
- Less memory in the background: the window is removed when you close it

**Fixed**
- A shortcut could stop working after the lock screen or an administrator window
- The old clipboard content could be pasted instead of the text in slow apps
- Two dictations in a row could arrive in the wrong order
- A longer shortcut was ignored when a shorter one shared its keys
- Links did not open on macOS
- After a crash or a forced restart Voxly could fail to start

**Removed**
- Voice agent, "Edit with voice", clipboard history, color picker, keep awake and the process list. They did not work well enough. 0.3.6 stays available if you need them. Your settings from 0.3 are kept in a copy next to the new ones

## 0.3.6

- macOS version for Apple Silicon and Intel
- Automatic updates: a new version downloads by itself and installs when you quit or step away

## 0.3.2

The first release with a main window and an agent.

- Main window with history, search, statistics, styles, dictionary and snippets
- Agent that reads the active window, acts, checks the result and asks before risky steps
- Edit selected text by voice
- Choice of model provider for the agent, plus MCP servers
- Extensions: clipboard history, color picker, keep awake, processes
- New icon and a calmer interface in dark and light

## 0.2.2

- Push-to-talk dictation from the tray
