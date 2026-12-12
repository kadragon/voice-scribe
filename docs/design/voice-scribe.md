# Voice Scribe

## Problem Statement

A meeting can start before the recorder has a title or a destination. Afterward, converting audio, recovering context and copying a transcript into Obsidian takes several manual steps. Recordings can contain sensitive speech. Users need searchable, portable transcripts without sending audio to a transcription service or losing the original.

## Solution

Build a macOS menu bar recorder with a separate library window. One click starts capture using the last selected input. The user can enter a topic while recording. Stopping or importing a file queues local transcription and automatic Markdown export. The file stands on its own in a folder chosen by the user, even when Obsidian is closed. Downstream tools own summarization and classification.

## User Stories

- As a meeting participant, I want to capture the first sentence immediately and supply only a topic.
- As a lecturer, I want to import an existing recording without changing the original.
- As an online attendee, I want both sides of the conversation with time references and bookmarks.
- As a returning user, I want to recognize consenting speakers and correct uncertain labels.
- As a multilingual user, I want local models, terminology and a note layout I can change.
- As a vault owner, I want to edit notes independently without losing my changes on re-export.
- As a Mac owner, I want control over disk use, retention, model downloads and updates.

## Implementation Decisions

Ship each milestone publicly in order. Earlier releases retain their behavior unless explicitly extended below. Version targets describe scope, not measured capabilities.

### v0.1 — Record or import and get a note

- Target Apple Silicon first. Use a native Swift app with a menu bar control, global start/stop shortcut and a minimal settings window. Request microphone access during setup. Show capture state, input level and elapsed time only once recording starts. Closing the popover keeps recording. A blank topic falls back to a timestamped untitled name.
- Choose writable export and recording directories independently and persist access across launches. Use local start date, time and offset even across midnight. For imports, distinguish import time from any known recording date. Keep imported files read-only and outside retention management. Explain when later playback requires the source to remain accessible.
- Offer at least two selectable, removable open-weight transcription models with a recommended default, download size, estimated memory and license information. Evaluate multilingual Whisper variants on the same Korean and mixed-language samples before choosing releases. Verify model integrity before activation. Download separately from the app. Run inference offline after installation. Capture must not wait for model loading.
- Maintain a private local library keyed by recording ID with source, timestamps, model revision, transcript segments, job state and export receipt. Persist recoverable audio incrementally. Finalize audio before processing, resume interrupted jobs on relaunch and allow retry without re-recording. Never report silence, lost input or a failed write as successful transcription.
- Write one UTF-8 Markdown file per recording with YAML metadata, title, recording details and time-coded text. Offer an optional local audio link. Sanitize filename components, preserve the topic in the note, suffix collisions and publish complete files atomically. Retry by recording ID without duplicating a successful export. Until conflict handling ships, never replace existing notes.
- Keep managed audio indefinitely by default. Offer 7, 30 or 90 days from successful transcription and export, plus per-recording permanent retention. Show managed disk usage and preview affected files before enabling expiration. Exclude imported, pinned, incomplete, failed and active jobs. Never follow an old path to delete an unrelated replacement. Expiration leaves the transcript and exported note intact.

### v0.2 — Capture online meetings and annotate long recordings

- Select microphone, system audio or both. Request permissions per source and signal any missing input. Align streams to a common media clock before mixing. Surface device loss, interruption and storage errors with the recoverable duration.
- Transcribe completed chunks in the background while recording continues. Prioritize audio writes over inference. Persist chunk progress, reconcile overlapping boundaries, drain the final partial chunk and assemble once in timestamp order. Reuse this path for imports.
- Pause and resume without adding silent gaps. Use elapsed playable audio time for transcript segments, bookmarks and notes. Provide a shortcut for a bookmark without text and allow optional annotations. Include them in Markdown.

### v0.3 — Separate and recognize speakers locally

- Assign anonymous speaker labels within each recording. Export without waiting for names. Allow renaming all turns for one speaker and correcting individual assignments.
- Enroll only with consent and an explicit save action, using a dedicated voice sample or selected speech from a transcript. Store profiles locally outside the vault. Compare future speech locally, leaving ambiguous or weak matches anonymous. Calibrate the matching threshold on held-out known and unknown voices before enabling automatic names.
- Support profile review, correction and deletion. Remove deleted profiles from future matching. Never silently rewrite historical notes. Keep corrections in the library and use a new export until v0.5.

### v0.4 — Capture context and customize output

- With permission, request location once at recording start without blocking capture. Suggest a nearby saved alias or locality, support manual selection, correction and alias creation. Do not infer a room from ambiguous proximity or assign today's location to imported audio. Omit missing locations and never export coordinates.
- Default to Korean and support mixed Korean/English speech, automatic language detection and manual language selection. Provide dictionary editing and TXT/CSV import and export. Pass hints only to compatible models. Show unsupported features and avoid unconditional text replacement.
- Add editable templates with a preview using sample data. Preserve a built-in default. Support title, date, time, duration, location, participants, language, model, source, optional audio link, tags, bookmarks and timed speaker turns. Serialize YAML safely. Reject invalid templates or a missing transcript placeholder before activation. Never execute template code.

