use crate::engine::{RATE, Turn, read_pcm};
use anyhow::{Result, ensure};
use diarization::embed::EmbedModel;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{fs::File, path::Path};

#[derive(Clone, Serialize, Deserialize)]
pub struct Profile {
    pub name: String,
    voice: Vec<f32>,
    pub threshold: Option<f32>,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Learning {
    Updated,
    KeptPrevious,
}

fn similarity(a: &[f32], b: &[f32]) -> f32 {
    let dot = |a: &[f32], b: &[f32]| a.iter().zip(b).map(|(x, y)| x * y).sum::<f32>();
    dot(a, b) / (dot(a, a) * dot(b, b)).sqrt()
}
impl Profile {
    pub fn enroll(name: &str, voice: Vec<f32>, consent: bool) -> Result<Self> {
        ensure!(
            consent && !name.trim().is_empty(),
            "Consent and a name are required"
        );
        Ok(Self {
            name: name.trim().into(),
            voice,
            threshold: None,
        })
    }
    pub fn calibrate(&mut self, known: &[Vec<f32>], unknown: &[Vec<f32>]) -> Result<()> {
        self.threshold = None;
        self.threshold = Some(self.calibration_threshold(known, unknown)?);
        Ok(())
    }

    /// A single recording may lack enough distinct voices to replace a working calibration.
    pub fn learn(&mut self, known: &[Vec<f32>], unknown: &[Vec<f32>]) -> Result<Learning> {
        match self.calibration_threshold(known, unknown) {
            Ok(threshold) => {
                self.threshold = Some(threshold);
                Ok(Learning::Updated)
            }
            Err(_) if self.threshold.is_some() => Ok(Learning::KeptPrevious),
            Err(error) => Err(error),
        }
    }

    fn calibration_threshold(&self, known: &[Vec<f32>], unknown: &[Vec<f32>]) -> Result<f32> {
        let hit = known
            .iter()
            .map(|x| similarity(&self.voice, x))
            .fold(1., f32::min);
        let miss = unknown
            .iter()
            .map(|x| similarity(&self.voice, x))
            .fold(-1., f32::max);
        ensure!(
            !known.is_empty()
                && !unknown.is_empty()
                && hit < 0.9999
                && hit > miss + 0.1
                && hit > 0.45,
            "Insufficient separation"
        );
        Ok(((hit + miss) / 2.).max(0.45))
    }
    pub fn identify(voice: &[f32], profiles: &[Self]) -> Option<String> {
        let mut scores = profiles
            .iter()
            .map(|p| (similarity(&p.voice, voice), p))
            .collect::<Vec<_>>();
        scores.sort_by(|a, b| b.0.total_cmp(&a.0));
        let (score, p) = *scores.first()?;
        (score >= p.threshold? && scores.get(1).is_none_or(|other| score - other.0 > 0.08))
            .then(|| p.name.clone())
    }
}
const HASH: &str = "f23f04aa9d0f6b8b0a28de016d226dcbe92d7461a6e58045401acfbed623838a";
fn verify(path: &Path) -> Result<()> {
    let mut h = Sha256::new();
    std::io::copy(&mut File::open(path)?, &mut h)?;
    ensure!(
        format!("{:x}", h.finalize()) == HASH,
        "Speaker model checksum failed"
    );
    Ok(())
}
pub fn install(root: &Path, progress: impl FnMut(u64)) -> Result<()> {
    let temp = crate::engine::download(
        root,
        "https://huggingface.co/FinDIT-Studio/dia-models/resolve/6eef479c954ec180e79cee316af2f16d5f7720bd/wespeaker_resnet34_lm.onnx",
        progress,
    )?;
    verify(temp.path())?;
    temp.persist_noclobber(root.join("speaker.onnx"))?;
    Ok(())
}
pub struct Speaker(EmbedModel);
impl Speaker {
    pub fn open(root: &Path) -> Result<Self> {
        let path = root.join("speaker.onnx");
        verify(&path)?;
        Ok(Self(EmbedModel::from_file(path)?))
    }
    pub fn voice(&mut self, samples: &[i16]) -> Result<Vec<f32>> {
        ensure!(
            samples.len() >= RATE / 2 && samples.iter().any(|x| x.unsigned_abs() > 100),
            "Need a longer speech sample"
        );
        let pcm = samples
            .iter()
            .map(|s| *s as f32 / 32768.)
            .collect::<Vec<_>>();
        Ok(self.0.embed(&pcm)?.embedding().as_slice().to_vec())
    }
    pub fn label(&mut self, pcm: &Path, turns: &mut [Turn], profiles: &[Profile]) -> Result<()> {
        let mut clusters: Vec<Vec<f32>> = vec![];
        for t in turns {
            let data = read_pcm(pcm, t.start, t.end)?;
            let Ok(v) = self.voice(&data) else {
                t.speaker = "Unknown".into();
                continue;
            };
            if let Some(name) = Profile::identify(&v, profiles) {
                t.speaker = name;
                continue;
            }
            let best = clusters
                .iter()
                .enumerate()
                .map(|(i, x)| (i, similarity(x, &v)))
                .max_by(|a, b| a.1.total_cmp(&b.1));
            let index = if let Some((i, _)) = best.filter(|(_, score)| *score >= 0.45) {
                i
            } else {
                clusters.push(v);
                clusters.len() - 1
            };
            t.speaker = format!("Speaker {}", index + 1);
        }
        Ok(())
    }
}
