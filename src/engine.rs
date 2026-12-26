use anyhow::{Result, ensure};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    fs::File,
    io::{BufReader, Read, Seek, SeekFrom},
    path::{Path, PathBuf},
    process::{Command, Stdio},
};
use transcribe_cpp::{RunOptions, Session, TimestampKind};

pub const RATE: usize = 16000;
pub const WINDOW: usize = RATE * 26;
const OVERLAP: usize = RATE * 2;
const LIVE_WINDOW: usize = WINDOW + OVERLAP;
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum Model {
    #[default]
    Cohere,
    Small,
    Base,
}
impl Model {
    pub const ALL: [Self; 3] = [Self::Cohere, Self::Small, Self::Base];
    pub fn name(self) -> &'static str {
        match self {
            Self::Cohere => "Cohere Transcribe 2 · 2B Q4_K_M",
            Self::Small => "Whisper Small",
            Self::Base => "Whisper Base",
        }
    }
    pub fn info(self) -> &'static str {
        match self {
            Self::Cohere => "1.40 GB · ~4 GB RAM · Apache-2.0",
            Self::Small => "488 MB · ~2 GB RAM · MIT",
            Self::Base => "148 MB · ~1 GB RAM · MIT",
        }
    }
    fn weights(self) -> Weights {
        match self {
            Self::Cohere => Weights {
                file: "cohere.bin",
                url: "https://huggingface.co/handy-computer/cohere-transcribe-2.0-gguf/resolve/c5ee570b152bafdede71a08da15a10526d889209/cohere-transcribe-2.0-Q4_K_M.gguf",
                sha256: "27ce7f9d9a69bf00353e8d69a17a4a79f070fad993a3e836ab76514589da8890",
                mismatch: "Checksum mismatch",
            },
            Self::Small => Weights {
                file: "small.bin",
                url: "https://huggingface.co/ggerganov/whisper.cpp/resolve/main/ggml-small.bin",
                sha256: "1be3a9b2063867b937e64e2ec7483364a79917e157fa98c5d94b5c1fffea987b",
                mismatch: "Checksum mismatch",
            },
            Self::Base => Weights {
                file: "base.bin",
                url: "https://huggingface.co/ggerganov/whisper.cpp/resolve/main/ggml-base.bin",
                sha256: "60ed5bc3dd14eea856493d334349b405782ddcaf0028d4b5df4088345fba2efe",
                mismatch: "Checksum mismatch",
            },
        }
    }
    pub fn revision(self) -> &'static str {
        self.weights().sha256
    }
    pub fn path(self, root: &Path) -> PathBuf {
        self.weights().path(root)
    }
    pub fn verify(self, path: &Path) -> Result<()> {
        self.weights().verify(path)
    }
    pub fn install(self, root: &Path, progress: impl FnMut(u64)) -> Result<()> {
        self.weights().install(root, progress)
    }
}

/// A model file the app downloads. It becomes active only once its contents match the pinned hash.
pub(crate) struct Weights {
    pub file: &'static str,
    pub url: &'static str,
    pub sha256: &'static str,
    /// Error shown when the contents differ from `sha256`.
    pub mismatch: &'static str,
}
impl Weights {
    pub fn path(&self, root: &Path) -> PathBuf {
        root.join(self.file)
    }
    pub fn verify(&self, path: &Path) -> Result<()> {
        let mut hasher = Sha256::new();
        let mut file = File::open(path)?;
        let mut buffer = [0; 8192];
        loop {
            match file.read(&mut buffer) {
                Ok(0) => break,
                Ok(read) => hasher.update(&buffer[..read]),
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
                Err(e) => return Err(e.into()),
            }
        }
        ensure!(crate::hex(&hasher.finalize()) == self.sha256, self.mismatch);
        Ok(())
    }
    pub fn install(&self, root: &Path, progress: impl FnMut(u64)) -> Result<()> {
        self.activate(download(root, self.url, progress)?, root)
    }
    fn activate(&self, temp: tempfile::NamedTempFile, root: &Path) -> Result<()> {
        self.verify(temp.path())?;
        temp.persist_noclobber(self.path(root))?;
        Ok(())
    }
}

