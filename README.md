# Voice Scribe

[한국어](README.ko.md) · [Validation results](docs/validation.md) · [GitHub Issues](https://github.com/kadragon/voice-scribe/issues)

Record microphone or system audio, or import a file. Voice Scribe transcribes locally and writes Markdown with YAML metadata, timestamps and bookmarks. Obsidian can stay closed. Rust runs the app, library and transcription jobs. A Swift bridge handles macOS services.

**[Download Voice Scribe 1.0.2](https://github.com/kadragon/voice-scribe/releases/tag/v1.0.2) for Apple silicon running macOS 15 or later.** Open the DMG and drag Voice Scribe to Applications. The app is ad hoc signed and has no Apple notarization. If macOS cannot verify the developer, follow [Apple’s guidance](https://support.apple.com/en-us/102445) only if you trust the download.

Installation and first launch were verified in a [fresh Apple silicon VM](docs/validation.md#installation-in-a-fresh-apple-silicon-vm). A clean physical Mac remains untested.

**Updating from 1.0.0** — This version has no Sparkle public key. Quit Voice Scribe, open the 1.0.2 DMG, drag Voice Scribe to Applications and choose **Replace**. Launch the copy in Applications. In builds with an update key, use **Settings → General → Check for updates**. Automatic checks are off by default.

## Build from source

Install Xcode, a current stable Rust toolchain with Cargo, Git, CMake and Python 3. From the repository root, build online.

```sh
bash scripts/engine.sh
bash scripts/package.sh
open dist/VoiceScribe-1.0.2.dmg
```

Drag Voice Scribe to Applications and launch it. If macOS blocks the build, check its provenance before proceeding. Keep system security protections enabled.

## First offline note

The interface starts in Korean. Press **⌘,** and select **English** under **메뉴 언어** (Settings → General → Menu language). This updates the app and status menu immediately and persists across restarts. Transcription language and saved notes are independent. System dialogs and low-level diagnostics can retain their original language.

1. Open Settings → General (**⌘,**) and choose writable local folders for recordings and Markdown. The defaults are `Audio` and `Notes` under `~/Library/Application Support/VoiceScribe/`. Leave location off.
2. Download **Cohere Transcribe 2** and confirm it is selected. Downloads require a connection. Wait for installation before disconnecting. For a synthetic sample, run the following with the macOS Yuna voice installed.

   ```sh
   say -v Yuna -o example.aiff "오늘 회의 주제는 독서 모임입니다. 다음 주 화요일에 만납니다."
   afconvert -f WAVE -d LEI16@16000 -c 1 example.aiff example.wav
   ```

3. Disconnect from the network, choose Import (**⌘O**) and select `example.wav`. No microphone access is needed for import. Wait for processing to finish, then open the new `.md` in the Markdown folder. Check the topic and Tuesday meeting date. Keep the original accessible for playback and re-transcription.
4. Review the transcript in Library. Press **⌘F** to search. If an external edit causes a conflict, save a copy to keep both versions. Overwrite replaces the external text. Cancel leaves it alone.

## Recording and privacy

Get permission from everyone before recording. Obtain separate consent before saving a voice profile. Review speaker labels before sharing.

- Choose Microphone, System audio or Microphone + system. Use Check permissions for the microphone. macOS requests system audio access on first use. If denied, review Privacy & Security in System Settings.
- Click the menu bar icon or press **⌥⌘R** to start or stop. Use **⌥⌘B** for a bookmark. Right-click the icon to open Library or Settings.
- Recordings are kept indefinitely by default. Optional 7, 30 or 90 day cleanup permanently removes eligible unpinned app recordings after successful export. Use Pin to protect audio. Favorites alone do not prevent cleanup. Imported originals and Markdown remain. Expired audio cannot be replayed or transcribed again.
- Profiles, saved place coordinates and library metadata stay in local app storage. Optional location lookup can use Apple services. A synced destination may upload files independently. Audio links can reveal local paths. Check notes before sharing.

## Models and licenses

The [MIT license](LICENSE) covers app code. Dependency notices ship in the app’s Resources. Model weights download separately from Hugging Face with SHA-256 verification. Review the terms of each artifact before redistribution.

| Model | Download | License indicated in the app |
| --- | ---: | --- |
| [Cohere Transcribe 2, 2B Q4_K_M](https://huggingface.co/handy-computer/cohere-transcribe-2.0-gguf) · default | 1.40 GB | Apache-2.0 |
| [Whisper Small / Base](https://huggingface.co/ggerganov/whisper.cpp) | 488 / 148 MB | MIT |
| [WeSpeaker](https://huggingface.co/FinDIT-Studio/dia-models) · optional speaker labels | 27 MB | Apache-2.0 |

Report bugs with the app version, macOS version and synthetic reproduction steps. Omit private audio, transcripts, profiles, locations and machine-specific paths.

## Interface and implementation

The Rust interface uses eframe, egui, AccessKit and tray-icon. Following Apple's [Human Interface Guidelines](https://developer.apple.com/kr/design/human-interface-guidelines), the [sidebar](https://developer.apple.com/design/human-interface-guidelines/sidebars) separates library filters from settings. The [toolbar](https://developer.apple.com/design/human-interface-guidelines/toolbars) keeps recording and import accessible across views. Toggle the sidebar with **⌃⌘S**. The UI uses custom controls and macOS system fonts. Swift provides native audio, location and update services. The default [Cohere Transcribe 2](https://huggingface.co/CohereLabs/cohere-transcribe-2.0) runs through transcribe-cpp. Whisper uses whisper.cpp. Speaker recognition uses WeSpeaker through ONNX Runtime.
