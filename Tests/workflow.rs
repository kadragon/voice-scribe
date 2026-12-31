use anyhow::Result;
use std::{fs, path::Path};
use voice_scribe::{
    engine::*,
    library::*,
    notes::*,
    speaker::{Learning, Profile, Samples},
};
const NOW: i64 = 1700000000;
fn fixture(root: &Path) -> Result<(Settings, Entry)> {
    let (s, _) = load(root)?;
    let mut e = Entry::new(&s);
    e.topic = "../A:B / 한국어\n# {{title}}".into();
    e.start = "2026-12-12T23:59:59+09:00".parse()?;
    e.frames = 3 * RATE;
    wave(&e.audio, std::iter::repeat_n(700, e.frames))?;
    e.original = Some(Identity::read(&e.audio)?);
    e.turns = vec![
        Turn {
            start: RATE,
            end: RATE * 2,
            text: "First".into(),
            speaker: "A".into(),
            profile: None,
        },
        Turn {
            start: RATE * 2,
            end: RATE * 3,
            text: "Last".into(),
            speaker: "A".into(),
            profile: None,
        },
    ];
    e.marks.push((RATE, "Note".into()));
    Ok((s, e))
}
#[test]
fn ten_notes_and_interrupted_receipts() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    for n in 1..=10 {
        let (s, mut e) = fixture(root)?;
        publish(root, &mut e, &s, Choice::Auto, NOW)?;
        let path = e.receipt.as_ref().unwrap().path.clone();
        assert_eq!(path.parent(), Some(s.export.as_path()));
        let text = fs::read_to_string(&path)?;
        assert_eq!(text, render(&e, DEFAULT, false)?);
        let doc: serde_yaml_ng::Value =
            serde_yaml_ng::from_str(text.split("---\n").nth(1).unwrap())?;
        assert_eq!(doc["title"], e.topic);
        assert_eq!(doc["recorded"], "2026-12-12T23:59:59+09:00");
        assert!(doc["location"].is_null());
        assert!(
            text.contains("[00:00:01] Note") && text.contains("First") && text.contains("Last")
        );

        // Retry the original filename and one- and two-digit collision suffixes.
        if !matches!(n, 1 | 2 | 10) {
            continue;
        }
        e.publishing = e.receipt.take();
        e.phase = Phase::Exporting;
        e.save(root)?;
        let (_, entries) = load(root)?;
        assert_eq!(entries.len(), n);
        let mut e = entries.into_iter().find(|item| item.id == e.id).unwrap();
        publish(root, &mut e, &s, Choice::Auto, NOW)?;
        assert_eq!(e.receipt.unwrap().path, path);

        // A recovered note should still accept edits after another restart.
        if n == 1 {
            let mut recovered = load(root)?.1.remove(0);
            assert_eq!(recovered.phase, Phase::Complete);
            recovered.turns[0].text = "Revised".into();
            publish(root, &mut recovered, &s, Choice::Auto, NOW)?;
            assert!(fs::read_to_string(&path)?.contains("Revised"));
        }
    }
    assert_eq!(fs::read_dir(root.join("Notes"))?.count(), 10);
    Ok(())
}
#[test]
fn retention_removes_verified_journal() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    let (s, mut e) = fixture(root)?;
    let pcm = 700i16.to_le_bytes().repeat(e.frames);
    fs::write(e.journal(), &pcm)?;
    publish(root, &mut e, &s, Choice::Auto, NOW)?;
    let mut e = load(root)?.1.remove(0);
    let at = NOW + 7 * 86_400;
    e.expire(7, at - 1)?;
    assert_eq!(fs::read(e.journal())?, pcm);
    e.expire(7, at)?;
    assert!(!e.journal().try_exists()?);
    assert!(!e.audio.try_exists()?);
    assert!(e.receipt.unwrap().path.is_file());
    Ok(())
}

#[test]
fn protected_retention_and_replacements() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    for days in [7, 30, 90] {
        let (s, mut e) = fixture(root)?;
        publish(root, &mut e, &s, Choice::Auto, NOW)?;
        let bytes = fs::read(&e.audio)?;
        let at = NOW + days * 86400;
        for phase in [
            Phase::Recording,
            Phase::Interrupted,
            Phase::Queued,
            Phase::Processing,
            Phase::Failed,
            Phase::Exporting,
            Phase::Conflict,
        ] {
            e.phase = phase;
            e.expire(days, at)?;
            assert_eq!(fs::read(&e.audio)?, bytes);
        }
        e.phase = Phase::Complete;
        e.pin = true;
        e.expire(days, at)?;
        e.pin = false;
        e.favorite = true;
        e.expire(0, at)?;
        e.expire(days, at - 1)?;
        assert_eq!(fs::read(&e.audio)?, bytes);
        e.expire(days, at)?;
        e.save(root)?;
        assert!(!e.audio.exists());
        assert!(fs::read_to_string(&e.receipt.unwrap().path)?.contains("First"));
        assert!(
            load(root)?
                .1
                .iter()
                .any(|e| e.expired && e.favorite && e.matches("last"))
        );
        let (_, mut e) = fixture(root)?;
        publish(root, &mut e, &s, Choice::Auto, NOW)?;
        fs::remove_file(&e.audio)?;
        let other = vec![13; bytes.len()];
        fs::write(&e.audio, &other)?;
        e.expire(days, at)?;
        let mut imported = Entry::import(&s, e.audio.clone())?;
        imported.turns = e.turns;
        imported.trash = true;
        publish(root, &mut imported, &s, Choice::Auto, NOW)?;
        imported.expire(days, at)?;
        assert_eq!(fs::read(&e.audio)?, other);
        assert!(!imported.known_date);
        assert!(!render(&imported, DEFAULT, false)?.contains("recorded:"));
    }
    Ok(())
}
#[test]
fn conflict_choices_and_recheck() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    let (s, mut e) = fixture(root)?;
    let write = |e: &mut Entry, c| publish(root, e, &s, c, NOW);
    write(&mut e, Choice::Auto)?;
    let path = e.receipt.as_ref().unwrap().path.clone();
    e.topic = "Changed".into();
    write(&mut e, Choice::Auto)?;
    assert!(fs::read_to_string(&path)?.contains("Changed"));
    fs::write(&path, "external")?;
    write(&mut e, Choice::Auto)?;
    assert_eq!(e.phase, Phase::Conflict);
    let stale = external(&path)?.unwrap();
    write(&mut e, Choice::Cancel)?;
    assert_eq!(fs::read_to_string(&path)?, "external");
    fs::write(&path, "concurrent")?;
    write(&mut e, Choice::Overwrite(stale))?;
    assert_eq!(e.phase, Phase::Conflict);
    assert_eq!(fs::read_to_string(&path)?, "concurrent");
    write(&mut e, Choice::Overwrite(external(&path)?.unwrap()))?;
    assert_eq!(e.phase, Phase::Complete);
    assert_eq!(fs::read_to_string(&path)?, render(&e, &s.template, s.link)?);
    fs::write(&path, "preserve")?;
    write(&mut e, Choice::Copy)?;
    assert_eq!(fs::read_to_string(&path)?, "preserve");
    fs::rename(&e.receipt.as_ref().unwrap().path, root.join("moved.md"))?;
    write(&mut e, Choice::Auto)?;
    assert_eq!(e.phase, Phase::Conflict);
    write(&mut e, Choice::Copy)?;
    fs::remove_file(&e.receipt.as_ref().unwrap().path)?;
    write(&mut e, Choice::Auto)?;
    assert_eq!(e.phase, Phase::Conflict);
    Ok(())
}
#[test]
fn chunk_readiness_at_live_boundary_and_finalized_tail() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let pcm = dir.path().join("audio");
    let start = 26 * RATE;
    let boundary = start + 28 * RATE;
    let file = fs::File::create(&pcm)?;
    let recognize = |_: &[i16]| panic!("silent audio should not reach recognition");

    file.set_len(((boundary - 1) * 2) as u64)?;
    assert!(!live_chunk_ready(boundary - 1, start));
    assert_eq!(chunk(&pcm, start, false, recognize)?, None);
    assert_eq!(
        chunk(&pcm, start, true, recognize)?,
        Some((boundary - 1, vec![]))
    );

    file.set_len((boundary * 2) as u64)?;
    assert!(live_chunk_ready(boundary, start));
    assert_eq!(
        chunk(&pcm, start, false, recognize)?,
        Some((start + 26 * RATE, vec![]))
    );
    Ok(())
}