fn download(
    root: &Path,
    url: &str,
    mut progress: impl FnMut(u64),
) -> Result<tempfile::NamedTempFile> {
    let mut temp = tempfile::NamedTempFile::new_in(root)?;
    let mut response = ureq::get(url).call()?;
    let mut reader = response.body_mut().as_reader();
    let mut received = 0;
    loop {
        let n = std::io::copy(&mut reader.by_ref().take(1_000_000), &mut temp)?;
        if n == 0 {
            break;
        }
        received += n;
        progress(received);
    }
    Ok(temp)
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct Turn {
    pub start: usize,
    pub end: usize,
    pub text: String,
    pub speaker: String,
    /// The profile that gave this turn its name. Absent for anonymous voices, names typed
    /// by hand and turns saved before links existed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub profile: Option<uuid::Uuid>,
}
impl Turn {
    /// The speaker's name without the spaces that earlier versions could store around it.
    pub fn name(&self) -> std::borrow::Cow<'_, str> {
        crate::speaker::clean_label(&self.speaker)
    }
    /// Whether both turns carry one name and no link shows two people behind it.
    pub fn may_share_speaker(&self, other: &Self) -> bool {
        self.name() == other.name()
            && (self.profile.is_none() || other.profile.is_none() || self.profile == other.profile)
    }
}

/// A new paragraph starts at a pause this long, in frames.
const PAUSE: usize = 2 * RATE;
/// A paragraph stops taking turns once it has run this long, in frames.
const SPAN: usize = 40 * RATE;

/// Consecutive turns of one speaker that read as one paragraph, at least one.
pub struct Paragraph<'a>(&'a [Turn]);
impl<'a> Paragraph<'a> {
    pub fn turns(&self) -> &'a [Turn] {
        self.0
    }
    pub fn start(&self) -> usize {
        self.0[0].start
    }
    pub fn name(&self) -> std::borrow::Cow<'a, str> {
        self.0[0].name()
    }
    pub fn text(&self) -> String {
        let text: Vec<_> = self.0.iter().map(|t| t.text.trim()).collect();
        text.join(" ")
    }
}

/// Runs of consecutive turns by the same speaker, split at pauses and before
/// they grow too long to read as one paragraph. No run holds turns of two profiles.
pub fn paragraphs(turns: &[Turn]) -> Vec<Paragraph<'_>> {
    let mut groups: Vec<std::ops::Range<usize>> = vec![];
    for (k, t) in turns.iter().enumerate() {
        match groups.last_mut() {
            Some(g)
                if turns[g.clone()].iter().all(|u| u.may_share_speaker(t))
                    && t.start < turns[k - 1].end + PAUSE
                    && t.start < turns[g.start].start + SPAN =>
            {
                g.end = k + 1
            }
            _ => groups.push(k..k + 1),
        }
    }
    groups.into_iter().map(|g| Paragraph(&turns[g])).collect()
}

pub struct Engine {
    pub model: Model,
    weights: PathBuf,
    session: Option<Session>,
}

