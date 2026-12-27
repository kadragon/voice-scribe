use crate::{
    engine::{
        Model, RATE, Turn, live_chunk_ready, matches_wave, paragraphs, pcm_frames, pcm_to_wave,
    },
    notes::{DEFAULT, Receipt},
    speaker::{Profile, clean_label},
};
use anyhow::{Result, ensure};
use chrono::{DateTime, FixedOffset, Local};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::{BufReader, Write},
    os::unix::fs::{DirBuilderExt, MetadataExt},
    path::{Path, PathBuf},
};
use uuid::Uuid;

#[derive(Serialize, Deserialize, PartialEq, Clone, Debug)]
pub struct Identity {
    dev: u64,
    ino: u64,
    size: u64,
    modified: std::time::SystemTime,
    created: std::time::SystemTime,
}
impl Identity {
    pub fn read(path: &Path) -> Result<Self> {
        Self::from_metadata(path.symlink_metadata()?)
    }
    fn from_metadata(m: fs::Metadata) -> Result<Self> {
        ensure!(m.is_file(), "Not a regular audio file");
        Ok(Self {
            dev: m.dev(),
            ino: m.ino(),
            size: m.len(),
            modified: m.modified()?,
            created: m.created()?,
        })
    }
    fn open(&self, path: &Path) -> Result<fs::File> {
        let file = fs::File::open(path)?;
        ensure!(
            Self::from_metadata(file.metadata()?)? == *self,
            "Recording was replaced"
        );
        Ok(file)
    }
    // Bind a pending filename to the identity verified before the move.
    fn journal_key(&self) -> Result<String> {
        Ok(crate::hex(&Sha256::digest(serde_json::to_vec(self)?)))
    }

    /// Recheck after moving so a replacement cannot be deleted by path.
    fn remove_via(&self, path: &Path, moved: &Path) -> Result<()> {
        fs::rename(path, moved)?;
        let result = Self::read(moved).and_then(|actual| {
            ensure!(actual == *self, "Recording was replaced");
            Ok(fs::remove_file(moved)?)
        });
        // Restore without overwriting a concurrent replacement. Keep both on conflict.
        if result.is_err() && fs::hard_link(moved, path).is_ok() {
            let _ = fs::remove_file(moved);
        }
        result
    }
}
#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Debug)]
pub enum Input {
    Microphone,
    System,
    Both,
    Import,
}
#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Debug)]
pub enum Phase {
    Recording,
    Interrupted,
    Queued,
    Processing,
    Exporting,
    Conflict,
    Complete,
    Failed,
}