#[test]
fn transcription_takes_ready_entries_only() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    let (s, _) = load(root)?;
    let mut e = Entry::new(&s);
    e.progress = 26 * RATE;
    e.frames = e.progress + 28 * RATE;
    assert!(!e.transcribable(root), "live chunk without a model");
    fs::write(s.model.path(root), b"model fixture")?;
    assert!(e.transcribable(root));
    e.frames -= 1;
    assert!(!e.transcribable(root), "partial live chunk");
    e.frames += 1;
    e.error = "Local inference failed".into();
    assert!(!e.transcribable(root), "live failure");

    // Finished audio is taken without a model so that the worker reports what is missing.
    fs::remove_file(s.model.path(root))?;
    e.frames = 0;
    for (phase, ready) in [
        (Phase::Queued, true),
        (Phase::Processing, true),
        (Phase::Interrupted, false),
        (Phase::Exporting, false),
        (Phase::Conflict, false),
        (Phase::Complete, false),
        (Phase::Failed, false),
    ] {
        e.phase = phase;
        assert_eq!(e.transcribable(root), ready, "{phase:?}");
        e.trash = true;
        assert!(!e.transcribable(root), "trashed {phase:?}");
        e.trash = false;
    }
    Ok(())
}

#[test]
fn transcription_result_replaces_the_transcript_only_on_success() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let (_, mut e) = fixture(dir.path())?;
    let previous = e.turns.clone();
    let chunk = |text: &str| {
        vec![Turn {
            text: text.into(),
            ..Turn::default()
        }]
    };
    e.retry(Model::Base);
    e.record_chunk(RATE, chunk("First chunk"));
    e.record_chunk(2 * RATE, chunk("Second chunk"));
    assert_eq!((e.progress, &e.turns), (2 * RATE, &previous));

    for (phase, failed) in [
        (Phase::Recording, Phase::Recording),
        (Phase::Queued, Phase::Queued),
        (Phase::Processing, Phase::Failed),
    ] {
        let mut e = e.clone();
        e.phase = phase;
        e.fail_transcription("Local inference failed".into());
        assert_eq!(
            (e.phase, e.error.as_str()),
            (failed, "Local inference failed")
        );
        assert_eq!((e.pending, &e.turns), (Some(Model::Base), &previous));
        assert_eq!((e.progress, e.staged.len()), (2 * RATE, 2));
    }

    e.complete_transcription();
    let texts: Vec<_> = e.turns.iter().map(|t| t.text.as_str()).collect();
    assert_eq!(texts, ["First chunk", "Second chunk"]);
    assert!(e.staged.is_empty());
    assert_eq!((e.model, e.pending), (Model::Base, None));
    assert_eq!(e.revision, Model::Base.revision());
    assert_eq!(e.phase, Phase::Exporting);
    Ok(())
}

#[test]
fn late_live_failure_keeps_a_stopped_recording_queued() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    let (s, _) = load(root)?;
    let mut e = Entry::new(&s);
    let journal = vec![0; 60 * RATE * 2];
    fs::write(e.journal(), &journal)?;

    e.finish_recording(true);
    e.fail_transcription("Local inference failed".into());
    assert_eq!(e.phase, Phase::Queued);
    assert!(e.transcribable(root));
    assert_eq!(fs::read(e.journal())?, journal);
    Ok(())
}

#[test]
fn late_live_failure_keeps_the_interruption_reason() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    let (s, _) = load(root)?;
    let mut e = Entry::new(&s);
    let journal = vec![0; 60 * RATE * 2];
    fs::write(e.journal(), &journal)?;

    e.finish_recording(false);
    let reason = "Audio input lost. Recoverable audio 00:01:00";
    e.error = reason.into();
    e.fail_transcription("Local inference failed".into());
    e.save(root)?;
    let reopened = load(root)?.1.remove(0);
    assert_eq!(
        (reopened.phase, reopened.error.as_str()),
        (Phase::Interrupted, reason)
    );
    assert_eq!(fs::read(e.journal())?, journal);
    Ok(())
}

#[test]
fn recording_end_uses_complete_journal_frames() -> Result<()> {
    for (journal, frames, progress, stopped_phase) in [
        (None, 0, 0, Phase::Interrupted),
        (Some(vec![]), 0, 0, Phase::Interrupted),
        (Some(vec![1]), 0, 0, Phase::Interrupted),
        (Some(vec![1, 2, 3]), 1, 0, Phase::Queued),
        (
            Some(vec![1; 28 * RATE * 2]),
            28 * RATE,
            26 * RATE,
            Phase::Queued,
        ),
    ] {
        let dir = tempfile::tempdir()?;
        let root = dir.path();
        let (s, _) = load(root)?;
        let mut e = Entry::new(&s);
        e.frames = frames + RATE;
        e.progress = progress;
        if let Some(bytes) = &journal {
            fs::write(e.journal(), bytes)?;
        }
        e.save(root)?;

        let mut stopped = e.clone();
        stopped.finish_recording(true);
        assert_eq!((stopped.frames, stopped.phase), (frames, stopped_phase));

        e.finish_recording(false);
        assert_eq!((e.frames, e.phase), (frames, Phase::Interrupted));
        let recovered = load(root)?.1.remove(0);
        assert_eq!((recovered.frames, recovered.phase), (e.frames, e.phase));
        let path = root.join("Entries").join(format!("{}.json", e.id));
        let saved: Entry = serde_json::from_slice(&fs::read(path)?)?;
        assert_eq!((saved.phase, saved.frames), (Phase::Interrupted, frames));
        assert_eq!(saved.progress, recovered.progress);
        assert_eq!(recovered.progress, progress);
        assert_eq!(stopped.progress, progress);
        if let Some(bytes) = journal {
            assert_eq!(fs::read(e.journal())?, bytes);
        } else {
            assert!(!e.journal().try_exists()?);
        }
    }
    Ok(())
}