impl Engine {
    pub fn load(model: Model, root: &Path) -> Result<Self> {
        let weights = model.path(root);
        model.verify(&weights)?;
        let session = if model == Model::Cohere {
            transcribe_cpp::disable_logging();
            Some(transcribe_cpp::Model::load(&weights)?.session()?)
        } else {
            None
        };
        Ok(Self {
            model,
            weights,
            session,
        })
    }
    pub fn recognize(&mut self, samples: &[i16], language: &str, hints: &str) -> Result<Vec<Turn>> {
        if !samples.iter().any(|s| s.unsigned_abs() > 100) {
            return Ok(vec![]);
        }
        let turn = |start: i64, end: i64, text: String| Turn {
            start: start.max(0) as usize * 16,
            end: end.max(0) as usize * 16,
            text: text.trim().to_owned(),
            speaker: String::new(),
            profile: None,
        };
        if let Some(session) = &mut self.session {
            let pcm = samples
                .iter()
                .map(|s| *s as f32 / 32768.)
                .collect::<Vec<_>>();
            let options = RunOptions {
                language: (language != "auto").then(|| language.into()),
                timestamps: TimestampKind::Word,
                ..Default::default()
            };
            let result = session.run(&pcm, &options)?;
            ensure!(
                result.text.is_empty() || !result.words.is_empty(),
                "Missing timestamps"
            );
            return Ok(result
                .words
                .into_iter()
                .map(|w| turn(w.t0_ms, w.t1_ms, w.text))
                .collect());
        }
        let dir = tempfile::tempdir()?;
        let wav = dir.path().join("chunk.wav");
        wave(&wav, samples.iter().copied())?;
        let exe = std::env::current_exe()?;
        let mut cli = exe.parent().unwrap().join("../Helpers/whisper-cli");
        if cfg!(debug_assertions) && !cli.exists() {
            cli = ".build/engine/bin/whisper-cli".into();
        }
        let mut command = Command::new(cli);
        command
            .arg("-m")
            .arg(&self.weights)
            .arg("-f")
            .arg(&wav)
            .args(["-l", language, "-oj", "-ml", "1", "-sow", "-t", "3", "-np"]);
        if !hints.is_empty() {
            command
                .arg("--prompt")
                .arg(hints.chars().take(500).collect::<String>());
        }
        ensure!(
            command
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status()?
                .success(),
            "Local inference failed"
        );
        #[derive(Deserialize)]
        struct Offsets {
            from: i64,
            to: i64,
        }
        #[derive(Deserialize)]
        struct Line {
            offsets: Offsets,
            text: String,
        }
        #[derive(Deserialize)]
        struct Output {
            transcription: Vec<Line>,
        }
        let output: Output = serde_json::from_reader(File::open(wav.with_extension("wav.json"))?)?;
        Ok(output
            .transcription
            .into_iter()
            .map(|l| turn(l.offsets.from, l.offsets.to, l.text))
            .filter(|w| !w.text.is_empty() && !w.text.starts_with(['[', '(']))
            .collect())
    }
}

pub fn wave(path: &Path, samples: impl Iterator<Item = i16>) -> Result<()> {
    try_wave(path, samples.map(Ok))
}
fn try_wave(path: &Path, samples: impl Iterator<Item = std::io::Result<i16>>) -> Result<()> {
    let mut writer = hound::WavWriter::create(path, recording_spec())?;
    for sample in samples {
        writer.write_sample(sample?)?;
    }
    writer.finalize()?;
    Ok(())
}
fn recording_spec() -> hound::WavSpec {
    hound::WavSpec {
        channels: 1,
        sample_rate: RATE as u32,
        bits_per_sample: 16,
        sample_format: hound::SampleFormat::Int,
    }
}

/// Compare only the declared audio, requiring complete samples and EOF on both files.
pub(crate) fn matches_wave(mut pcm: File, wav: File, frames: usize) -> Result<bool> {
    let reader = hound::WavReader::new(BufReader::new(wav))?;
    if frames == 0 || reader.spec() != recording_spec() || reader.len() as usize != frames {
        return Ok(false);
    }
    let mut audio = reader.into_inner();
    let mut remaining = frames * 2;
    let mut raw = [0; 16384];
    let mut data = [0; 16384];
    while remaining > 0 {
        let n = remaining.min(raw.len());
        pcm.read_exact(&mut raw[..n])?;
        audio.read_exact(&mut data[..n])?;
        if raw[..n] != data[..n] {
            return Ok(false);
        }
        remaining -= n;
    }
    Ok(pcm.read(&mut [0])? == 0 && audio.read(&mut [0])? == 0)
}
/// Complete samples in a raw PCM file. A torn trailing byte does not count.
pub fn pcm_frames(path: &Path) -> std::io::Result<usize> {
    Ok(path.metadata()?.len() as usize / 2)
}
/// Stream a raw PCM file into a WAV without loading a long recording into memory.
pub(crate) fn pcm_to_wave(pcm: &Path, path: &Path) -> Result<()> {
    let mut bytes = BufReader::new(File::open(pcm)?).bytes();
    let samples = std::iter::from_fn(|| match (bytes.next(), bytes.next()) {
        (Some(a), Some(b)) => Some(a.and_then(|a| Ok(i16::from_le_bytes([a, b?])))),
        _ => None,
    });
    try_wave(path, samples)
}
pub fn read_pcm(path: &Path, start: usize, end: usize) -> Result<Vec<i16>> {
    let mut f = File::open(path)?;
    f.seek(SeekFrom::Start(start as u64 * 2))?;
    let mut bytes = vec![0; end.saturating_sub(start) * 2];
    f.read_exact(&mut bytes)?;
    Ok(bytes
        .as_chunks::<2>()
        .0
        .iter()
        .map(|b| i16::from_le_bytes(*b))
        .collect())
}

