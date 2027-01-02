# Contributing to Voice Scribe

[한국어 안내](#한국어-안내)

Bug reports and pull requests are welcome in English or Korean. For a large change,
open an issue first so we can agree on the approach.

## Keep private data out

Issues, pull requests and their attachments are public. Never include:

- real recordings or transcripts, even short excerpts
- voice profiles or speaker names
- saved places or coordinates
- machine-specific paths, such as your home folder (write `~` instead)

Check screenshots, logs and exported notes too. Notes can link to audio by its local path.
Use synthetic audio and made-up text in tests and examples.

## Prerequisites

- Apple silicon Mac with macOS 15 or later
- Xcode, selected with `xcode-select` (the Command Line Tools alone are not enough)
- Current stable Rust with Cargo and rustfmt
- Git, CMake and Python 3

The first build needs an internet connection to download dependencies.

## Check your change

Run these from the repository root. [CI](.github/workflows/ci.yml) runs the same checks on pull requests,
except that it skips the Rust and Swift jobs when only `README.md` or Markdown in `docs/` changes:

```sh
git diff --check main
cargo fmt --check
bash scripts/cargo.sh test --locked
swift test --disable-automatic-resolution
```

Use `scripts/cargo.sh` rather than plain `cargo` to build and test. It sets the macOS
deployment target and keeps local paths out of the binaries. The tests need no speech models
or microphone access.

## Build the app

```sh
bash scripts/engine.sh
bash scripts/package.sh
```

The DMG is written to `dist/`. Without a signing identity, the app is ad hoc signed.
Pull request CI does not build the package, so run this if you change packaging or dependencies.

See [AGENTS.md](AGENTS.md) for where the code lives and the rules for handling audio and notes.

## Report a bug

Open an [issue](https://github.com/kadragon/voice-scribe/issues) with:

1. The Voice Scribe version, or the commit if you built it, and your macOS version and Mac model.
2. The transcription model and the relevant settings.
3. Numbered steps that reproduce the problem with synthetic audio.
4. What you expected and what happened, including the error text with private data removed.

You can make synthetic audio with the built-in macOS voices:

```sh
say -o example.aiff "The book club meets next Tuesday."
afconvert -f WAVE -d LEI16@16000 -c 1 example.aiff example.wav
```

Include the commands and the sentence you used so others can recreate the file. If the
problem only happens with a real recording, describe its length, format and source
without attaching or quoting it.

## 한국어 안내

이슈와 PR은 한국어로 써도 됩니다. 큰 변경은 먼저 이슈로 방향을 상의해 주세요.

- **개인정보:** 실제 녹음과 전사문, 화자 프로필, 위치, 홈 폴더 같은 개인 경로는 이슈와 PR에 절대 올리지 마세요. 스크린샷과 로그, 내보낸 노트도 확인하세요.
- **준비물:** macOS 15 이상을 쓰는 Apple Silicon Mac, Xcode, 최신 안정판 Rust, Git, CMake, Python 3이 필요합니다.
- **검사와 빌드:** PR을 올리기 전에 [Check your change](#check-your-change)의 명령을 실행하세요. 앱은 [Build the app](#build-the-app)의 명령으로 빌드합니다.
- **버그 제보:** 앱과 macOS 버전, 합성 음성으로 재현하는 순서, 기대한 결과와 실제 결과를 적어 주세요. 합성 음성은 위의 `say` 명령으로 만들 수 있습니다.