#[test]
fn recovered_journal_cleanup() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    let (s, _) = load(root)?;
    let mut e = Entry::new(&s);
    let pcm: Vec<_> = (-9000i16..9000).flat_map(i16::to_le_bytes).collect();
    fs::write(e.journal(), &pcm)?;
    e.finalize_audio()?;
    e.phase = Phase::Processing;
    e.save(root)?;

    // Crash between saving the WAV identity and removing the journal.
    let e = load(root)?.1.remove(0);
    let wav = fs::read(&e.audio)?;
    Entry::import(&s, e.audio.clone())?.cleanup_journal();
    assert_eq!(fs::read(e.journal())?, pcm);
    e.cleanup_journal();
    assert!(!e.journal().try_exists()?);
    assert_eq!(fs::read(&e.audio)?, wav);

    fs::write(e.journal(), &pcm)?;
    fs::rename(&e.audio, root.join("original.wav"))?;
    fs::write(&e.audio, wav)?;
    e.cleanup_journal();
    assert_eq!(fs::read(e.journal())?, pcm);
    Ok(())
}

/// Simulate a crash after the verified journal is moved but before it is unlinked.
fn interrupt_removal(e: &Entry) -> Result<std::path::PathBuf> {
    use sha2::{Digest, Sha256};
    let id = Identity::read(&e.journal())?;
    let dir = e.audio.with_extension("pcm.pending");
    fs::create_dir(&dir)?;
    let key = voice_scribe::hex(&Sha256::digest(serde_json::to_vec(&id)?));
    let pending = dir.join(format!("{key}.{}", uuid::Uuid::new_v4()));
    fs::rename(e.journal(), &pending)?;
    Ok(pending)
}

#[test]
fn interrupted_journal_removal() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    let (s, mut e) = fixture(root)?;
    let pcm = 700i16.to_le_bytes().repeat(e.frames);
    fs::write(e.journal(), &pcm)?;
    publish(root, &mut e, &s, Choice::Auto, NOW)?;
    let pending = interrupt_removal(&e)?;
    let unrelated = pending.with_file_name("other");
    fs::write(&unrelated, &pcm)?;
    // A new file at the old path can even have identical audio.
    fs::write(e.journal(), &pcm)?;
    let replacement = Identity::read(&e.journal())?;

    let mut e = load(root)?.1.remove(0);
    e.expire(7, NOW + 7 * 86_400)?;
    assert!(e.expired);
    assert!(!pending.try_exists()?);
    assert_eq!(fs::read(unrelated)?, pcm);
    assert_eq!(Identity::read(&e.journal())?, replacement);
    Ok(())
}

#[test]
fn cleanup_ignores_redirected_pending_directory() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    let (_, e) = fixture(root)?;
    let pcm = 700i16.to_le_bytes().repeat(e.frames);
    fs::write(e.journal(), &pcm)?;
    let pending = interrupt_removal(&e)?;
    let folder = pending.parent().unwrap();
    let other = root.join("other");
    fs::rename(folder, &other)?;
    std::os::unix::fs::symlink(&other, folder)?;
    e.cleanup_journal();
    assert_eq!(fs::read(&pending)?, pcm);

    fs::remove_file(folder)?;
    fs::rename(other, folder)?;
    e.cleanup_journal();
    assert!(!folder.try_exists()?);
    assert!(e.available());
    Ok(())
}

#[test]
fn pending_journal_requires_identity_and_matching_audio() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    let (_, mut e) = fixture(root)?;
    let pcm = 700i16.to_le_bytes().repeat(e.frames);
    fs::write(e.journal(), &pcm)?;
    let pending = interrupt_removal(&e)?;

    // Even with a current WAV identity, the samples must still match.
    wave(&e.audio, std::iter::repeat_n(701, e.frames))?;
    e.original = Some(Identity::read(&e.audio)?);
    e.cleanup_journal();
    assert_eq!(fs::read(&pending)?, pcm);

    wave(&e.audio, std::iter::repeat_n(700, e.frames))?;
    e.original = Some(Identity::read(&e.audio)?);
    fs::rename(&pending, root.join("saved"))?;
    fs::write(&pending, &pcm)?;
    e.cleanup_journal();
    assert_eq!(fs::read(&pending)?, pcm);
    Ok(())
}

#[test]
fn retention_keeps_unverified_journals() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    let pcm = 700i16.to_le_bytes().repeat(3 * RATE);
    let mut mismatch = pcm.clone();
    *mismatch.last_mut().unwrap() ^= 1;
    let mut torn = pcm.clone();
    torn.push(1);
    for raw in [mismatch, pcm[..pcm.len() - 2].to_vec(), torn] {
        let (s, mut e) = fixture(root)?;
        fs::write(e.journal(), &raw)?;
        publish(root, &mut e, &s, Choice::Auto, NOW)?;
        e.expire(7, NOW + 7 * 86_400)?;
        assert_eq!(fs::read(e.journal())?, raw);
        assert!(e.expired);
    }
    Ok(())
}

#[test]
fn cleanup_keeps_journal_when_wave_is_incomplete_or_invalid() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let (_, mut e) = fixture(dir.path())?;
    let pcm = 700i16.to_le_bytes().repeat(e.frames);
    fs::write(e.journal(), &pcm)?;
    let wav = fs::read(&e.audio)?;
    let mut truncated = wav.clone();
    truncated.truncate(wav.len() - 2);
    let mut trailing = wav;
    trailing.extend_from_slice(&[1, 2]);

    // Identical samples at a different rate are not the recorded audio.
    let mut spec = hound::WavReader::open(&e.audio)?.spec();
    spec.sample_rate /= 2;
    let mut writer = hound::WavWriter::create(&e.audio, spec)?;
    for _ in 0..e.frames {
        writer.write_sample(700i16)?;
    }
    writer.finalize()?;
    let wrong_rate = fs::read(&e.audio)?;
    for bytes in [truncated, trailing, wrong_rate, b"not a WAV".to_vec()] {
        fs::write(&e.audio, bytes)?;
        // Reach payload verification even when the saved identity matches.
        e.original = Some(Identity::read(&e.audio)?);
        e.cleanup_journal();
        assert_eq!(fs::read(e.journal())?, pcm);
    }
    Ok(())
}