pub fn live_chunk_ready(duration: usize, start: usize) -> bool {
    duration >= start + LIVE_WINDOW
}

// Sample indices are always playable time. Prefer cuts in pauses. When speech
// crosses a cut, both windows see it but only one owns each word midpoint.
pub fn chunk(
    path: &Path,
    start: usize,
    finalized: bool,
    recognize: impl FnOnce(&[i16]) -> Result<Vec<Turn>>,
) -> Result<Option<(usize, Vec<Turn>)>> {
    let duration = pcm_frames(path)?;
    if start >= duration || (!finalized && !live_chunk_ready(duration, start)) {
        return Ok(None);
    }
    let base = start.saturating_sub(OVERLAP);
    let mut lo = base;
    let mut hi = duration.min(start + LIVE_WINDOW);
    let mut end = if hi == duration && finalized {
        duration
    } else {
        start + WINDOW
    };
    let data = read_pcm(path, base, hi)?;
    let voiced: Vec<_> = data
        .chunks(320)
        .enumerate()
        .filter(|(_, s)| s.iter().any(|i| i.unsigned_abs() > 100))
        .map(|(i, _)| base + i * 320)
        .collect();
    let Some(&first) = voiced.iter().find(|&&t| t >= start) else {
        return Ok(Some((end, vec![])));
    };
    if end < duration {
        let mut prev = start;
        for t in voiced.iter().copied().chain([hi]) {
            if t >= prev + 5120 && prev <= start + WINDOW && t > start + 8 * RATE {
                let cut = (start + WINDOW).min((prev + t) / 2);
                if cut > prev + 1600 {
                    end = cut;
                    hi = cut;
                }
            }
            prev = t;
        }
    }
    if first >= start + 1600 || !voiced.iter().any(|&t| t < start && t + 1600 > start) {
        lo = start.max(first.saturating_sub(2400));
    }
    if let Some(&last) = voiced.iter().rev().find(|&&t| t < hi) {
        hi = hi.min(last + 2880);
    }
    let mut turns: Vec<Turn> = vec![];
    if hi > lo {
        for mut w in recognize(&data[lo - base..hi - base])? {
            w.start += lo;
            w.end += lo;
            if !(start..end).contains(&((w.start + w.end) / 2)) || w.text.is_empty() {
                continue;
            }
            w.start = w.start.max(start);
            w.end = w.end.min(duration);
            if let Some(last) = turns
                .last_mut()
                .filter(|last| w.start < last.end + 10400 && w.end < last.start + 6 * RATE)
            {
                last.text.push(' ');
                last.text.push_str(&w.text);
                last.end = last.end.max(w.end);
            } else {
                turns.push(w);
            }
        }
    }
    Ok(Some((end, turns)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{fs, io::Write};

    #[test]
    fn weights_activate_only_verified_files_without_replacing() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let root = dir.path();
        let weights = Weights {
            file: "fixture.bin",
            url: "",
            // SHA-256 of "abc", from FIPS 180-2.
            sha256: "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad",
            mismatch: "Fixture mismatch",
        };
        let downloaded = |contents: &[u8]| -> Result<tempfile::NamedTempFile> {
            let mut temp = tempfile::NamedTempFile::new_in(root)?;
            temp.write_all(contents)?;
            Ok(temp)
        };
        let error = weights.activate(downloaded(b"abd")?, root).unwrap_err();
        assert_eq!(error.to_string(), "Fixture mismatch");
        assert_eq!(fs::read_dir(root)?.count(), 0);

        weights.activate(downloaded(b"abc")?, root)?;
        assert_eq!(fs::read(root.join("fixture.bin"))?, b"abc");

        fs::write(weights.path(root), b"existing")?;
        assert!(weights.activate(downloaded(b"abc")?, root).is_err());
        assert_eq!(fs::read(weights.path(root))?, b"existing");
        assert_eq!(fs::read_dir(root)?.count(), 1);
        Ok(())
    }
}
