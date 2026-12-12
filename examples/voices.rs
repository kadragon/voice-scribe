use anyhow::{Result, ensure};
use std::path::Path;
use voice_scribe::speaker::*;
fn main() -> Result<()> {
    let mut speaker = Speaker::open(Path::new(".build"))?;
    let mut voice = |id, part| -> Result<_> {
        let mut f = hound::WavReader::open(format!(".build/samples/voice-{id}-{part}.wav"))?;
        speaker.voice(&f.samples::<i16>().collect::<hound::Result<Vec<_>>>()?)
    };
    let mut p = Profile::enroll("A", voice(0, 0)?, true)?;
    p.calibrate(&[voice(0, 1)?], &[voice(1, 0)?, voice(2, 0)?])?;
    let profiles = [p];
    let mut false_names = 0;
    for i in 1..=3 {
        for j in 1..=2 {
            if Profile::identify(&voice(i, j)?, &profiles).is_some() {
                false_names += 1;
            }
        }
    }
    println!(
        "False names {false_names}/6. Misses {}/1",
        Profile::identify(&voice(0, 2)?, &profiles).is_none() as u8
    );
    ensure!(false_names == 0);
    Ok(())
}