#[test]
fn cleanup_keeps_unreadable_journal_and_wave_source() -> Result<()> {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir()?;
    let (_, e) = fixture(dir.path())?;
    let pcm = 700i16.to_le_bytes().repeat(e.frames);
    fs::write(e.journal(), &pcm)?;
    for path in [e.journal(), e.audio.clone()] {
        let permissions = path.metadata()?.permissions();
        fs::set_permissions(&path, fs::Permissions::from_mode(0))?;
        assert!(fs::File::open(&path).is_err());
        e.cleanup_journal();
        fs::set_permissions(&path, permissions)?;
        assert_eq!(fs::read(e.journal())?, pcm);
        assert!(e.available());
    }
    Ok(())
}

#[test]
fn finalized_journal_survives_restart() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let (s, _) = load(dir.path())?;
    let mut e = Entry::new(&s);
    assert!(e.finalize_audio().is_err());
    fs::write(e.journal(), [1])?;
    let error = e.finalize_audio().unwrap_err().to_string();
    assert_eq!(error, "No recoverable audio");
    assert!(!e.audio.try_exists()?);

    let samples: Vec<i16> = (0..RATE as i16).collect();
    let mut journal: Vec<u8> = samples.iter().flat_map(|v| v.to_le_bytes()).collect();
    journal.push(1);
    fs::write(e.journal(), &journal)?;
    e.finalize_audio()?;
    let expected = dir.path().join("expected.wav");
    wave(&expected, samples.into_iter())?;
    assert_eq!(fs::read(&e.audio)?, fs::read(expected)?);
    e.original = None;
    e.finalize_audio()?;
    assert_eq!(e.frames, RATE);
    assert!(e.available());

    wave(&e.audio, std::iter::repeat_n(900, RATE))?;
    for other in [fs::read(&e.audio)?, b"other".to_vec()] {
        fs::write(&e.audio, &other)?;
        let error = e.finalize_audio().unwrap_err().to_string();
        assert_eq!(error, "Recording path changed");
        assert_eq!(fs::read(&e.audio)?, other);
        assert_eq!(fs::read(e.journal())?, journal);
    }
    assert_eq!(fs::read_dir(&s.recording)?.count(), 2);
    Ok(())
}

#[test]
fn merged_words_keep_recording_times_after_leading_silence() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let pcm = dir.path().join("audio");
    let mut bytes = vec![0; RATE * 2];
    bytes.extend(700i16.to_le_bytes().repeat(RATE));
    fs::write(&pcm, bytes)?;
    let (_, turns) = chunk(&pcm, 0, true, |audio| {
        let onset = audio.iter().position(|&s| s != 0).unwrap();
        Ok(["First", "last"]
            .into_iter()
            .enumerate()
            .map(|(i, word)| Turn {
                start: onset + i * RATE / 2,
                end: onset + (i + 1) * RATE / 2,
                text: word.into(),
                ..Turn::default()
            })
            .collect())
    })?
    .unwrap();
    assert_eq!(turns.len(), 1);
    assert_eq!(turns[0].text, "First last");
    assert_eq!((turns[0].start, turns[0].end), (RATE, 2 * RATE));
    Ok(())
}

#[test]
fn crash_and_overlap() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    let (s, _) = load(root)?;
    let mut e = Entry::new(&s);
    fs::write(e.journal(), vec![1; 55 * RATE * 2])?;
    e.save(root)?;
    e = load(root)?.1.remove(0);
    assert_eq!(e.frames, 55 * RATE);
    assert_eq!(e.phase, Phase::Interrupted);
    while let Some((end, words)) = chunk(&e.journal(), e.progress, e.progress >= 52 * RATE, |_| {
        let offset = e.progress.saturating_sub(RATE * 2);
        Ok([
            (RATE, "First"),
            (26 * RATE, "Boundary"),
            (54 * RATE, "Last"),
        ]
        .into_iter()
        .filter(|(n, _)| *n > offset)
        .map(|(n, t)| Turn {
            start: n - offset - 50,
            end: n - offset + 50,
            text: t.into(),
            speaker: String::new(),
            profile: None,
        })
        .collect())
    })? {
        e.record_chunk(end, words);
        e.save(root)?;
        e = load(root)?.1.remove(0);
    }
    assert_eq!(
        e.staged.iter().map(|t| t.text.as_str()).collect::<Vec<_>>(),
        ["First", "Boundary", "Last"]
    );
    assert_eq!(e.progress, 55 * RATE);
    Ok(())
}
#[test]
fn template_model_consent_and_revisions() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    let (mut s, mut e) = fixture(root)?;
    assert!(render(&e, "{{title}}", false).is_err());
    assert!(render(&e, "---\ninvalid: [\n---\n{{transcript}}", false).is_err());
    assert!(render(&e, "{{unknown}} {{transcript}}", false).is_err());
    assert!(Model::Cohere.verify(&e.audio).is_err());
    assert!(Profile::enroll("A", vec![1., 0.], false).is_err());
    let mut p = Profile::enroll("A", vec![1., 0.], true)?;
    assert_eq!(Profile::identify(&[1., 0.], &[p.clone()]), None);
    p.calibrate(&[vec![0.9, 0.2]], &[vec![0., 1.]])?;
    s.profiles.push(p);
    s.model = Model::Base;
    save(&root.join("settings.json"), &s)?;
    let (mut s, _) = load(root)?;
    assert_eq!(s.model, Model::Base);
    assert_eq!(
        Profile::identify(&[1., 0.], &s.profiles),
        Some("A".to_owned())
    );
    s.profiles.clear();
    save(&root.join("settings.json"), &s)?;
    assert_eq!(Profile::identify(&[1., 0.], &load(root)?.0.profiles), None);
    let old = e.turns.clone();
    e.retry(Model::Base);
    e.phase = Phase::Failed;
    e.trash = true;
    e.save(root)?;
    let loaded = load(root)?.1.remove(0);
    assert_eq!(loaded.turns, old);
    assert!(loaded.trash && loaded.available());
    Ok(())
}

