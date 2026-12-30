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
| windows, windows-sys | MIT OR Apache-2.0 |
| sherpa-onnx (with ONNX Runtime, statically linked) | Apache-2.0 (ONNX Runtime: MIT) |
| tar, bzip2, sha2 | MIT OR Apache-2.0 |
| core-foundation, security-framework (macOS) | MIT OR Apache-2.0 |
| objc2, objc2-foundation (macOS) | MIT |
| objc2-app-kit, dispatch2 (macOS) | Zlib OR Apache-2.0 OR MIT |

Transitive dependencies can be listed with `cargo tree` (and their licenses with `cargo license`).

## Data

`src-tauri/src/words.bloom` is a Bloom filter: it only tells whether a word exists. It was made from the word forms of two LibreOffice dictionaries.

| Dictionary | License |
|---|---|
| ru_RU, Alexander I. Lebedev (modified: reduced to a filter) | BSD, see below |
| en_US, SCOWL by Kevin Atkinson | [licenses/SCOWL.txt](licenses/SCOWL.txt) |

```
* Copyright (c) 1997-2008, Alexander I. Lebedev

All rights reserved.

Redistribution and use in source and binary forms, with or without
modification, are permitted provided that the following conditions
are met:
* Redistributions of source code must retain the above copyright
  notice, this list of conditions and the following disclaimer.
* Redistributions in binary form must reproduce the above copyright
  notice, this list of conditions and the following disclaimer in the
  documentation and/or other materials provided with the distribution.
* Modified versions must be clearly marked as such.
* The name of Alexander I. Lebedev may not be used to endorse or promote
  products derived from this software without specific prior written
  permission.

THIS SOFTWARE IS PROVIDED BY THE COPYRIGHT HOLDERS AND CONTRIBUTORS "AS IS"
AND ANY EXPRESS OR IMPLIED WARRANTIES, INCLUDING, BUT NOT LIMITED TO, THE
IMPLIED WARRANTIES OF MERCHANTABILITY AND FITNESS FOR A PARTICULAR PURPOSE
ARE DISCLAIMED. IN NO EVENT SHALL THE COPYRIGHT OWNER OR CONTRIBUTORS BE
LIABLE FOR ANY DIRECT, INDIRECT, INCIDENTAL, SPECIAL, EXEMPLARY, OR
CONSEQUENTIAL DAMAGES (INCLUDING, BUT NOT LIMITED TO, PROCUREMENT OF
SUBSTITUTE GOODS OR SERVICES; LOSS OF USE, DATA, OR PROFITS; OR BUSINESS
INTERRUPTION) HOWEVER CAUSED AND ON ANY THEORY OF LIABILITY, WHETHER IN
CONTRACT, STRICT LIABILITY, OR TORT (INCLUDING NEGLIGENCE OR OTHERWISE)
ARISING IN ANY WAY OUT OF THE USE OF THIS SOFTWARE, EVEN IF ADVISED OF THE
POSSIBILITY OF SUCH DAMAGE.
```

## Downloaded on request

| Model | License | Source |
|---|---|---|
| GigaAM v4 (SaluteDevices), converted for sherpa-onnx | MIT | https://github.com/salute-developers/GigaAM, https://github.com/k2-fsa/sherpa-onnx |

## Services

Recognition of other languages and text editing run on Groq (https://groq.com) with the user's own API key, which is kept in
Windows Credential Manager or the macOS Keychain. Nothing else is contacted except GitHub for updates and the speech model.
