use anyhow::{Result, ensure};
use serde::Deserialize;
use std::{
    ffi::{CString, c_char},
    path::{Path, PathBuf},
};

#[derive(Default, Deserialize, Clone)]
pub struct Location {
    pub lat: Option<f64>,
    pub lon: Option<f64>,
    pub accuracy: Option<f64>,
    pub locality: Option<String>,
}
impl Location {
    pub fn suggestion(&self, places: &[voice_scribe::library::Place]) -> Option<String> {
        let (lat, lon) = (self.lat?, self.lon?);
        let mut nearby = places
            .iter()
            .filter(|p| !p.name.trim().is_empty() && p.nearby(lat, lon));
        match (nearby.next(), nearby.next()) {
            (Some(p), None) if self.accuracy.is_some_and(|a| (0.0..=100.).contains(&a)) => {
                Some(p.name.clone())
            }
            _ => self.locality.clone(),
        }
    }
}

#[derive(Default, Deserialize)]
pub struct Status {
    pub state: String,
    pub seconds: f64,
    pub level: f32,
    pub playing: bool,
    pub login: bool,
    pub updates: bool,
    pub location: Location,
}
type Action = unsafe extern "C" fn(i32, *const c_char, f64);
type Poll = unsafe extern "C" fn(*mut u8, usize) -> usize;
type Decode = unsafe extern "C" fn(*const c_char, *const c_char) -> f64;

pub struct Platform {
    action: Action,
    poll: Poll,
    decode: Decode,
    _library: libloading::Library,
}
impl Platform {
    pub fn open() -> Result<Self> {
        let mut path = std::env::current_exe()?
            .parent()
            .unwrap()
            .join("../Frameworks/libVoiceScribe.dylib");
        if cfg!(debug_assertions) && !path.exists() {
            path = PathBuf::from(".build/out/Products/Release/libVoiceScribe.dylib");
        }
        // Resolve only the bundled macOS bridge. Keep its image loaded while
        // AppKit callbacks and the decoder thread hold references.
        unsafe {
            let lib = libloading::Library::new(path)?;
            Ok(Self {
                action: *lib.get(b"vs_action")?,
                poll: *lib.get(b"vs_status")?,
                decode: *lib.get(b"vs_decode")?,
                _library: lib,
            })
        }
    }
    pub fn call(&self, code: i32, path: &Path, value: f64) {
        let path = CString::new(path.as_os_str().as_encoded_bytes()).unwrap();
        unsafe { (self.action)(code, path.as_ptr(), value) }
    }
    pub fn send(&self, code: i32) {
        self.call(code, Path::new("/"), 0.)
    }
    pub fn status(&self) -> Result<Status> {
        let mut buf = [0; 8192];
        let n = unsafe { (self.poll)(buf.as_mut_ptr(), buf.len()) };
        Ok(serde_json::from_slice(&buf[..n])?)
    }
    pub fn decode(&self, path: &Path, to: &Path) -> Result<f64> {
        let path = CString::new(path.as_os_str().as_encoded_bytes())?;
        let to = CString::new(to.as_os_str().as_encoded_bytes())?;
        let date = unsafe { (self.decode)(path.as_ptr(), to.as_ptr()) };
        ensure!(date >= 0., "Audio unavailable or unsupported");
        Ok(date)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use voice_scribe::library::Place;

    #[test]
    fn location_requires_one_unambiguous_alias() {
        let a = Place {
            name: "Room 1".into(),
            lat: 37.,
            lon: 127.,
        };
        let b = Place {
            name: "Room 2".into(),
            lon: 127.0001,
            ..a.clone()
        };
        let mut fix = Location::default();
        assert_eq!(fix.suggestion(std::slice::from_ref(&a)), None);
        fix.lat = Some(a.lat);
        fix.lon = Some(a.lon);
        fix.locality = Some("City".into());
        fix.accuracy = Some(200.);
        assert_eq!(fix.suggestion(std::slice::from_ref(&a)), fix.locality);
        fix.accuracy = Some(10.);
        assert_eq!(
            fix.suggestion(std::slice::from_ref(&a)),
            Some(a.name.clone())
        );
        assert_eq!(fix.suggestion(&[a, b]), fix.locality);
    }
}