#[test]
fn nearby_rooms_and_private_coordinates() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    let (mut s, mut e) = fixture(root)?;
    s.locate = true;
    s.places = vec![
        Place {
            name: "Room A".into(),
            lat: 37.123456,
            lon: 127.654321,
        },
        Place {
            name: "Room B".into(),
            lat: 37.123457,
            lon: 127.654322,
        },
    ];
    save(&root.join("settings.json"), &s)?;
    let (s, _) = load(root)?;
    for room in &s.places {
        assert!(room.nearby(37.12345, 127.65432));
        assert!(!room.nearby(37.12545, 127.65432));
    }
    let mut imported = Entry::import(&s, e.audio.clone())?;
    imported.turns = e.turns.clone();
    for item in [&mut imported, &mut e] {
        publish(root, item, &s, Choice::Auto, NOW)?;
        let text = fs::read_to_string(&item.receipt.as_ref().unwrap().path)?;
        assert!(!text.contains("location:") && !text.contains("Room"));
    }
    for room in &s.places {
        e.place = room.name.clone();
        publish(root, &mut e, &s, Choice::Auto, NOW)?;
    }
    let entries = load(root)?.1;
    assert!(
        entries
            .iter()
            .find(|x| x.id == imported.id)
            .unwrap()
            .place
            .is_empty()
    );
    assert_eq!(
        entries.iter().find(|x| x.id == e.id).unwrap().place,
        "Room B"
    );
    let note = fs::read_to_string(&e.receipt.unwrap().path)?;
    let doc: serde_yaml_ng::Value = serde_yaml_ng::from_str(note.split("---\n").nth(1).unwrap())?;
    assert_eq!(doc["location"], "Room B");
    assert!(!note.contains("Room A"));
    for file in fs::read_dir(s.export)? {
        let text = fs::read_to_string(file?.path())?;
        assert!(!text.contains("37.123") && !text.contains("127.654"));
    }
    Ok(())
}

#[test]
fn recording_calibration_preserves_a_working_profile() -> Result<()> {
    let mut profiles = [Profile::enroll("A", vec![1., 0.], true)?];
    let mut learn = |unknown: [f32; 2]| {
        let samples = Samples {
            known: vec![vec![0.9, 0.2]],
            named: vec![],
            unknown: vec![unknown.into()],
        };
        let learned = Profile::learn(&mut profiles, 0, samples);
        (learned, profiles[0].clone())
    };
    let ambiguous = [0.9, 0.3];
    let (error, profile) = learn(ambiguous);
    let error = error.unwrap_err();
    assert_eq!(error.to_string(), "Insufficient separation");
    assert_eq!(profile.threshold, None);

    let (updated, profile) = learn([0., 1.]);
    assert_eq!(updated?, Learning::Updated);
    let threshold = profile.threshold.unwrap();
    let (kept, profile) = learn(ambiguous);
    assert_eq!(kept?, Learning::KeptPrevious);
    assert_eq!(profile.threshold, Some(threshold));
    assert_eq!(
        Profile::identify(&[1., 0.], &[profile]).as_deref(),
        Some("A")
    );
    Ok(())
}

#[test]
fn a_profile_stored_without_a_name_loads_unchanged_and_names_no_turn() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    let (mut s, _) = fixture(root)?;
    let settings = root.join("settings.json");
    let mut p = Profile::enroll("A", vec![1., 0.], true)?;
    p.calibrate(&[vec![0.9, 0.2]], &[vec![0., 1.]])?;
    for name in ["", " "] {
        p.name = name.into();
        s.profiles = vec![p.clone()];
        save(&settings, &s)?;
        let stored = fs::read(&settings)?;
        let (mut loaded, _) = load(root)?;
        assert_eq!(loaded.profiles[0].name, name);
        assert_eq!(Profile::identify(&[1., 0.], &loaded.profiles), None);
        assert!(!loaded.profiles[0].is_enabled());
        save(&settings, &loaded)?;
        assert_eq!(fs::read(&settings)?, stored);
        // The enrolled voice and its calibration work again once it has a name.
        loaded.profiles[0].name = "B".into();
        assert!(loaded.profiles[0].is_enabled());
        assert_eq!(
            Profile::identify(&[1., 0.], &loaded.profiles).as_deref(),
            Some("B")
        );
    }
    Ok(())
}

#[test]
fn calibration_rejects_a_similar_voice_known_to_be_someone_else() -> Result<()> {
    let mut profile = Profile::enroll("A", vec![1., 0.], true)?;
    let other = vec![0.6, 0.8];
    profile.calibrate(&[vec![0.9, 0.2]], std::slice::from_ref(&other))?;
    assert_eq!(Profile::identify(&other, &[profile]), None);
    Ok(())
}

#[test]
fn uncertain_voices_and_corrected_history() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    let (mut s, mut e) = fixture(root)?;
    let settings = root.join("settings.json");
    let mut a = Profile::enroll("A", vec![1., 0.], true)?;
    let mut b = Profile::enroll("B", vec![0., 1.], true)?;
    a.calibrate(&[vec![0.9, 0.2]], &[vec![0., 1.]])?;
    b.calibrate(&[vec![0.2, 0.9]], &[vec![1., 0.]])?;
    let mut ambiguous = a.clone();
    assert!(
        ambiguous
            .calibrate(&[vec![0.9, 0.2]], &[vec![0.9, 0.3]])
            .is_err()
    );
    assert_eq!(Profile::identify(&[1., 0.], &[ambiguous]), None);
    s.profiles = vec![a, b];
    save(&settings, &s)?;
    let (mut s, _) = load(root)?;
    assert_eq!(Profile::identify(&[0.7, 0.71], &s.profiles), None);
    assert_eq!(Profile::identify(&[-1., -1.], &s.profiles), None);
    let known = [0.1, 0.95];
    assert_eq!(Profile::identify(&known, &s.profiles).as_deref(), Some("B"));
    publish(root, &mut e, &s, Choice::Auto, NOW)?;
    e.turns[1].speaker = "B".into();
    publish(root, &mut e, &s, Choice::Auto, NOW)?;
    let path = e.receipt.unwrap().path;
    let corrected = fs::read_to_string(&path)?;
    assert!(corrected.contains("**A** First") && corrected.contains("**B** Last"));
    assert!(!corrected.contains("threshold") && !corrected.contains("voice"));
    s.profiles.remove(1);
    save(&settings, &s)?;
    let (s, entries) = load(root)?;
    assert_eq!(Profile::identify(&known, &s.profiles), None);
    assert_eq!(entries[0].turns[1].speaker, "B");
    assert_eq!(fs::read_to_string(path)?, corrected);
    assert_eq!(fs::read_dir(s.export)?.count(), 1);
    Ok(())
}

#[test]
fn paragraphs_join_one_speaker_and_split_at_pauses_and_length() {
    let turn = |start: usize, end: usize, speaker: &str| Turn {
        start: start * RATE,
        end: end * RATE,
        text: String::new(),
        speaker: speaker.into(),
        profile: None,
    };
    let turns = [
        turn(0, 1, "A"),
        turn(1, 2, "A"),
        turn(2, 3, "B"),
        turn(5, 6, "B"),
        turn(6, 7, "A"),
        turn(7, 30, "A"),
        turn(30, 46, "A"),
        turn(46, 47, "A"),
    ];
    // Speaker change, a 2 s pause, then a paragraph capped at 40 s.
    let found = paragraphs(&turns);
    let lengths: Vec<_> = found.iter().map(|p| p.turns().len()).collect();
    assert_eq!(lengths, [2, 1, 1, 3, 1]);
    assert_eq!(found[3].start(), 6 * RATE);
    assert!(paragraphs(&[]).is_empty());
}

