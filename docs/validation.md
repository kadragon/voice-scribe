# Voice Scribe 1.0.x validation

**[1.0.2](https://github.com/kadragon/voice-scribe/releases/tag/v1.0.2) is public. Some device and distribution checks remain open.** Tested on an Apple M3 Pro with 36 GiB unified memory, macOS 27 and Xcode 27.2. See the [design gates](design/voice-scribe.md). All transcription and speaker inputs were synthetic. No participant recordings were evaluated. The earlier microphone timing probe retained no audio.

## Results by release gate

| Gate | Observed result | Still open |
| --- | --- | --- |
| v0.1 · capture | Before the Rust conversion, the native microphone probe received first audio in 0.212–0.219 s for 20/20 warm starts against a target of 19/20 under one second. The current native suite passed 12 tests with the one-hour fixture enabled including controlled microphone denial, mixed host-time alignment, pause, drift and input loss. | Repeat latency from the packaged menu and shortcut. Exercise live permission revocation and retry. |
| v0.1 · offline export | Rust ran with `sandbox-exec` denying `network*`. Five imports and five decoded recording journals produced ten Markdown files. The 23.10 s suite also exercised speaker calibration and rejected silence and a missing source. The test parsed each YAML header, checked first and last phrases and speaker labels, compared input bytes, then reopened ten entries. | This bypassed live recording. A clean install through first offline export with Obsidian closed remains unverified. |
| v0.1 · files | Temporary files covered ten colliding names, a start at 23:59:59 spanning midnight, interrupted export receipts and reopened entries. At 7/30/90 days, cleanup preserved pinned, incomplete, replaced and imported files and retained notes. A read-only destination failed without a receipt and a retry after restoring permissions published exactly one note. | Verify destination permission loss and retry through the GUI. |
| v0.2 · duration | A 3,600 s synthetic PCM stream took 42.65 s after model load. Draining the last chunk took 0.349 s. Each of three phrase markers occurred 120 times as expected. The packaged app exported a closed one-hour journal in 45.00 s. | A live 60-minute mixed meeting with both streams, pauses, bookmarks and final words exactly once remains untested. The 15-minute target remains unverified for live capture. |
| v0.2 · recovery | An accelerated two-input test recovered 3,600 s after killing the writer. The app then recovered a second forced exit during inference and exported one note in 42.58 s from relaunch. Four mid-block kills each left a journal 0.1 s short of the latest microphone input. Finalization survived retry and detected replacement audio. | No timed force quit during device capture. The maximum five-second loss bound is unverified. |
| v0.3 · speakers | Rust WeSpeaker evaluation gave 0 false names in 6 unknown clips and 0 misses in 1 known clip. Consent refusal, calibration, persistence and profile deletion passed fixture tests. | Worker tests exercised enrollment samples and selected turns. Saving from both interfaces and matching similar natural voices remain unverified. |
| v0.4 · context | Korean TXT and quoted CSV round trips passed. Rendered Markdown matched saved text with punctuation, a multiline title and missing fields. An undated import omitted the recorded date. | Tests checked unique and ambiguous nearby aliases, manual corrections, imports and coordinate omission. Live location permission denial and a visual preview comparison remain open. |
| v0.4 · meaning | Manual review counted 49/50 utterances preserving meaning with Cohere Transcribe 2, above the synthetic target of 45/50. All 40 topic, scheduling, attendance and closing sentences retained their meaning. Nine of ten tool names were recognizable, including phonetic spellings. GitHub became “직허브”. | No natural-speech accuracy estimate. |
| v0.5 · library | Tests edited, moved and deleted real temporary notes. Cancel preserved edits and copy retained the source. When the file changed again during overwrite confirmation, the stale confirmation preserved the concurrent edit and triggered another conflict. Overwrite succeeded after fresh confirmation. Reopening preserved search results, trash state and prior turns after simulated retry failure. | Playback controls, edits, retry and search were exercised in the app. Output fidelity, Korean IME entry and opening a note in Obsidian remain unverified. |
| v1.0 · distribution | The local ad hoc build passed app signature checks, the packaging script’s path and file filters and disk image checksum verification. Sparkle verified a temporary-key signed feed and disk image and rejected modifications to both. The isolated Sparkle upgrade and the published 1.0.1 → 1.0.2 upgrade passed. The public DMG matched the CI artifact byte for byte. A fresh Apple silicon VM verified installation, first launch with per-app approval, and manual replacement from 1.0.0 to 1.0.2. | Developer ID signing, Apple notarization, and installation on a clean physical Mac remain open. The file filters are a limited privacy check. |

## Review regressions

The review suite checks that a failed re-transcription keeps its original audio even after exporting an edited prior result. Restarting a pending copy preserves the original note and any unrelated file at the intended path. Trashed queued entries can be restored. Recovery waits for unfinished live work on the same recording. The packaging check reads the signed app entitlements and requires microphone input on the app.

## Packaged app smoke test

Mounted the verified DMG read-only, copied the app, verified its signature, and started it with an empty test home and network access denied. The initial UI was Korean. Selecting English changed navigation and settings immediately. On relaunch English persisted. A local copy of the verified model was supplied before relaunch, bypassing the download UI. Switching back to Korean and importing a 13-second synthetic WAV produced a note with ordered timestamps, the first and last phrases and Korean transcription language. Marking the item as a favorite, moving it to Trash, restoring it and opening Favorites preserved its text and favorite flag. This test did not use a fresh Mac or exercise Gatekeeper on a downloaded app.

A second isolated home exercised the actual download UI. The app downloaded Whisper Base and Cohere Transcribe 2 and the installed SHA-256 digests matched the pinned values. A subsequent local build opened the same library offline. The README example produced both Korean sentences verbatim with Cohere. The playback button changed to Stop and returned to Play. Removing the test copy of Cohere selected Base and preserved the existing result. Re-transcribing replaced 회의 with 헤이 but retained 독서 모임 and 다음 주 화요일. The import time was marked explicitly and no recording date appeared in the note.

After restarting with a deliberately corrupted test copy of Base, re-transcription failed its checksum and retained the old turns and the exact note digest. Restoring the original model and retrying succeeded. An English text correction and speaker name edit updated the existing file and survived restart and search. The automation tool could not reliably enter Korean in the editor. The updated download code installed WeSpeaker, selecting a turn opened enrollment with Save disabled and cancellation left an empty profile list.

## Manual replacement from public 1.0.0

The macOS package job runs `bash scripts/test-install.sh dist/*.dmg` on a fresh hosted runner before publication. It checks the public DMG against the SHA-256 published with 1.0.0, copies the app into an empty temporary Applications directory, then replaces the entire bundle with the candidate. Each copy must match its mounted source, including file contents and symlinks. After ejecting each image, the test checks the installed signature, executable and bundle identifier.

Public 1.0.0 is ad hoc signed, unnotarized and lacks a Sparkle public key. Its first replacement requires a manual download. Both images can have build number 10000. This checks file installation and replacement only. It does not launch the app, exercise Gatekeeper on a clean Mac or prove an automatic version upgrade. The disposable-key test below is separate from production signing.

The [package run for fd2e349](https://github.com/kadragon/voice-scribe/actions/runs/48962247606) produced an ad hoc signed candidate (10000). On macOS 27.0.1 (26A434, arm64), the replacement test passed with this artifact. Its embedded 32-byte public key matched the repository variable. The app requires a signed feed and verification before extraction. The run skipped production signing and publication because it was a manual workflow run.

## Installation in a fresh Apple silicon VM

On 2026-12-12, the test operator used a fresh macOS 27.2.1 (26B131, arm64) guest in Tart 2.43.0 on Apple silicon. The guest used Korean, with no migration or Apple Account. Safari downloaded both DMGs from the official GitHub releases. SHA-256 computed in the guest matched the published digests. Build numbers came from bundle inspection of the matching DMGs.

| Release | Build | DMG SHA-256 |
| --- | --- | --- |
| [1.0.0](https://github.com/kadragon/voice-scribe/releases/tag/1.0.0) | 10000 | `76289d744b566e92383e4f2d296d01ccc269b3145b3918fba738c808e1c4a131` |
| [1.0.2](https://github.com/kadragon/voice-scribe/releases/tag/v1.0.2) | 10002 | `581837750d110871c230ddcb83e3ca06ae2fef8f4422abac1461b34cca47a60a` |

The operator copied 1.0.0 to Applications in Finder and confirmed its version in Get Info. Gatekeeper blocked the first launch because Apple could not verify that the app was free of malware. After an authorized per-app **Open Anyway** in Privacy & Security and local authentication, 1.0.0 opened to General settings in Korean. The operator denied microphone access when a recording attempt triggered the prompt, leaving a zero-duration interrupted entry.

After quitting 1.0.0, the operator copied 1.0.2 to Applications and chose **Replace** in Finder. Get Info confirmed the installed version. Gatekeeper displayed the same warning on first launch. The operator repeated the authorized per-app approval and local authentication. Version 1.0.2 opened to All Recordings, where the interrupted entry was still visible. Both exceptions were granted inside the guest under its existing Gatekeeper policy.

The guest had no audio passthrough. This run covered installation and manual replacement in a VM. A clean physical Mac, audio capture or recovery, transcription, and automatic updating were outside this run.

## Published Sparkle upgrade

The [1.0.1 (10001)](https://github.com/kadragon/voice-scribe/actions/runs/48964406121) and [1.0.2 (10002)](https://github.com/kadragon/voice-scribe/actions/runs/48964754285) tag jobs used the existing GitHub Actions variable and secret for Sparkle signing. Both checked replacement from public 1.0.0, verified the signed feed and DMG and rejected modified copies before publication. Both apps are ad hoc signed and unnotarized.

On macOS 27.0.1 (26A434, arm64), the downloaded feeds and DMGs matched their GitHub SHA-256 digests. Both apps carried the same public key. CryptoKit verified each DMG against its feed signature.

| Release | DMG SHA-256 |
| --- | --- |
| [1.0.1](https://github.com/kadragon/voice-scribe/releases/tag/v1.0.1) | `b22d7e4e2f0f2b3a827768990d4adf1ed367f033c3a68963852d8dd46a1426e4` |
| [1.0.2](https://github.com/kadragon/voice-scribe/releases/tag/v1.0.2) | `581837750d110871c230ddcb83e3ca06ae2fef8f4422abac1461b34cca47a60a` |

In a temporary Applications directory, **Settings → General → Check for updates** in the unmodified 1.0.1 app offered 1.0.2 from the public GitHub feed. Sparkle logged successful EdDSA checks for the feed and update. It continued after a stale download bookmark warning. Reopening **Check for updates** brought **Install and Relaunch** to the front. The relaunched app passed `codesign --verify --deep --strict`, matched the target Info.plist and executable SHA-256, and reported 1.0.2 as current. Automatic checks are off by default.

## Isolated Sparkle upgrade

Two local builds with different executables were copied to a temporary workspace. Only the test copies used an isolated bundle identifier, a disposable Ed25519 key and a loopback feed. The earlier executable was labeled 1.0.0-beta (9999) for the test. The later image was labeled 1.0.0 (10000). Sparkle fetched the signed appcast and DMG, offered the update, installed it, relaunched and reported that the app was up to date on the next check. The executable SHA-256 after relaunch matched the target copy. The test server was stopped and the temporary private key removed. This validates the updater path between local candidates, including a run after the shortcut changes. The distributed local DMG contains no public update key.

## Synthetic capture from the app

A separate test copy substituted timed 16 kHz audio from the synthetic ten-minute fixture for hardware callbacks. Neither microphone nor system capture was opened. The production writer, Rust UI, job queue and exporter ran offline. The toolbar started mixed capture. The elapsed display stayed at eight seconds while paused. A forced exit at 39.7 seconds left 39.7 seconds in the journal, 18.44 seconds of persisted transcription progress, the entered topic and two bookmarks. After relaunch, the recovery button produced one WAV and one note with both bookmarks (00:00:08 and 00:00:09). Focused ⌥⌘R and ⌥⌘B generated another recording and one untitled bookmark. This does not prove system-wide event delivery when another app has focus.

## Closed journal and partial input blocks

On macOS 27.0.1, a separate run used the same accelerated two-input fixture described below. The writer closed normally. Starting immediately after the generator exited, the harness queued the journal with two bookmarks in an isolated library and launched the packaged app with networking denied. It polled the saved entry every 100 ms. Cohere Transcribe 2 reached `Complete` in 45.00 s, including startup, WAV finalization, transcription and export. This excludes writer shutdown and bypasses the Stop button. The WAV held 57,600,000 frames. The single note contained each bookmark once and 120 occurrences each of 오늘, 화요일 and 마지막. Turn starts were ordered and the last turn at 00:59:58 ended with “마지막 문장입니다.”

Four more runs sent SIGKILL immediately after the microphone callback and before its matching system callback. At 5.0, 1,800.0, 1,800.1 and 3,600.0 seconds of microphone audio (excluding the pause), the journals contained 4.9, 1,799.9, 1,800.0 and 3,599.9 seconds respectively. Each matched the corresponding prefix of the normally closed WAV’s PCM byte for byte. The missing 3,200 bytes in each run represent one unpaired 100 ms block. These checks measured journal contents only. They did not reopen the four entries in the app or test delayed device callbacks.

## Forced termination with synthetic buffers

A one-off harness compiled the production CaptureWriter, AudioStreamConverter and Mixer with optimization. It fed the ten-minute synthetic fixture six times in 100 ms blocks at 16 kHz. The two inputs carried the same speech with alternating 0.75 and 1.25 gain factors. A ten-second timestamp gap at minute 30 was bracketed by pause and resume. The writer received SIGKILL after the last callback without closing the file. The packaged app loaded a seeded recording entry as interrupted with 57,600,000 frames. The harness queued recovery using the saved entry, with two fixture bookmarks. It killed the app after 57.59 s of persisted inference progress, then relaunched offline. One note contained 120 occurrences each of 오늘, 화요일 and 마지막, both bookmarks once, a duration of 01:00:00 and ordered turns. The last turn started at 00:59:58. This measures recovery after a specific callback, not a worst-case bound. It bypasses device drivers, shortcut input, the recovery button and real-time scheduling.

## Interpreting the measurements

The [sample generator](../scripts/samples.py) uses macOS Yuna for ten Korean scripts of five sentences each, varying the topic and English term. The long run repeats a ten-minute padded sequence six times. The [Rust evaluator](../examples/evaluate.rs) starts its timer after loading the model and omits capture, speaker labeling and note export. The long run logged 88.59 s wall time and a 328,959,896-byte peak process footprint. The ten short samples took 3.78 s after load, with 57.02 s wall time and a 279,676,776-byte peak process footprint. Process measurements do not establish total Metal or unified memory requirements.

Separate Whisper CLI runs on the ten short samples plus the ten-minute fixture took 11.98 s for Base and 18.65 s for Small, with peak process footprints of 542,622,968 and 1,033,799,312 bytes respectively. Both reached the final sentence. Durations and execution paths differ from the Cohere runs, so these figures cannot rank the models directly.

The [speaker evaluator](../examples/voices.rs) enrolled one synthetic voice. Two of three unknown voices contributed separate calibration clips. All six evaluation utterances were held out, but only one unknown voice was entirely unseen. An earlier Swift prototype missed its one known clip. Results above use the Rust pipeline unless explicitly marked.

## Reproduction

From a built checkout, run the standard suites. The ignored offline test requires additional local files.

```sh
TEST_RUNNER_VOICE_SCRIBE_LONG_CAPTURE=1 xcodebuild test -scheme VoiceScribe -destination 'platform=macOS'
bash scripts/cargo.sh test --locked
```

Install the Korean Yuna, Eddy, Flo and Reed voices. Place verified copies of the downloaded `cohere.bin` and `speaker.onnx` in `.build/`. Use only synthetic inputs. The offline test expects the release bridge at `.build/out/Products/Release/libVoiceScribe.dylib` and a temporary directory on the same volume as the models.

```sh
python3 scripts/samples.py
bash scripts/cargo.sh build --locked --example evaluate --example voices
/usr/bin/time -l target/debug/examples/evaluate
/usr/bin/time -l target/debug/examples/evaluate --long
target/debug/examples/voices
bash scripts/cargo.sh test --locked --bin voice-scribe --no-run
# Substitute the test executable path printed by the preceding command.
sandbox-exec -p '(version 1)(allow default)(deny network*)' \
  target/debug/deps/voice_scribe-HASH --ignored --exact jobs::tests::offline_pipeline
bash scripts/test-update.sh dist/VoiceScribe-1.0.0.dmg
```

The signature test uses a disposable key and a temporary DMG copy. Never publish its test signature.
