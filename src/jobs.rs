use crate::platform::Platform;
use anyhow::{Result, ensure};
use chrono::{Local, TimeZone};
use std::{
    fs,
    path::{Path, PathBuf},
    sync::{
        Arc,
        mpsc::{self, Receiver, Sender},
    },
    thread,
};
use uuid::Uuid;
use voice_scribe::{
    engine::*,
    library::*,
    speaker::{self, Profile, Ranges, Speaker},
};

pub struct Jobs {
    tx: Sender<Job>,
    pub rx: Receiver<Event>,
}
pub enum Job {
    Transcribe(Box<Entry>, Vec<Profile>),
    Download(Option<Model>),
    Voice(PathBuf, Option<(usize, usize)>),
    Calibrate(usize, Vec<PathBuf>, Vec<PathBuf>),
    /// Calibrate a profile from turns of one recording, grouped by `Selection::claim`.
    Learn(usize, PathBuf, Ranges, Ranges, Ranges),
    Remove(Option<Model>),
}
pub enum Event {
    Source(Box<Entry>),
    Progress(Uuid, usize, Vec<Turn>),
    Ready(Box<Entry>),
    Failed(Uuid, String),
    Downloaded(u64),
    /// The only event that ends a job other than `Job::Transcribe`.
    Done(Outcome),
}
pub enum Outcome {
    Installed(Option<Model>),
    Voice(Vec<f32>),
    Calibration(usize, Vec<Vec<f32>>, Vec<Vec<f32>>),
    Learned(usize, Vec<Vec<f32>>, Vec<Vec<f32>>, Vec<Vec<f32>>),
    Error(String),
    Removed,
}
struct Worker {
    root: PathBuf,
    platform: Arc<Platform>,
    engine: Option<Engine>,
    speaker: Option<Speaker>,
    tx: Sender<Event>,
}
impl Worker {
    fn speaker(&mut self) -> Result<&mut Speaker> {
        if self.speaker.is_none() {
            self.speaker = Some(Speaker::open(&self.root)?);
        }
        Ok(self.speaker.as_mut().unwrap())
    }
    fn voices(&mut self, path: &Path, ranges: &[(usize, usize)]) -> Result<Vec<Result<Vec<f32>>>> {
        if ranges.is_empty() {
            return Ok(vec![]);
        }
        let dir = tempfile::tempdir()?;
        let pcm = dir.path().join("sample");
        self.platform.decode(path, &pcm)?;
        let n = pcm_frames(&pcm)?;
        let speaker = self.speaker()?;
        Ok(ranges
            .iter()
            .map(|&(a, b)| speaker.voice(&read_pcm(&pcm, a.min(n), b.min(n))?))
            .collect())
    }
    fn voice(&mut self, path: &Path, range: Option<(usize, usize)>) -> Result<Vec<f32>> {
        self.voices(path, &[range.unwrap_or((0, 30 * RATE))])?
            .remove(0)
    }
    fn run(&mut self, mut e: Entry, profiles: Vec<Profile>) -> Result<()> {
        let live = e.phase == Phase::Recording;
        let dir = tempfile::tempdir()?;
        let mut pcm = dir.path().join("audio");
        if live {
            pcm = e.journal();
        } else {
            if e.source != Input::Import && e.original.is_none() {
                e.finalize_audio()?;
                e.phase = Phase::Processing;
                e.save(&self.root)?;
                self.tx.send(Event::Source(Box::new(e.clone())))?;
                fs::remove_file(e.journal())?;
            }
            ensure!(e.available(), "Source removed or replaced");
            let date = self.platform.decode(&e.audio, &pcm)?;
            if e.source == Input::Import
                && date > 0.
                && let Some(d) = Local.timestamp_opt(date as i64, 0).single()
            {
                e.start = d.fixed_offset();
                e.known_date = true;
            }
            e.frames = pcm_frames(&pcm)?;
            self.tx.send(Event::Source(Box::new(e.clone())))?;
        }
        let selected = e.requested_model();
        ensure!(
            selected.path(&self.root).is_file(),
            "Install the selected model and retry"
        );
        if self
            .engine
            .as_ref()
            .is_none_or(|engine| engine.model != selected)
        {
            self.engine = Some(Engine::load(selected, &self.root)?);
        }
        let engine = self.engine.as_mut().unwrap();
        while let Some((end, turns)) = chunk(&pcm, e.progress, !live, |data| {
            engine.recognize(data, &e.language, &e.hints)
        })? {
            self.tx.send(Event::Progress(e.id, end, turns.clone()))?;
            e.record_chunk(end, turns);
            if live {
                break;
            }
        }
        if !live {
            ensure!(
                !e.staged.is_empty(),
                "No speech detected. Check the source."
            );
            if speaker::path(&self.root).is_file() {
                self.speaker()?.label(&pcm, &mut e.staged, &profiles)?;
            } else {
                speaker::label_unknown(&mut e.staged);
            }
            e.complete_transcription();
            self.tx.send(Event::Ready(Box::new(e)))?;
        }
        Ok(())
    }
    fn handle(&mut self, job: Job) -> Result<()> {
        let outcome = match job {
            Job::Transcribe(e, profiles) => {
                let id = e.id;
                if let Err(error) = self.run(*e, profiles) {
                    self.tx.send(Event::Failed(id, error.to_string()))?;
                }
                return Ok(());
            }
            Job::Download(model) => {
                let progress = |bytes| {
                    let _ = self.tx.send(Event::Downloaded(bytes));
                };
                if let Some(m) = model {
                    m.install(&self.root, progress)?;
                } else {
                    speaker::install(&self.root, progress)?;
                }
                Outcome::Installed(model)
            }
            Job::Voice(path, range) => Outcome::Voice(self.voice(&path, range)?),
            Job::Calibrate(i, known, unknown) => {
                let mut voices = |paths: Vec<PathBuf>| {
                    paths
                        .iter()
                        .map(|p| self.voice(p, None))
                        .collect::<Result<Vec<_>>>()
                };
                Outcome::Calibration(i, voices(known)?, voices(unknown)?)
            }
            Job::Learn(i, path, known, named, unknown) => {
                // One call for all groups, so the recording is decoded once.
                let groups = [known, named, unknown];
                let mut voices = self.voices(&path, &groups.concat())?.into_iter();
                // Turns too short or silent to embed are skipped rather than failing the batch.
                let [known, named, unknown] =
                    groups.map(|g| voices.by_ref().take(g.len()).flatten().collect());
                Outcome::Learned(i, known, named, unknown)
            }
            Job::Remove(model) => {
                if let Some(m) = model {
                    self.engine = None;
                    fs::remove_file(m.path(&self.root))?;
                } else {
                    self.speaker = None;
                    fs::remove_file(speaker::path(&self.root))?;
                }
                Outcome::Removed
            }
        };
        self.tx.send(Event::Done(outcome))?;
        Ok(())
    }
}
impl Jobs {
    pub fn new(root: PathBuf, platform: Arc<Platform>) -> Self {
        let (tx, jobs) = mpsc::channel();
        let (events, rx) = mpsc::channel();
        thread::spawn(move || {
            let mut worker = Worker {
                root,
                platform,
                tx: events,
                engine: None,
                speaker: None,
            };
            for job in jobs {
                if let Err(err) = worker.handle(job) {
                    let _ = worker.tx.send(Event::Done(Outcome::Error(err.to_string())));
                }
            }
        });
        Self { tx, rx }
    }
    pub fn submit(&self, job: Job) {
        let _ = self.tx.send(job);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::ffi::c_char;
    use voice_scribe::notes::{Choice, publish};

    #[test]
    fn each_request_ends_in_one_event() -> Result<()> {
        unsafe extern "C" fn action(_: i32, _: *const c_char, _: f64) {}
        unsafe extern "C" fn poll(_: *mut u8, _: usize) -> usize {
            0
        }
        unsafe extern "C" fn decode(_: *const c_char, _: *const c_char) -> f64 {
            -1.
        }
        let tmp = tempfile::tempdir()?;
        let root = tmp.path();
        let (s, _) = load(root)?;
        let source = root.join("source.wav");
        wave(&source, std::iter::repeat_n(700, RATE))?;
        let entry = Entry::import(&s, source.clone(), None)?;
        let id = entry.id;
        fs::write(Model::Base.path(root), "fixture")?;
        fs::write(speaker::path(root), "fixture")?;

        let Jobs { tx, rx } =
            Jobs::new(root.into(), Arc::new(Platform::fake(action, poll, decode)));
        for job in [
            Job::Calibrate(3, vec![], vec![]),
            Job::Remove(Some(Model::Base)),
            Job::Remove(Some(Model::Base)),
            Job::Transcribe(Box::new(entry), vec![]),
            Job::Voice(source.clone(), None),
            Job::Calibrate(3, vec![source.clone()], vec![]),
            Job::Learn(3, source.clone(), vec![(0, RATE)], vec![], vec![]),
            Job::Learn(3, source, vec![], vec![], vec![]),
            Job::Remove(None),
        ] {
            tx.send(job)?;
        }
        drop(tx);
        let events: Vec<_> = rx
            .iter()
            .map(|event| match event {
                Event::Done(Outcome::Calibration(3, known, unknown)) => {
                    assert!(known.is_empty() && unknown.is_empty());
                    "calibration".into()
                }
                Event::Done(Outcome::Learned(3, known, named, unknown)) => {
                    assert!(known.is_empty() && named.is_empty() && unknown.is_empty());
                    "learned".into()
                }
                Event::Done(Outcome::Removed) => "removed".into(),
                Event::Failed(failed, message) => {
                    assert_eq!(failed, id);
                    format!("failed: {message}")
                }
                Event::Done(Outcome::Error(message)) => format!("error: {message}"),
                _ => "unexpected".into(),
            })
            .collect();
        let undecodable = "Audio unavailable or unsupported";
        assert_eq!(
            events,
            [
                "calibration",
                "removed",
                "error: No such file or directory (os error 2)",
                &format!("failed: {undecodable}"),
                &format!("error: {undecodable}"),
                &format!("error: {undecodable}"),
                &format!("error: {undecodable}"),
                "learned",
                "removed",
            ]
        );
        Ok(())
    }

    #[test]
    #[ignore = "Requires built macOS bridge, local models and synthetic fixtures"]
    fn offline_pipeline() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let root = tmp.path();
        let (s, _) = load(root)?;
        for model in ["cohere.bin", "speaker.onnx"] {
            fs::hard_link(Path::new(".build").join(model), root.join(model))?;
        }
        let platform = Arc::new(Platform::open()?);
        let jobs = Jobs::new(root.into(), platform.clone());
        let sample =
            |voice, part| PathBuf::from(format!(".build/samples/voice-{voice}-{part}.wav"));
        let request = |job| -> Result<Event> {
            jobs.submit(job);
            Ok(jobs.rx.recv_timeout(std::time::Duration::from_secs(30))?)
        };
        let Event::Done(Outcome::Voice(whole)) = request(Job::Voice(sample(0, 0), None))? else {
            anyhow::bail!("Dedicated sample failed")
        };
        let Event::Done(Outcome::Voice(segment)) =
            request(Job::Voice(sample(0, 2), Some((0, 3 * RATE))))?
        else {
            anyhow::bail!("Selected turn failed")
        };
        let mut profile = Profile::enroll("Synthetic", whole, true)?;
        let Event::Done(Outcome::Calibration(0, known, unknown)) = request(Job::Calibrate(
            0,
            vec![sample(0, 1)],
            vec![sample(1, 0), sample(2, 0)],
        ))?
        else {
            anyhow::bail!("Calibration failed")
        };
        profile.calibrate(&known, &unknown)?;
        assert_eq!(
            Profile::identify(&segment, &[profile]).as_deref(),
            Some("Synthetic")
        );
        for i in 0..10 {
            let source = fs::canonicalize(format!(".build/samples/{i}.wav"))?;
            let before = fs::read(&source)?;
            let mut e = if i % 2 == 0 {
                Entry::import(&s, source.clone(), None)?
            } else {
                let e = Entry::new(&s);
                platform.decode(&source, &e.journal())?;
                e
            };
            e.phase = Phase::Processing;
            e.save(root)?;
            jobs.submit(Job::Transcribe(Box::new(e), vec![]));
            loop {
                match jobs.rx.recv_timeout(std::time::Duration::from_secs(180))? {
                    Event::Ready(mut e) => {
                        assert!(e.available());
                        assert!(e.turns.first().unwrap().text.contains("오늘"));
                        assert!(e.turns.last().unwrap().text.contains("마지막"));
                        assert!(e.turns.iter().any(|t| t.speaker.starts_with("Speaker")));
                        publish(root, &mut e, &s, Choice::Auto, 1700000000)?;
                        let text = fs::read_to_string(e.receipt.unwrap().path)?;
                        let _: serde_yaml_ng::Value =
                            serde_yaml_ng::from_str(text.split("---\n").nth(1).unwrap())?;
                        break;
                    }
                    Event::Failed(_, msg) => anyhow::bail!(msg),
                    _ => {}
                }
            }
            assert_eq!(fs::read(source)?, before);
        }
        assert_eq!(load(root)?.1.len(), 10);
        assert_eq!(fs::read_dir(&s.export)?.count(), 10);

        let source = root.join("silence.wav");
        wave(&source, std::iter::repeat_n(0, RATE * 2))?;
        let silent = Entry::import(&s, source.clone(), None)?;
        let mut missing = silent.clone();
        missing.audio = root.join("unavailable.wav");
        for (mut e, expected) in [
            (silent, "No speech detected. Check the source."),
            (missing, "Source removed or replaced"),
        ] {
            e.phase = Phase::Processing;
            jobs.submit(Job::Transcribe(Box::new(e), vec![]));
            loop {
                match jobs.rx.recv_timeout(std::time::Duration::from_secs(30))? {
                    Event::Failed(_, message) => {
                        assert_eq!(message, expected);
                        break;
                    }
                    Event::Ready(_) => anyhow::bail!("Unexpected success for {expected}"),
                    _ => {}
                }
            }
        }
        assert_eq!(fs::read_dir(&s.export)?.count(), 10);
        Ok(())
    }
}