#[test]
fn a_name_stored_with_spaces_loads_unchanged_and_is_used_without_them() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    let (mut s, mut e) = fixture(root)?;
    let mut p = Profile::enroll("A", vec![1., 0.], true)?;
    p.calibrate(&[vec![0.9, 0.2]], &[vec![0., 1.]])?;
    p.name = "A ".into();
    s.profiles = vec![p];
    let settings = root.join("settings.json");
    save(&settings, &s)?;
    e.turns[0].speaker = "A ".into();
    e.save(root)?;

    let stored = fs::read(&settings)?;
    let (loaded, entries) = load(root)?;
    save(&settings, &loaded)?;
    assert_eq!(fs::read(&settings)?, stored);
    assert_eq!(entries[0].turns, e.turns);
    assert_eq!(
        Profile::identify(&[1., 0.], &loaded.profiles).as_deref(),
        Some("A")
    );

    let note = render(&e, DEFAULT, false)?;
    assert!(note.contains("**A** First Last"));
    assert!(note.contains("participants: A\n"));
    let mut edited = e.clone();
    e.rename_speaker(&mut edited, 1, "B");
    assert!(edited.turns.iter().all(|t| t.speaker == "B"));

    // Applying the same name to all turns keeps their links to the profile.
    for t in &mut e.turns {
        t.profile = Some(e.id);
    }
    let original = e.clone();
    let mut edited = original.clone();
    e.rename_speaker(&mut edited, 1, "A");
    let before = e.turns.clone();
    e.apply_edit(&original, edited);
    assert_eq!(e.turns, before);
    Ok(())
}

#[test]
fn turns_saved_without_a_profile_link_load_and_save_unchanged() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let (_, mut e) = fixture(dir.path())?;
    let released = r#"{"start":16000,"end":32000,"text":"First","speaker":"A"}"#;
    let turn: Turn = serde_json::from_str(released)?;
    assert_eq!(turn, e.turns[0]);
    assert_eq!(serde_json::to_string(&turn)?, released);

    // A link survives saving, and unlinked neighbors still read as one paragraph.
    e.turns[1].profile = Some(e.id);
    e.save(dir.path())?;
    let (_, entries) = load(dir.path())?;
    assert_eq!(entries[0].turns, e.turns);
    assert_eq!(paragraphs(&e.turns).len(), 1);
    Ok(())
}

#[test]
fn renaming_all_turns_leaves_another_profile_with_the_same_name_alone() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let (s, e) = fixture(dir.path())?;
    let (link, other) = (Some(e.id), Some(Entry::new(&s).id));
    let renamed = |links: [Option<_>; 4], k: usize| {
        let mut e = e.clone();
        e.turns = links
            .map(|profile| Turn {
                profile,
                ..e.turns[0].clone()
            })
            .into();
        let original = e.clone();
        let mut edited = original.clone();
        e.rename_speaker(&mut edited, k, "B");
        e.apply_edit(&original, edited);
        let turns = e.turns.into_iter();
        turns.map(|t| (t.speaker, t.profile)).collect::<Vec<_>>()
    };
    let a = |link| ("A".to_string(), link);
    let b = ("B".to_string(), None);
    let two = [link, other, link, None];
    assert_eq!(renamed(two, 0), [b.clone(), a(other), b.clone(), a(None)]);
    // An unlinked turn may be either person's, so it takes neither of them along.
    assert_eq!(renamed(two, 3), [a(link), a(other), a(link), b.clone()]);
    // With one profile behind the name, all turns of that name follow.
    assert_eq!(
        renamed([link, None, link, None], 1),
        [(); 4].map(|_| b.clone())
    );
    Ok(())
}

#[test]
fn clearing_tags_and_place_removes_them_from_the_library_and_note() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    let (s, mut e) = fixture(root)?;
    e.tags = "Planning".into();
    e.place = "Room B".into();
    publish(root, &mut e, &s, Choice::Auto, NOW)?;
    let path = e.receipt.as_ref().unwrap().path.clone();
    let original = e.clone();
    let mut edited = original.clone();
    edited.tags.clear();
    edited.place.clear();
    e.apply_edit(&original, edited);
    publish(root, &mut e, &s, Choice::Auto, NOW)?;
    let saved = load(root)?.1.remove(0);
    assert!(saved.tags.is_empty() && saved.place.is_empty());
    let note = fs::read_to_string(path)?;
    assert!(!note.contains("Planning") && !note.contains("Room B"));
    Ok(())
}

#[test]
fn saving_edit_preserves_expiration() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let (s, mut e) = fixture(dir.path())?;
    publish(dir.path(), &mut e, &s, Choice::Auto, NOW)?;
    let original = e.clone();
    let mut edited = original.clone();
    edited.topic = "Revised".into();

    e.expire(7, NOW + 7 * 86_400)?;
    assert!(e.expired && !e.audio.exists());
    e.apply_edit(&original, edited);
    assert_eq!(e.topic, "Revised");
    assert!(e.expired);
    assert!(!render(&e, DEFAULT, true)?.contains("file://"));
    Ok(())
}

#[test]
fn saving_edit_preserves_speaker_assignments() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let (_, mut e) = fixture(dir.path())?;
    let original = e.clone();
    let mut edited = original.clone();
    edited.turns[0].text = "Revised".into();
    edited.turns[1].speaker = "Manual".into();

    for turn in &mut e.turns {
        turn.speaker = "Assigned".into();
        turn.profile = Some(e.id);
    }
    e.apply_edit(&original, edited);
    assert_eq!(e.turns[0].text, "Revised");
    assert_eq!(e.turns[0].speaker, "Assigned");
    assert_eq!(e.turns[0].profile, Some(e.id));
    assert_eq!(e.turns[1].speaker, "Manual");
    assert_eq!(e.turns[1].profile, None);
    Ok(())
}

#[test]
fn bulk_rename_skips_turns_reassigned_during_edit() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let (_, mut e) = fixture(dir.path())?;
    let original = e.clone();
    let mut edited = original.clone();
    e.turns[0].speaker = "Kim".into();
    e.turns[0].profile = Some(e.id);

    e.rename_speaker(&mut edited, 1, "Lee");
    e.apply_edit(&original, edited);
    assert_eq!(e.turns[0].speaker, "Kim");
    assert_eq!(e.turns[0].profile, Some(e.id));
    assert_eq!(e.turns[1].speaker, "Lee");
    Ok(())
}

#[test]
fn a_speaker_name_typed_by_hand_drops_the_profile_link() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let (_, mut e) = fixture(dir.path())?;
    let link = Some(e.id);
    for t in &mut e.turns {
        t.profile = link;
    }
    let original = e.clone();
    let mut edited = original.clone();
    edited.turns[0].text = "Revised".into();
    edited.turns[1].speaker = "B".into();
    e.apply_edit(&original, edited);
    assert_eq!(e.phase, Phase::Exporting);
    assert_eq!((&*e.turns[0].text, e.turns[0].profile), ("Revised", link));
    assert_eq!((&*e.turns[1].speaker, e.turns[1].profile), ("B", None));
    Ok(())
}