### v0.5 — Manage recordings and protect external edits

- Add a searchable library window with playback, processing status, favorites, trash, transcript editing, re-transcription with another model and opening the exported note in Obsidian. Include speaker, place and model management and optional launch at login. Keep favorites distinct from retention pins. Library deletion must not delete vault notes or imported originals.
- Persist the last exported path and content digest. Refresh unchanged files automatically on edits. For an external edit, offer save as new (default), explicit overwrite or cancel. Recheck before replacement. For moves or deletions, confirm the destination. Cancel preserves the local revision and external file. Re-transcription preserves the previous result until successful.

### v1.0 — Stabilize and distribute

- Publish the app under MIT with Korean and English READMEs and GitHub Issues. Keep private recordings, profiles, location data and machine settings out of the repository, diagnostics and release artifacts. Review weight and dependency terms independently.
- Automate DMG builds and GitHub Releases with GitHub Actions. Offer Sparkle updates with verified signatures. Sign and notarize with Apple credentials when available. Report actual distribution status and never advertise an unverified build as notarized. Keep signing material outside source control.

## Alternatives rejected

- A window-first or title-first recorder delays initial capture. A menu-only app makes long transcript editing awkward.
- A cloud API requires connectivity and exports speech. One bundled model ties model upgrades to app updates.
- A vault-only library loses job state when users move notes. Storing all audio there also increases sync volume. Immediate deletion prevents re-transcription.
- End-only processing increases waiting time for long sessions. Streaming captions add UI work without improving the saved document.
- Anonymous-only labels require repetitive naming. Automatic enrollment would create profiles without permission.
- Continuous location tracking collects unnecessary history. Fixed templates and forced substitutions make corrections harder.
- Always overwriting notes risks losing external edits. Always making copies clutters unchanged exports.
- A single large launch delays real use. Store-only distribution would exclude the chosen GitHub release workflow.

## Testing Decisions

Use a shared VoiceScribe Xcode scheme. The planned test command from v0.1 is
`xcodebuild test -scheme VoiceScribe -destination 'platform=macOS'`.
Use the build's compiler diagnostics and run `git diff --check` for whitespace. These commands describe future implementation gates. No app target exists at design time.

Keep three integration seams. Drive recording jobs with timestamped audio fixtures and a controllable clock. Run the real local inference pipeline on consented samples separately from deterministic segment fixtures. Exercise export and retention against real files in temporary directories with a reopened library.

| Release | Evidence required before release |
| --- | --- |
| v0.1 | On a named Mac, check first audio within one second in 19 of 20 warm starts. With networking off and Obsidian closed, export ten recordings/imports to ten parseable files. Inspect first and last speech, midnight rollover, collisions, permission loss, restart and retry. Advance the clock across each retention boundary and verify protected originals byte for byte. |
| v0.2 | Record a 60-minute mixed-source meeting. Verify both streams, a paused interval, bookmarks, boundary phrases and final words exactly once. Force quit and recover all but at most five seconds of captured audio. Target final export within 15 minutes of stop. Record hardware, model, memory and elapsed time. |
| v0.3 | Test both enrollment paths, declined enrollment, unknown speakers, similar voices, correction and deletion across restart. Require no false named assignments on the held-out unknown sample set and report misses separately. |
| v0.4 | Test denied location, nearby aliases, room correction, imports and absence of raw coordinates. Round-trip Korean terms and quoted CSV. Compare preview and saved YAML with punctuation, multiline text and missing fields. Review 50 key utterances across ten samples, targeting at least 45 preserving meaning. |
| v0.5 | Edit, move and remove actual exported notes outside the app. Exercise each conflict choice and a concurrent change during confirmation. Reopen the library and verify playback, search, edits, trash and re-transcription failure recovery. |
| v1.0 | On a clean Mac, install the DMG and update from the prior build. Reject a tampered update. Inspect release contents and document signing, notarization, performance and offline results. |

## Out of Scope

- Summaries, action extraction, classification, knowledge-base processing and automatic changes to other notes.
- Hosted transcription, live captions, silent speaker enrollment, continuous location tracking and App Store distribution.
- Direct implementation, issue filing or publication as part of this design review.

## Further Notes

Start with a ten-minute Korean sample containing English terms, silence and a final sentence near the end. Compare candidate models on identical audio and publish measurements without private recordings. Treat the timing and quality targets above as proposed release gates, not benchmark results. User-selected folders may sync independently of the app. Explain that distinction during setup.
