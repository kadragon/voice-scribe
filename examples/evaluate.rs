use anyhow::{Result, ensure};
use std::{io::Write, path::Path, time::Instant};
use voice_scribe::engine::*;
fn main() -> Result<()> {
    let root = Path::new(".build");
    let mut engine = Engine::load(
        match std::env::args().nth(1).as_deref() {
            Some("base") => Model::Base,
            Some("small") => Model::Small,
            _ => Model::Cohere,
        },
        root,
    )?;
    let long = std::env::args().any(|a| a == "--long");
    let start = Instant::now();
    for i in 0..if long { 1 } else { 10 } {
        let name = if long {
            "ten".to_owned()
        } else {
            i.to_string()
        };
        let mut wav = hound::WavReader::open(root.join(format!("samples/{name}.wav")))?;
        let mut pcm = tempfile::NamedTempFile::new()?;
        let data = wav.samples::<i16>().collect::<hound::Result<Vec<_>>>()?;
        let bytes: Vec<u8> = data.iter().flat_map(|v| v.to_le_bytes()).collect();
        let mut progress = 0;
        let mut all = vec![];
        for _ in 0..if long { 6 } else { 1 } {
            pcm.write_all(&bytes)?;
            while let Some((end, words)) = chunk(pcm.path(), progress, false, |s| {
                engine.recognize(s, "ko", "")
            })? {
                progress = end;
                all.extend(words);
            }
        }
        let stop = Instant::now();
        while let Some((end, words)) = chunk(pcm.path(), progress, true, |s| {
            engine.recognize(s, "ko", "")
        })? {
            progress = end;
            all.extend(words);
        }
        let text = all
            .iter()
            .map(|t| t.text.as_str())
            .collect::<Vec<_>>()
            .join(" ");
        ensure!(all.windows(2).all(|w| w[0].start <= w[1].start));
        if long {
            println!(
                "seconds {} total {:?}, final drain {:?}",
                progress / RATE,
                start.elapsed(),
                stop.elapsed()
            );
            for phrase in ["오늘", "화요일", "마지막"] {
                println!("{phrase} {}", text.matches(phrase).count());
            }
        } else {
            println!("{i} {text}");
        }
    }
    println!("{:?}", start.elapsed());
    Ok(())
}