#[test]
fn custom_template_matches_saved_note() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    let (mut s, mut e) = fixture(root)?;
    s.link = true;
    s.template = "{{title}}\n{{date}} {{time}} | {{duration}}\n{{location}} | {{participants}}\n{{language}} | {{model}} | {{source}}\n{{audio}}\n{{tags}}\n{{bookmarks}}\n{{transcript}}".into();
    e.tags = "일정: #1\n'다음 주'".into();
    e.place = "회의실: A & B".into();
    e.turns[1].text = "Last\n{{location}}".into();
    let preview = render(&e, &s.template, s.link)?;
    publish(root, &mut e, &s, Choice::Auto, NOW)?;
    assert_eq!(
        preview,
        fs::read_to_string(&e.receipt.as_ref().unwrap().path)?
    );
    let (_, body) = preview.split_once("\n---\n\n").unwrap();
    let link = url::Url::from_file_path(&e.audio).unwrap();
    assert_eq!(
        body,
        format!(
            "{}\n2026-12-12 23:59:59 +09:00 | 00:00:03\n회의실: A & B | A\nko | {} | Microphone\n[Audio](<{link}>)\n{}\n- [00:00:01] Note\n- [00:00:01] **A** First Last\n{{{{location}}}}\n",
            e.topic,
            e.model.name(),
            e.tags
        )
    );
    assert!(!render(&e, &s.template, false)?.contains("file://"));
    e.expired = true;
    assert!(!render(&e, &s.template, true)?.contains("file://"));
    Ok(())
}

#[test]
fn refreshed_note_links_only_to_the_original_import() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    let (mut s, source) = fixture(root)?;
    s.link = true;
    let mut e = Entry::import(&s, source.audio)?;
    e.turns = source.turns;
    publish(root, &mut e, &s, Choice::Auto, NOW)?;
    let note = e.receipt.as_ref().unwrap().path.clone();
    let url = url::Url::from_file_path(&e.audio).unwrap();
    assert!(fs::read_to_string(&note)?.contains(url.as_str()));

    // The volume can be offline while the transcript is being edited.
    fs::rename(&e.audio, root.join("moved.wav"))?;
    e.turns[0].text = "Offline edit".into();
    publish(root, &mut e, &s, Choice::Auto, NOW)?;
    let text = fs::read_to_string(&note)?;
    assert!(text.contains("Offline edit") && text.contains(url.as_str()));

    wave(&e.audio, std::iter::repeat_n(900, source.frames))?;
    e.turns[0].text = "Corrected".into();
    publish(root, &mut e, &s, Choice::Auto, NOW)?;
    let text = fs::read_to_string(note)?;
    assert!(text.contains("Corrected"));
    assert!(!text.contains("file://"));
    Ok(())
}

#[test]
fn undated_import_keeps_recording_time_blank() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    let (mut s, e) = fixture(root)?;
    s.template = "Date [{{date}}] Time [{{time}}]\n{{transcript}}".into();
    let mut imported = Entry::import(&s, e.audio)?;
    imported.turns = e.turns;
    publish(root, &mut imported, &s, Choice::Auto, NOW)?;
    let note = fs::read_to_string(imported.receipt.unwrap().path)?;
    let (header, body) = note.split_once("\n---\n\n").unwrap();
    let doc: serde_yaml_ng::Value = serde_yaml_ng::from_str(header)?;
    assert!(doc.get("recorded").is_none());
    assert_eq!(doc["imported"], imported.imported.unwrap().to_rfc3339());
    assert!(body.starts_with("Date [] Time []\n"));
    Ok(())
}

#[test]
fn moved_vault_offers_copy_in_new_destination() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    let (mut s, mut e) = fixture(root)?;
    publish(root, &mut e, &s, Choice::Auto, NOW)?;
    let old = e.receipt.clone().unwrap();
    let moved = root.join("Moved");
    fs::rename(&s.export, &moved)?;
    s.export = root.join("New");
    fs::create_dir(&s.export)?;
    e.turns[0].text = "Revised".into();
    publish(root, &mut e, &s, Choice::Auto, NOW)?;
    assert_eq!(e.phase, Phase::Conflict);
    publish(root, &mut e, &s, Choice::Copy, NOW)?;
    assert!(e.receipt.unwrap().path.starts_with(&s.export));
    assert_eq!(
        external(&moved.join(old.path.file_name().unwrap()))?,
        Some(old.hash)
    );
    Ok(())
}

#[test]
fn interrupted_first_export_uses_the_current_template_once() -> Result<()> {
    for landed in [false, true] {
        let dir = tempfile::tempdir()?;
        let root = dir.path();
        let (mut s, mut e) = fixture(root)?;
        s.template = "Earlier template\n{{transcript}}".into();
        publish(root, &mut e, &s, Choice::Auto, NOW)?;
        // Restart just before or just after the first note reaches disk.
        e.publishing = e.receipt.take();
        e.completed = None;
        e.phase = Phase::Exporting;
        if !landed {
            fs::remove_file(&e.publishing.as_ref().unwrap().path)?;
        }
        e.save(root)?;
        let (current, mut entries) = load(root)?;
        let e = &mut entries[0];
        publish(root, e, &current, Choice::Auto, NOW)?;
        assert_eq!(e.phase, Phase::Complete);
        let note = fs::read_to_string(&e.receipt.as_ref().unwrap().path)?;
        assert!(note.contains("## Transcript") && note.contains("First"));
        assert_eq!(fs::read_dir(s.export)?.count(), 1);
    }
    Ok(())
}

#[test]
fn retry_export_preserves_external_edits() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    let (mut s, mut e) = fixture(root)?;
    let audio = fs::read(&e.audio)?;
    publish(root, &mut e, &s, Choice::Auto, NOW)?;
    let note = e.receipt.as_ref().unwrap().path.clone();
    e.turns[0].text = "Local edit".into();
    s.template.clear();
    assert!(publish(root, &mut e, &s, Choice::Auto, NOW).is_err());
    e.phase = Phase::Failed;
    e.save(root)?;
    fs::write(&note, "External edit")?;

    let (s, mut entries) = load(root)?;
    let e = &mut entries[0];
    assert_eq!(e.retry_failed(root, s.model), RetryOutcome::Export);
    assert_eq!(e.phase, Phase::Failed);
    assert_eq!(e.pending, None);
    publish(root, e, &s, Choice::Auto, NOW)?;
    assert_eq!(e.phase, Phase::Conflict);
    assert_eq!(fs::read_to_string(note)?, "External edit");
    assert_eq!(fs::read(&e.audio)?, audio);
    Ok(())
}