#[derive(Clone, Serialize, Deserialize)]
pub struct Place {
    pub name: String,
    pub lat: f64,
    pub lon: f64,
}
impl Place {
    pub fn nearby(&self, lat: f64, lon: f64) -> bool {
        let dy = (self.lat - lat).to_radians();
        let delta = (self.lon - lon).abs();
        let dx = delta.min(360. - delta).to_radians() * lat.to_radians().cos();
        dx.hypot(dy) * 6371000. < 100.
    }
}
#[derive(Clone, Serialize, Deserialize)]
pub struct Settings {
    pub recording: PathBuf,
    pub export: PathBuf,
    pub input: Input,
    pub model: Model,
    #[serde(default = "default_ui_language")]
    pub ui_language: String,
    pub language: String,
    pub hints: String,
    pub days: i64,
    pub link: bool,
    pub template: String,
    pub locate: bool,
    pub places: Vec<Place>,
    pub profiles: Vec<Profile>,
    pub setup: bool,
}
fn default_ui_language() -> String {
    "ko".into()
}
impl Settings {
    pub fn new(root: &Path) -> Self {
        Self {
            recording: root.join("Audio"),
            export: root.join("Notes"),
            input: Input::Microphone,
            model: Model::default(),
            ui_language: default_ui_language(),
            language: "ko".into(),
            hints: String::new(),
            days: 0,
            link: false,
            template: DEFAULT.into(),
            locate: false,
            places: vec![],
            profiles: vec![],
            setup: false,
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum RetryOutcome {
    Export,
    Queued,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Retention {
    Excluded,
    Pending,
    From(i64),
    Due,
}

#[derive(Clone, Serialize, Deserialize)]
pub struct Entry {
    pub id: Uuid,
    pub topic: String,
    pub source: Input,
    pub start: DateTime<FixedOffset>,
    pub imported: Option<DateTime<FixedOffset>>,
    pub known_date: bool,
    pub audio: PathBuf,
    pub original: Option<Identity>,
    pub frames: usize,
    pub phase: Phase,
    pub error: String,
    pub model: Model,
    pub revision: String,
    pub pending: Option<Model>,
    pub language: String,
    pub hints: String,
    pub turns: Vec<Turn>,
    pub staged: Vec<Turn>,
    pub progress: usize,
    pub marks: Vec<(usize, String)>,
    pub place: String,
    pub tags: String,
    pub favorite: bool,
    pub trash: bool,
    pub pin: bool,
    pub expired: bool,
    pub completed: Option<i64>,
    pub receipt: Option<Receipt>,
    pub publishing: Option<Receipt>,
    #[serde(default)]
    pub copy_pending: bool,
}
impl Entry {
    pub fn new(s: &Settings) -> Self {
        let id = Uuid::new_v4();
        Self {
            id,
            topic: String::new(),
            source: s.input,
            start: Local::now().fixed_offset(),
            imported: None,
            known_date: true,
            audio: s.recording.join(format!("{id}.wav")),
            original: None,
            frames: 0,
            phase: Phase::Recording,
            error: String::new(),
            model: s.model,
            revision: s.model.revision().into(),
            pending: None,
            language: s.language.clone(),
            hints: s.hints.clone(),
            turns: vec![],
            staged: vec![],
            progress: 0,
            marks: vec![],
            place: String::new(),
            tags: String::new(),
            favorite: false,
            trash: false,
            pin: false,
            expired: false,
            completed: None,
            receipt: None,
            publishing: None,
            copy_pending: false,
        }
    }
    /// The recording date stays unknown until the worker reads it from the file.
    pub fn import(s: &Settings, url: PathBuf) -> Result<Self> {
        let mut e = Self::new(s);
        e.imported = Some(e.start);
        e.known_date = false;
        e.topic = url.file_stem().unwrap_or_default().to_string_lossy().into();
        e.original = Some(Identity::read(&url)?);
        e.source = Input::Import;
        e.audio = url;
        e.phase = Phase::Queued;
        Ok(e)
    }
    pub fn title(&self) -> String {
        if self.topic.trim().is_empty() {
            format!("Untitled {}", self.start.format("%Y-%m-%d %H-%M-%S"))
        } else {
            self.topic.clone()
        }
    }
    pub fn matches(&self, q: &str) -> bool {
        let q = q.to_lowercase();
        self.title().to_lowercase().contains(&q)
            || self
                .turns
                .iter()
                .any(|t| t.text.to_lowercase().contains(&q) || t.name().to_lowercase().contains(&q))
            || (q.contains(' ')
                && paragraphs(&self.turns)
                    .iter()
                    .any(|p| p.turns().len() > 1 && p.text().to_lowercase().contains(&q)))
    }
    pub fn available(&self) -> bool {
        !self.expired
            && self.original.is_some()
            && Identity::read(&self.audio).ok() == self.original
    }
    pub fn journal(&self) -> PathBuf {
        self.audio.with_extension("pcm")
    }

    /// Only a clean stop with at least one complete PCM sample can start transcription.
    pub fn finish_recording(&mut self, clean_stop: bool) {
        self.frames = pcm_frames(&self.journal()).unwrap_or_default();
        self.phase = if clean_stop && self.frames > 0 {
            Phase::Queued
        } else {
            Phase::Interrupted
        };
    }

    /// Preserve the journal as the managed WAV and leave the journal in place. Repeating this
    /// after a crash accepts an identical WAV and never replaces a different file.
    pub fn finalize_audio(&mut self) -> Result<()> {
        let journal = self.journal();
        let frames = pcm_frames(&journal)?;
        ensure!(frames > 0, "No recoverable audio");
        let temp = tempfile::NamedTempFile::new_in(self.audio.parent().unwrap())?;
        pcm_to_wave(&journal, temp.path())?;
        if self.audio.try_exists()? {
            ensure!(
                fs::read(temp.path())? == fs::read(&self.audio)?,
                "Recording path changed"
            );
        } else {
            temp.persist_noclobber(&self.audio)?;
        }
        self.original = Some(Identity::read(&self.audio)?);
        self.frames = frames;
        Ok(())
    }

    /// Best effort after the WAV identity is durable, including retries after a crash.
    pub fn cleanup_journal(&self) {
        if self.source == Input::Import || !self.available() {
            return;
        }
        let dir = self.audio.with_extension("pcm.pending");
        let mut resuming = false;
        if dir.symlink_metadata().is_ok_and(|m| m.is_dir())
            && let Ok(files) = fs::read_dir(&dir)
        {
            for file in files.flatten() {
                let name = file.file_name();
                if let Some((key, nonce)) = name.to_str().and_then(|s| s.split_once('.'))
                    && key.len() == 64
                    && key.bytes().all(|b| b.is_ascii_hexdigit())
                    && Uuid::try_parse(nonce).is_ok()
                {
                    resuming = true;
                    let _ = self.remove_matching_journal(&file.path(), &dir, Some(key));
                }
            }
        }
        // Once moved, anything newly occupying the original path is a replacement.
        if !resuming {
            let _ = self.remove_matching_journal(&self.journal(), &dir, None);
        }
    }

    fn remove_matching_journal(
        &self,
        path: &Path,
        dir: &Path,
        expected: Option<&str>,
    ) -> Result<()> {
        let id = Identity::read(path)?;
        let key = id.journal_key()?;
        let wav = self.original.as_ref().unwrap();
        if expected.is_none_or(|saved| saved == key)
            && self.frames.checked_mul(2) == Some(id.size as usize)
            && matches_wave(id.open(path)?, wav.open(&self.audio)?, self.frames)?
            && self.available()
        {
            if !dir.try_exists()? {
                fs::DirBuilder::new().mode(0o700).create(dir)?;
            }
            ensure!(
                dir.symlink_metadata()?.is_dir(),
                "Invalid journal directory"
            );
            // Each retry moves to a fresh name so it can itself be interrupted.
            let moved = dir.join(format!("{key}.{}", Uuid::new_v4()));
            id.remove_via(path, &moved)?;
            let _ = fs::remove_dir(dir);
        }
        Ok(())
    }

    pub fn usage(&self) -> u64 {
        if self.source == Input::Import {
            return 0;
        }
        if let Some(id) = &self.original
            && self.available()
        {
            return id.size;
        }
        self.journal()
            .metadata()
            .map(|m| m.len())
            .unwrap_or_default()
    }
    pub fn retention(&self, days: i64, now: i64) -> Retention {
        if !matches!(days, 7 | 30 | 90) || self.source == Input::Import || self.pin {
            return Retention::Excluded;
        }
        if self.phase != Phase::Complete
            || self.pending.is_some()
            || self.receipt.is_none()
            || self.turns.is_empty()
        {
            return Retention::Pending;
        }
        match self.completed.and_then(|at| at.checked_add(days * 86_400)) {
            Some(at) if now >= at => Retention::Due,
            Some(at) => Retention::From(at),
            None => Retention::Pending,
        }
    }
    pub fn eligible(&self, days: i64, now: i64) -> bool {
        self.retention(days, now) == Retention::Due && self.available()
    }
    pub fn expire(&mut self, days: i64, now: i64) -> Result<()> {
        if !self.eligible(days, now) {
            return Ok(());
        }
        self.cleanup_journal();
        let dir = tempfile::tempdir_in(self.audio.parent().unwrap())?.keep();
        let result = self
            .original
            .as_ref()
            .unwrap()
            .remove_via(&self.audio, &dir.join("pending"));
        let _ = fs::remove_dir(dir);
        result?;
        self.expired = true;
        Ok(())
    }
    pub fn save(&self, root: &Path) -> Result<()> {
        save(
            &root.join("Entries").join(format!("{}.json", self.id)),
            self,
        )
    }
    fn has_current_transcript(&self) -> bool {
        !self.turns.is_empty() && self.pending.is_none()
    }

    /// The model the next transcription must use.
    pub fn requested_model(&self) -> Model {
        self.pending.unwrap_or(self.model)
    }

    /// Whether a worker can take this entry now. A recording qualifies once a full live chunk
    /// is ready and its model is installed, until the first error.
    pub fn transcribable(&self, root: &Path) -> bool {
        !self.trash
            && match self.phase {
                Phase::Recording => {
                    live_chunk_ready(self.frames, self.progress)
                        && self.error.is_empty()
                        && self.model.path(root).exists()
                }
                Phase::Queued | Phase::Processing => true,
                _ => false,
            }
    }

    /// Apply only draft changes. Retention and speaker enrollment can run during editing.
    pub fn apply_edit(&mut self, original: &Self, edited: Self) {
        if edited.topic != original.topic {
            self.topic = edited.topic;
        }
        if edited.tags != original.tags {
            self.tags = edited.tags;
        }
        if edited.place != original.place {
            self.place = edited.place;
        }
        // Editing preserves the order and number of turns.
        for ((current, old), draft) in self.turns.iter_mut().zip(&original.turns).zip(edited.turns)
        {
            if draft.text != old.text {
                current.text = draft.text;
            }
            if draft.speaker != old.speaker && draft.speaker != current.speaker {
                current.speaker = draft.speaker;
                current.profile = None;
            }
        }
        self.phase = Phase::Exporting;
    }

    /// Give all turns by the speaker of turn `k` a new name in an edited copy of this entry.
    /// When two profiles share the old name, only turns with the same link are that speaker's.
    /// A turn that already has the new name stays as stored, so it keeps its link.
    pub fn rename_speaker(&self, edited: &mut Self, k: usize, name: &str) {
        let picked = &self.turns[k];
        let mut links = self
            .turns
            .iter()
            .filter(|t| t.name() == picked.name())
            .filter_map(|t| t.profile);
        let first = links.next();
        let shared = links.any(|link| Some(link) != first);
        for (t, old) in edited.turns.iter_mut().zip(&self.turns) {
            if old.name() == picked.name() && (!shared || old.profile == picked.profile) {
                t.speaker = if old.name() == clean_label(name) {
                    old.speaker.clone()
                } else {
                    name.into()
                };
            }
        }
    }

    /// Stage one transcribed chunk ending at frame `end`.
    pub fn record_chunk(&mut self, end: usize, turns: Vec<Turn>) {
        self.progress = end;
        self.staged.extend(turns);
    }

    /// Replace the transcript with the staged turns and request export.
    pub fn complete_transcription(&mut self) {
        self.turns = std::mem::take(&mut self.staged);
        self.model = self.requested_model();
        self.revision = self.model.revision().into();
        self.pending = None;
        self.phase = Phase::Exporting;
    }

    /// Record why transcription failed. A live failure must not end or relabel the recording,
    /// even when it arrives after the stop: only a job on finished audio runs as `Processing`.
    /// An interrupted recording keeps its interruption reason and recoverable length.
    pub fn fail_transcription(&mut self, error: String) {
        match self.phase {
            Phase::Interrupted => return,
            Phase::Recording | Phase::Queued => {}
            _ => self.phase = Phase::Failed,
        }
        self.error = error;
    }

    /// Request export of the current transcript or queue transcription for retry or recovery.
    pub fn retry_failed(&mut self, root: &Path, default_model: Model) -> RetryOutcome {
        if self.has_current_transcript() {
            return RetryOutcome::Export;
        }
        let model = self
            .pending
            .filter(|m| m.path(root).exists())
            .unwrap_or(default_model);
        self.retry(model);
        RetryOutcome::Queued
    }

    /// Queue transcription with `model`. Staged progress resumes unless it belongs to another
    /// model or a finished run, including one that reached the end without finding speech.
    pub fn retry(&mut self, model: Model) {
        let no_speech = self.staged.is_empty() && self.progress >= self.frames;
        if self.requested_model() != model || self.has_current_transcript() || no_speech {
            self.progress = 0;
            self.staged.clear();
        }
        self.pending = Some(model);
        self.phase = Phase::Queued;
        self.error.clear();
    }
}
pub fn save(path: &Path, value: &impl Serialize) -> Result<()> {
    let mut file = tempfile::NamedTempFile::new_in(path.parent().unwrap())?;
    serde_json::to_writer(&mut file, value)?;
    file.flush()?;
    file.as_file().sync_all()?;
    file.persist(path)?;
    Ok(())
}
pub fn load(root: &Path) -> Result<(Settings, Vec<Entry>)> {
    let path = root.join("settings.json");
    let settings: Settings = if path.try_exists()? {
        serde_json::from_reader(BufReader::new(fs::File::open(path)?))?
    } else {
        Settings::new(root)
    };
    for dir in ["Audio", "Notes", "Entries"] {
        fs::create_dir_all(root.join(dir))?;
    }
    let mut entries = vec![];
    for file in fs::read_dir(root.join("Entries"))? {
        let path = file?.path();
        if path.extension().is_some_and(|x| x == "json") {
            let mut e: Entry = serde_json::from_reader(BufReader::new(fs::File::open(path)?))?;
            if e.phase == Phase::Recording {
                e.finish_recording(false);
                e.save(root)?;
            }
            entries.push(e);
        }
    }
    entries.sort_by_key(|e| std::cmp::Reverse(e.start));
    Ok((settings, entries))
}
pub fn clock(frames: usize) -> String {
    let s = frames / RATE;
    format!("{:02}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn search_finds_phrases_across_turns_in_one_paragraph() {
        let mut entry = Entry::new(&Settings::new(Path::new("fixture")));
        entry.turns = vec![
            Turn {
                end: RATE,
                text: "The first".into(),
                speaker: "A".into(),
                ..Default::default()
            },
            Turn {
                start: RATE,
                end: RATE * 2,
                text: "meeting begins".into(),
                speaker: "A".into(),
                ..Default::default()
            },
        ];
        assert!(entry.matches("FIRST meeting"));
        entry.turns[1].speaker = "B".into();
        assert!(!entry.matches("first meeting"));
    }
}
