use anyhow::{Result, ensure};
use chrono::{DateTime, FixedOffset, Local, TimeZone};
use serde::Deserialize;
use std::{
    ffi::{CString, c_char},
    path::{Path, PathBuf},
};
use voice_scribe::{engine::RATE, library::Input};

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

#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Eq)]
#[serde(from = "String")]
pub enum PlatformState {
    Recording,
    Stopped,
    Lost,
    Storage,
    Denied,
    Playback,
    Login,
    #[default]
    Other,
}

impl From<String> for PlatformState {
    fn from(value: String) -> Self {
        match value.as_str() {
            "recording" => Self::Recording,
            "stopped" => Self::Stopped,
            "lost" => Self::Lost,
            "storage" => Self::Storage,
            "denied" => Self::Denied,
            "playback" => Self::Playback,
            "login" => Self::Login,
            _ => Self::Other,
        }
    }
}

#[derive(Default, Deserialize)]
pub struct Status {
    pub state: PlatformState,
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

pub enum Command<'a> {
    StartRecording {
        input: Input,
        path: &'a Path,
        locate: bool,
    },
    StopRecording,
    SetPaused(bool),
    Play {
        path: &'a Path,
        start_frame: usize,
    },
    StopPlayback,
    RequestMicrophoneAccess,
    SetLaunchAtLogin(bool),
    InitializeUpdater,
    CheckForUpdates,
    ResetStatus,
}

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
                decode: *lib.get(b"vs_decode_timestamp")?,
                _library: lib,
            })
        }
    }
    /// Stand-in for the native bridge, which tests cannot assume is built.
    #[cfg(test)]
    pub fn fake(action: Action, poll: Poll, decode: Decode) -> Self {
        Self {
            action,
            poll,
            decode,
            _library: libloading::os::unix::Library::this().into(),
        }
    }
    pub fn dispatch(&self, command: Command<'_>) {
        let unused = Path::new("/");
        let (code, path, value) = match command {
            Command::StartRecording {
                input,
                path,
                locate,
            } => {
                let code = match input {
                    Input::Microphone => 0,
                    Input::System => 1,
                    Input::Both => 2,
                    Input::Import => 3, // Preserve the payload for existing settings.
                };
                (code, path, f64::from(u8::from(locate)))
            }
            Command::StopRecording => (3, unused, 0.),
            Command::SetPaused(paused) => (4, unused, f64::from(u8::from(paused))),
            Command::Play { path, start_frame } => (5, path, start_frame as f64 / RATE as f64),
            Command::StopPlayback => (6, unused, 0.),
            Command::RequestMicrophoneAccess => (7, unused, 0.),
            Command::SetLaunchAtLogin(enabled) => (8, unused, f64::from(u8::from(enabled))),
            Command::InitializeUpdater => (9, unused, 0.),
            Command::CheckForUpdates => (10, unused, 0.),
            Command::ResetStatus => (11, unused, 0.),
        };
        let path = CString::new(path.as_os_str().as_encoded_bytes()).unwrap();
        unsafe { (self.action)(code, path.as_ptr(), value) }
    }
    pub fn status(&self) -> Result<Status> {
        let mut buf = [0; 8192];
        let n = unsafe { (self.poll)(buf.as_mut_ptr(), buf.len()) };
        Ok(serde_json::from_slice(&buf[..n])?)
    }
    pub fn decode(&self, path: &Path, to: &Path) -> Result<Option<DateTime<FixedOffset>>> {
        let path = CString::new(path.as_os_str().as_encoded_bytes())?;
        let to = CString::new(to.as_os_str().as_encoded_bytes())?;
        let date = unsafe { (self.decode)(path.as_ptr(), to.as_ptr()) };
        ensure!(!date.is_infinite(), "Audio unavailable or unsupported");
        if date.is_nan() {
            return Ok(None);
        }
        Ok(Local
            .timestamp_opt(date.floor() as i64, 0)
            .single()
            .map(|d| d.fixed_offset()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{ffi::CStr, sync::Mutex};
    use voice_scribe::library::Place;

    #[test]
    fn status_decoding_preserves_wire_compatibility() -> Result<()> {
        let mut payload = serde_json::json!({
            "state": "idle",
            "seconds": 0.0,
            "level": 0.0,
            "playing": false,
            "login": false,
            "updates": false,
            "location": {},
        });
        for (state, expected) in [
            ("idle", PlatformState::Other),
            ("starting", PlatformState::Other),
            ("recording", PlatformState::Recording),
            ("stopping", PlatformState::Other),
            ("stopped", PlatformState::Stopped),
            ("lost", PlatformState::Lost),
            ("storage", PlatformState::Storage),
            ("denied", PlatformState::Denied),
            ("playback", PlatformState::Playback),
            ("login", PlatformState::Login),
            ("future state", PlatformState::Other),
            ("", PlatformState::Other),
        ] {
            payload["state"] = serde_json::json!(state);
            assert_eq!(
                serde_json::from_value::<Status>(payload.clone())?.state,
                expected,
                "{state:?}"
            );
        }
        for invalid in [
            serde_json::Value::Null,
            serde_json::json!(1),
            serde_json::json!({"recording": null}),
        ] {
            payload["state"] = invalid;
            assert!(serde_json::from_value::<Status>(payload.clone()).is_err());
        }
        payload.as_object_mut().unwrap().remove("state");
        assert!(serde_json::from_value::<Status>(payload).is_err());
        Ok(())
    }

    #[test]
    fn decode_accepts_recording_dates_before_the_epoch() -> Result<()> {
        unsafe extern "C" fn action(_: i32, _: *const c_char, _: f64) {}
        unsafe extern "C" fn poll(_: *mut u8, _: usize) -> usize {
            0
        }
        unsafe extern "C" fn decode(path: *const c_char, _: *const c_char) -> f64 {
            match unsafe { CStr::from_ptr(path) }.to_bytes() {
                b"archive.mov" => -86400.,
                b"before.mov" => -0.5,
                b"epoch.mov" => 0.,
                b"undated.wav" => f64::NAN,
                _ => f64::INFINITY,
            }
        }
        let platform = Platform::fake(action, poll, decode);
        let timestamp = |path: &str| {
            platform
                .decode(Path::new(path), Path::new("out.pcm"))
                .map(|d| d.map(|t| t.timestamp()))
        };
        assert_eq!(timestamp("archive.mov")?, Some(-86400));
        assert_eq!(timestamp("before.mov")?, Some(-1));
        assert_eq!(timestamp("epoch.mov")?, Some(0));
        assert_eq!(timestamp("undated.wav")?, None);
        assert!(timestamp("missing.wav").is_err());
        Ok(())
    }

    #[test]
    fn native_action_payloads() {
        static CALLS: Mutex<Vec<(i32, CString, f64)>> = Mutex::new(Vec::new());
        unsafe extern "C" fn record(code: i32, path: *const c_char, value: f64) {
            let path = unsafe { CStr::from_ptr(path) }.to_owned();
            CALLS.lock().unwrap().push((code, path, value));
        }
        unsafe extern "C" fn poll(_: *mut u8, _: usize) -> usize {
            0
        }
        unsafe extern "C" fn decode(_: *const c_char, _: *const c_char) -> f64 {
            0.
        }
        let platform = Platform::fake(record, poll, decode);
        let journal = Path::new("/recordings/녹음.pcm");
        let audio = Path::new("/recordings/녹음.wav");
        for input in [Input::Microphone, Input::System, Input::Both, Input::Import] {
            platform.dispatch(Command::StartRecording {
                input,
                path: journal,
                locate: true,
            });
        }
        platform.dispatch(Command::StartRecording {
            input: Input::Microphone,
            path: journal,
            locate: false,
        });
        platform.dispatch(Command::StopRecording);
        for enabled in [true, false] {
            platform.dispatch(Command::SetPaused(enabled));
            platform.dispatch(Command::SetLaunchAtLogin(enabled));
        }
        platform.dispatch(Command::Play {
            path: audio,
            start_frame: RATE / 2,
        });
        platform.dispatch(Command::StopPlayback);
        platform.dispatch(Command::RequestMicrophoneAccess);
        platform.dispatch(Command::InitializeUpdater);
        platform.dispatch(Command::CheckForUpdates);
        platform.dispatch(Command::ResetStatus);

        let expected = [
            (0, "/recordings/녹음.pcm", 1.),
            (1, "/recordings/녹음.pcm", 1.),
            (2, "/recordings/녹음.pcm", 1.),
            (3, "/recordings/녹음.pcm", 1.),
            (0, "/recordings/녹음.pcm", 0.),
            (3, "/", 0.),
            (4, "/", 1.),
            (8, "/", 1.),
            (4, "/", 0.),
            (8, "/", 0.),
            (5, "/recordings/녹음.wav", 0.5),
            (6, "/", 0.),
            (7, "/", 0.),
            (9, "/", 0.),
            (10, "/", 0.),
            (11, "/", 0.),
        ];
        let calls = CALLS.lock().unwrap();
        assert_eq!(calls.len(), expected.len());
        for ((code, path, value), (expected_code, expected_path, expected_value)) in
            calls.iter().zip(expected)
        {
            assert_eq!(
                (*code, path.as_bytes(), *value),
                (expected_code, expected_path.as_bytes(), expected_value)
            );
        }
    }

    #[test]
    fn nearby_aliases_across_the_antimeridian_are_ambiguous() {
        let fix = Location {
            lat: Some(0.),
            lon: Some(179.9998),
            accuracy: Some(10.),
            locality: Some("Locality".into()),
        };
        let rooms = [("Room A", 179.9997), ("Room B", -179.9999)].map(|(name, lon)| Place {
            name: name.into(),
            lat: 0.,
            lon,
        });
        assert_eq!(fix.suggestion(&rooms), fix.locality);
        assert_eq!(fix.suggestion(&rooms[1..]), Some(rooms[1].name.clone()));
    }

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