#[test]
fn retry_interrupted_recording_uses_current_model() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    let (s, _) = load(root)?;
    let mut e = Entry::new(&s);
    let pcm = vec![1; RATE * 2];
    fs::write(e.journal(), &pcm)?;
    e.save(root)?;
    e = load(root)?.1.remove(0);
    assert_eq!(e.phase, Phase::Interrupted);
    assert_eq!(e.retry_failed(root, Model::Base), RetryOutcome::Queued);
    assert_eq!(e.pending, Some(Model::Base));
    assert_eq!(fs::read(e.journal())?, pcm);
    Ok(())
}

#[test]
fn retry_transcription_resumes_or_restarts() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    let (_, mut e) = fixture(root)?;
    let audio = fs::read(&e.audio)?;
    let previous = e.turns.clone();
    e.retry(Model::Base);
    e.progress = RATE;
    e.staged.push(previous[0].clone());
    e.phase = Phase::Failed;
    e.error = "Transcription failed".into();
    e.save(root)?;
    e = load(root)?.1.remove(0);

    let model = Model::Base.path(root);
    fs::write(&model, b"fixture")?;
    assert_eq!(e.retry_failed(root, Model::Small), RetryOutcome::Queued);
    assert_eq!(e.phase, Phase::Queued);
    assert!(e.error.is_empty());
    assert_eq!(e.pending, Some(Model::Base));
    assert_eq!(e.progress, RATE);
    assert_eq!(e.staged, previous[..1]);

    e.phase = Phase::Failed;
    fs::remove_file(model)?;
    assert_eq!(e.retry_failed(root, Model::Small), RetryOutcome::Queued);
    assert_eq!(e.pending, Some(Model::Small));
    assert_eq!(e.progress, 0);
    assert!(e.staged.is_empty());
    e.save(root)?;
    let reopened = load(root)?.1.remove(0);
    assert_eq!(reopened.turns, previous);
    assert_eq!(fs::read(&reopened.audio)?, audio);
    Ok(())
}

#[test]
fn retry_after_no_speech_starts_over() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    let (s, _) = load(root)?;
    let mut e = Entry::new(&s);
    fs::write(e.journal(), vec![0; 60 * RATE * 2])?;
    e.finish_recording(true);
    let silent = |_: &[i16]| -> Result<Vec<Turn>> { panic!("silence reached the recognizer") };
    while let Some((end, turns)) = chunk(&e.journal(), e.progress, true, silent)? {
        e.record_chunk(end, turns);
    }
    assert_eq!((e.progress, e.staged.len()), (e.frames, 0));

    e.phase = Phase::Failed;
    e.retry(s.model);
    assert_eq!((e.phase, e.progress), (Phase::Queued, 0));
    assert!(chunk(&e.journal(), e.progress, true, silent)?.is_some());
    Ok(())
}

#[test]
fn export_permission_loss_and_retry() -> Result<()> {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    let (s, mut e) = fixture(root)?;
    let original = fs::read(&e.audio)?;
    let permissions = fs::metadata(&s.export)?.permissions();
    fs::set_permissions(&s.export, fs::Permissions::from_mode(0o500))?;
    let failed = publish(root, &mut e, &s, Choice::Auto, NOW);
    fs::set_permissions(&s.export, permissions)?;
    assert!(failed.is_err() && e.receipt.is_none() && e.completed.is_none());
    e.phase = Phase::Failed;
    e.save(root)?;
    let mut restored = load(root)?.1.remove(0);
    publish(root, &mut restored, &s, Choice::Auto, NOW)?;
    assert_eq!(restored.phase, Phase::Complete);
    assert_eq!(fs::read_dir(&s.export)?.count(), 1);
    assert_eq!(fs::read(&restored.audio)?, original);
    Ok(())
}

#[test]
fn exporting_previous_result_preserves_failed_retry() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    let (s, mut e) = fixture(root)?;
    publish(root, &mut e, &s, Choice::Auto, NOW)?;
    let original = fs::read(&e.audio)?;
    e.retry(s.model);
    e.phase = Phase::Failed;
    e.error = "Transcription failed".into();
    e.turns[0].text = "Edited".into();
    let at = NOW + 7 * 86400;
    for choice in [Choice::Auto, Choice::Copy] {
        publish(root, &mut e, &s, choice, at)?;
        e = load(root)?.1.remove(0);
        assert_eq!(e.phase, Phase::Failed);
        assert_eq!(e.error, "Transcription failed");
        assert_eq!(e.pending, Some(s.model));
        assert!(fs::read_to_string(&e.receipt.as_ref().unwrap().path)?.contains("Edited"));
        e.expire(7, at)?;
        assert_eq!(fs::read(&e.audio)?, original);
    }
    e.phase = Phase::Complete;
    assert!(!e.eligible(7, at));
    Ok(())
}

#[test]
fn retry_copy_after_destination_failure_preserves_original() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    let (mut s, mut e) = fixture(root)?;
    publish(root, &mut e, &s, Choice::Auto, NOW)?;
    let old = e.receipt.clone().unwrap();
    e.turns[0].text = "Revised".into();
    s.export = root.join("Unavailable");
    assert!(publish(root, &mut e, &s, Choice::Copy, NOW).is_err());
    e = load(root)?.1.remove(0);
    fs::create_dir(&s.export)?;
    publish(root, &mut e, &s, Choice::Auto, NOW)?;
    assert_eq!(external(&old.path)?, Some(old.hash));
    let copy = e.receipt.clone().unwrap();
    assert!(copy.path.starts_with(&s.export));
    assert!(fs::read_to_string(&copy.path)?.contains("Revised"));
    e.turns[0].text = "Updated".into();
    publish(root, &mut e, &s, Choice::Auto, NOW)?;
    assert!(fs::read_to_string(&copy.path)?.contains("Updated"));
    Ok(())
}

#[test]
fn interrupted_legacy_copy_preserves_concurrent_note() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    let (s, mut e) = fixture(root)?;
    publish(root, &mut e, &s, Choice::Auto, NOW)?;
    let old = e.receipt.clone().unwrap();
    e.topic = "Revised".into();
    let path = s.export.join("Revised.md");
    e.phase = Phase::Exporting;
    e.publishing = Some(Receipt {
        path: path.clone(),
        hash: old.hash.clone(),
    });
    let mut legacy = serde_json::to_value(&e)?;
    legacy.as_object_mut().unwrap().remove("copy_pending");
    save(
        &root.join("Entries").join(format!("{}.json", e.id)),
        &legacy,
    )?;
    fs::write(&path, "concurrent")?;
    e = load(root)?.1.remove(0);
    publish(root, &mut e, &s, Choice::Auto, NOW)?;
    assert_eq!(external(&old.path)?, Some(old.hash));
    assert_eq!(fs::read_to_string(path)?, "concurrent");
    assert!(fs::read_to_string(e.receipt.unwrap().path)?.contains("Revised"));
    Ok(())
}
