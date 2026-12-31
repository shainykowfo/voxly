# Changelog

## 0.8.4

- Fixed: when the computer was busy with other work, a three-second phrase could take 4 to 17 seconds. If the speech model on the computer has no answer after 1.5 seconds and you have a Groq key, Voxly takes whichever comes first, its own text or the one from Groq
- Voxly gets processor time ahead of background work, and Windows no longer slows it down to save power

## 0.8.3

- Fixed: on a busy computer Voxly could keep recording after you let go of the key, ignore Esc for seconds and then throw the text away. The keys no longer wait for the little window, and how long you held the key is measured by the key itself
- If Windows loses the moment you let go of the key, Voxly notices within a fraction of a second and finishes the recording
- A key that Windows reported as pressed forever no longer blocks dictation until a restart

## 0.8.2

- Touching another key while you hold the dictation key and talk no longer throws the recording away. Only AltGr combinations typed at once, like AltGr+Q, still cancel it
- In double-tap mode a single tap used to stop listening without a word. Now Voxly says what to do: hold the key while you talk, or tap it twice
- The log says why a recording was cancelled

## 0.8.1

- "Learn words I correct" no longer remembers a half-finished edit or a typo: everyday words are never relearned, and a fix counts only after you have stopped changing it
- Words before "то есть" stay in the text. It explains far more often than it corrects, and Voxly used to drop what was said before it
- "н восемь" is written as n8n

## 0.8.0

**Names**
- Voxly knows how about 500 apps, services and technical terms are spelled. Say "открой гитхаб" or "клод код" and get GitHub and Claude Code, without adding anything to your dictionary
- A word that sounds like a known name is corrected only if it does not exist in Russian or English, so everyday words stay as they are
- Names from the title of the window you are typing in are recognized too

**Text**
- Corrections are understood while you speak: "at five, no, at six" becomes "at six". A plain "there is no time, no money" stays untouched
- Lists, numbers and punctuation spoken aloud are handled more carefully in Russian, English and German

**Speed**
- When you release the key after you have finished speaking, Voxly no longer waits a quarter of a second
- Long phrases are recognized at every longer pause, so less is left to do at the end
- The speech model stays ready for an hour if the computer has enough free memory

**Pasting**
- Pasting was checked in Notepad, browsers and terminals. The clipboard gets its text, picture or files back
- Rustling and background noise no longer turn into stray words

## 0.7.0

**Recognition on your computer**
- Voxly can now recognize Russian and English by itself, with the open GigaAM v4 model. On our recordings of live Russian speech it makes less than half the mistakes of Whisper large v3. There is no daily limit, and it works without the internet
- The model is one download of 167 MB: Settings, Voice, or the button on the Home page. A Groq key is no longer required for these two languages
- Long speech is recognized while you are still talking, so the text appears about a second after you finish, even after ten minutes
- With a Groq key both work together: Whisper hears other languages and unfamiliar names. A German or English phrase inside Russian speech is listened to separately, so it no longer gets lost
- Very quiet and distant speech is no longer rejected as silence
- With the model installed, one dictation can last up to 20 minutes

**Dictation**
- Say "press enter" at the end, and Voxly presses Enter after pasting ("нажми энтер", "drück Enter")
- Voxly continues the text that is already in the field: it adds the missing space and does not start a new sentence in the middle of yours
- New option: music and videos go silent while you speak

## 0.6.1

**Recognition**
- With a quiet microphone the ends of phrases were cut off before recognition. The silence threshold now follows the room, and quiet speech is raised to a normal level first
- Sound is converted to 16 kHz with a proper filter, so "s", "sh" and "ch" stay clean
- While the microphone is warm, the moment just before the key press is kept, so the first word is not lost
- New option in Settings, Voice: keep the microphone ready all the time
- Short phrases also go to the most accurate model while the daily limit allows

**Shortcuts**
- Click a shortcut and press any key: Insert, Home, Caps Lock, media keys and, on Windows, the side buttons of the mouse work too
- Keys you type with need Ctrl or Alt. Voxly says so and waits for another key. Before, it silently saved a different shortcut
- Shortcuts now also work while the Voxly window itself is active
- The list of ready-made keys is gone, "Same as Dictate" stays as a button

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
