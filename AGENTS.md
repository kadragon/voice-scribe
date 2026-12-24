# Voice Scribe

Voice Scribe records or imports audio, transcribes it locally, and writes Markdown notes.
The app targets Apple silicon on macOS 15 or later.

## Where to make changes

- Rust owns the UI (`src/ui.rs`), transcription (`src/engine.rs`, `src/jobs.rs`),
  library state (`src/library.rs`) and Markdown output (`src/notes.rs`).
- Swift handles audio processing in `Sources/ScribeCore/` and macOS services in
  `Sources/VoiceScribe/`. When changing the native interface, check both
  `src/platform.rs` and `Sources/VoiceScribe/Bridge.swift` for matching signatures and ownership.
- Keep Korean and English UI strings in `src/i18n.rs`. Keep the menu language
  independent of the transcription language. Update both READMEs when user instructions change.

## Verification

Run the relevant checks from the repository root on macOS. These commands match
[macOS CI](.github/workflows/mac.yml). The Cargo wrapper sets the deployment target and remaps paths.

```sh
cargo fmt --check
bash scripts/cargo.sh test --locked
swift test --disable-automatic-resolution
```

If `cmake` is not installed, prefix the Rust test command to use a temporary copy:
`uv run --no-project --with cmake bash scripts/cargo.sh test --locked`.

For changes across the bridge, run both suites. For a packaged build, follow
[Build from source](README.md#build-from-source).

## Audio and notes

- Use synthetic audio and temporary library, recording and note folders for tests.
  Obtain explicit permission before capturing microphone or system audio and respect retention limits.
- Keep private recordings, transcripts and location data out of commits and logs.
- For retry or recovery changes, check that original audio and concurrent note edits survive.
  See `Tests/workflow.rs` for examples.
- In [validation results](docs/validation.md), distinguish synthetic input from live capture
  and VM installation from physical Mac testing. Report untested cases explicitly.
