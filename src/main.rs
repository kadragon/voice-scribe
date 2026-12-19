mod i18n;
mod jobs;
mod platform;
mod ui;
use anyhow::{Result, ensure};
use eframe::egui::{self, ViewportCommand};
use global_hotkey::{
    GlobalHotKeyEvent, GlobalHotKeyManager, HotKeyState,
    hotkey::{Code, HotKey, Modifiers},
};
use i18n::tr;
use jobs::{Event, Job, Jobs};
use platform::{Command, Platform, PlatformState, Status};
use std::{
    fs,
    path::{Path, PathBuf},
    sync::{Arc, mpsc},
    time::{Duration, Instant},
};
use tray_icon::{
    MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent,
    menu::{Menu, MenuEvent, MenuItem},
};
use uuid::Uuid;
use voice_scribe::{
    engine::*,
    library::*,
    notes::{self, Choice},
    speaker::Profile,
};

struct App {
    root: PathBuf,
    settings: Settings,
    entries: Vec<Entry>,
    selected: Option<Uuid>,
    active: Option<Uuid>,
    platform: Arc<Platform>,
    status: Status,
    paused: bool,
    playing: Option<Uuid>,
    place_checked: bool,
    jobs: Jobs,
    processing: Option<Uuid>,
    busy: bool,
    downloaded: Option<u64>,
    notice: String,
    tray: TrayIcon,
    _keys: GlobalHotKeyManager,
    commands: mpsc::Receiver<String>,
    last_shortcut: Option<(String, Instant)>,
    quit: bool,
    last_sweep: Instant,
    screen: ui::Screen,
}
fn localize_tray(tray: &TrayIcon) -> Result<()> {
    let menu = Menu::new();
    for (id, label) in [
        (
            "toggle",
            tr("Start / Stop    ⌥⌘R", "녹음 시작 / 중지    ⌥⌘R"),
        ),
        ("mark", tr("Bookmark    ⌥⌘B", "책갈피 추가    ⌥⌘B")),
        ("show", tr("Library", "보관함")),
        ("settings", tr("Settings", "설정")),
        ("quit", tr("Quit", "종료")),
    ] {
        menu.append(&MenuItem::with_id(id, label, true, None))?;
    }
    tray.set_menu(Some(Box::new(menu)));
    tray.set_tooltip(Some(tr(
        "Voice Scribe · Click to start or stop recording · Right-click for the menu",
        "Voice Scribe · 클릭하면 녹음을 시작하거나 중지합니다. 오른쪽 클릭으로 메뉴를 엽니다.",
    )))?;
    Ok(())
}

fn main() -> Result<()> {
    let root = PathBuf::from(std::env::var_os("HOME").unwrap())
        .join("Library/Application Support/VoiceScribe");
    fs::create_dir_all(&root)?;
    let lock = fs::File::create(root.join(".running"))?;
    lock.try_lock()?;
    let (settings, entries) = load(&root)?;
    i18n::set_language(&settings.ui_language);
    let platform = Arc::new(Platform::open()?);
    let opts = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([1020., 710.])
            .with_min_inner_size([830., 570.])
            .with_title("Voice Scribe"),
        ..Default::default()
    };
    eframe::run_native(
        "Voice Scribe",
        opts,
        Box::new(move |cc| {
            let ctx = &cc.egui_ctx;
            ui::style(ctx);
            platform.dispatch(Command::InitializeUpdater);
            let jobs = Jobs::new(root.clone(), platform.clone());
            let (tx, commands) = mpsc::channel();
            let tray = TrayIconBuilder::new()
                .with_title("◉")
                .with_menu_on_left_click(false)
                .build()?;
            localize_tray(&tray)?;
            let send = {
                let ctx = ctx.clone();
                move |id: String| {
                    let _ = tx.send(id);
                    ctx.request_repaint();
                }
            };
            let menu_send = send.clone();
            MenuEvent::set_event_handler(Some(Arc::new(move |e: MenuEvent| menu_send(e.id.0))));
            let click = send.clone();
            TrayIconEvent::set_event_handler(Some(move |event| {
                if matches!(
                    event,
                    TrayIconEvent::Click {
                        button: MouseButton::Left,
                        button_state: MouseButtonState::Up,
                        ..
                    }
                ) {
                    click("toggle".into());
                }
            }));
            let keys = GlobalHotKeyManager::new()?;
            let modifiers = Some(Modifiers::META | Modifiers::ALT);
            let record = HotKey::new(modifiers, Code::KeyR);
            let bookmark = HotKey::new(modifiers, Code::KeyB);
            let mut notice = String::new();
            if keys.register_all(&[record, bookmark]).is_err() {
                notice = tr(
                    "Global shortcuts unavailable. Check Keyboard settings.",
                    "전역 단축키를 사용할 수 없습니다. 키보드 설정을 확인하세요.",
                )
                .into();
            }
            GlobalHotKeyEvent::set_event_handler(Some(move |e: GlobalHotKeyEvent| {
                if e.state == HotKeyState::Pressed {
                    send(
                        if e.id == record.id() {
                            "toggle"
                        } else {
                            "mark"
                        }
                        .into(),
                    );
                }
            }));
            let screen = ui::Screen::new(&settings);
            let selected = entries.first().map(|e| e.id);
            let mut app = App {
                root,
                entries,
                settings,
                selected,
                active: None,
                platform,
                status: Status::default(),
                paused: false,
                playing: None,
                place_checked: false,
                jobs,
                processing: None,
                busy: false,
                downloaded: None,
                notice,
                tray,
                _keys: keys,
                commands,
                last_shortcut: None,
                quit: false,
                last_sweep: Instant::now(),
                screen,
            };
            for i in 0..app.entries.len() {
                if app.entries[i].phase == Phase::Exporting {
                    app.publish(i, Choice::Auto);
                }
            }
            app.expire();
            Ok(Box::new(app))
        }),
    )
    .map_err(|e| anyhow::anyhow!(e.to_string()))
}

fn is_retention_candidate(entry: &Entry, days: i64, now: i64, playing: Option<Uuid>) -> bool {
    Some(entry.id) != playing && entry.eligible(days, now)
}

impl App {
    fn index(&self, id: Option<Uuid>) -> Option<usize> {
        self.entries.iter().position(|e| Some(e.id) == id)
    }
    fn sweep_result(&mut self, result: Result<()>) {
        if let Err(e) = result {
            self.notice = e.to_string();
        }
    }
    fn persist(&mut self, i: usize) {
        if self.entries[i].save(&self.root).is_err() {
            self.notice = tr(
                "Library write failed. Check disk space and permissions.",
                "보관함에 저장할 수 없습니다. 디스크 여유 공간과 쓰기 권한을 확인하세요.",
            )
            .into();
            if self.active == Some(self.entries[i].id) {
                self.platform.dispatch(Command::StopRecording);
            }
        }
    }
    fn configure(&mut self) {
        self.sweep_result(save(&self.root.join("settings.json"), &self.settings));
    }
    fn expire(&mut self) {
        self.last_sweep = Instant::now();
        let now = chrono::Utc::now().timestamp();
        for i in 0..self.entries.len() {
            let e = &mut self.entries[i];
            if is_retention_candidate(e, self.settings.days, now, self.playing) {
                let result = e
                    .expire(self.settings.days, now)
                    .and_then(|_| e.save(&self.root));
                self.sweep_result(result);
            }
        }
    }
    fn add(&mut self, e: Entry) -> Result<()> {
        e.save(&self.root)?;
        if !self.settings.setup {
            self.settings.setup = true;
            self.configure();
        }
        self.show_recordings();
        self.selected = Some(e.id);
        self.entries.insert(0, e);
        Ok(())
    }
    fn toggle(&mut self) -> Result<()> {
        if self.active.is_some() {
            if self.status.state == PlatformState::Recording {
                self.platform.dispatch(Command::StopRecording);
            }
            return Ok(());
        }
        let e = Entry::new(&self.settings);
        tempfile::NamedTempFile::new_in(&self.settings.recording)?;
        let path = e.journal();
        let id = e.id;
        self.add(e)?;
        self.active = Some(id);
        self.paused = false;
        self.place_checked = false;
        self.platform.dispatch(Command::StartRecording {
            input: self.settings.input,
            path: &path,
            locate: self.settings.locate,
        });
        Ok(())
    }
    fn mark(&mut self) {
        if let Some(i) = self.index(self.active)
            && self.status.state == PlatformState::Recording
        {
            self.entries[i].marks.push((
                (self.status.seconds * RATE as f64) as usize,
                std::mem::take(&mut self.screen.mark),
            ));
            self.persist(i);
        }
    }
    fn show(ctx: &egui::Context) {
        // On macOS, winit ignores focus requests for hidden or minimized windows.
        ctx.send_viewport_cmd(ViewportCommand::Visible(true));
        ctx.send_viewport_cmd(ViewportCommand::Minimized(false));
        ctx.send_viewport_cmd(ViewportCommand::Focus);
    }
    fn command(&mut self, id: &str, ctx: &egui::Context) -> Result<()> {
        // AppKit can deliver the same chord through both the global and focused handlers.
        if matches!(id, "toggle" | "mark") {
            if self
                .last_shortcut
                .as_ref()
                .is_some_and(|(prev, at)| prev == id && at.elapsed() < Duration::from_millis(120))
            {
                return Ok(());
            }
            self.last_shortcut = Some((id.to_owned(), Instant::now()));
        }
        match id {
            "toggle" => {
                self.toggle()?;
                if self.active.is_some() {
                    Self::show(ctx);
                    self.screen.settings = false;
                }
            }
            "mark" => self.mark(),
            "show" | "settings" => {
                Self::show(ctx);
                self.screen.settings = id == "settings";
            }
            "quit" => {
                ensure!(
                    self.active.is_none(),
                    "{}",
                    tr("Stop recording first.", "먼저 녹음을 중지하세요.")
                );
                self.quit = true;
                ctx.send_viewport_cmd(ViewportCommand::Close);
            }
            _ => {}
        }
        Ok(())
    }
    fn publish(&mut self, i: usize, choice: Choice) {
        let e = &mut self.entries[i];
        if let Err(err) = notes::publish(
            &self.root,
            e,
            &self.settings,
            choice,
            chrono::Utc::now().timestamp(),
        ) {
            e.phase = Phase::Failed;
            e.error = format!("{} {err}", tr("Export failed.", "내보내지 못했습니다."));
            self.persist(i);
        }
    }
    fn submit(&mut self, job: Job) {
        self.notice.clear();
        self.downloaded = matches!(job, Job::Download(_)).then_some(0);
        self.busy = true;
        self.jobs.submit(job);
    }
    fn event(&mut self, event: Event) {
        match event {
            Event::Source(e) => {
                if let Some(i) = self.index(Some(e.id)) {
                    self.entries[i] = *e;
                    self.persist(i);
                }
            }
            Event::Progress(id, end, turns) => {
                if let Some(i) = self.index(Some(id)) {
                    let e = &mut self.entries[i];
                    e.progress = end;
                    e.staged.extend(turns);
                    if e.phase != Phase::Processing {
                        self.processing = None;
                    }
                    self.persist(i);
                }
            }
            Event::Ready(e) => {
                self.processing = None;
                if let Some(i) = self.index(Some(e.id)) {
                    self.entries[i] = *e;
                    self.persist(i);
                    self.publish(i, Choice::Auto);
                }
            }
            Event::Failed(id, msg) => {
                self.processing = None;
                if let Some(i) = self.index(Some(id)) {
                    let e = &mut self.entries[i];
                    if e.phase != Phase::Recording && e.phase != Phase::Interrupted {
                        e.phase = Phase::Failed;
                    }
                    e.error = msg;
                    self.persist(i);
                }
            }
            Event::Downloaded(bytes) => self.downloaded = Some(bytes),
            other => {
                self.downloaded = None;
                self.busy = false;
                match other {
                    Event::Installed(model) => {
                        if let Some(m) = model {
                            self.settings.model = m;
                            self.configure();
                        }
                        self.notice = tr(
                            "Download verified and installed.",
                            "다운로드한 모델을 검증하고 설치했습니다.",
                        )
                        .into();
                    }
                    Event::Voice(v) => self.screen.voice = Some(v),
                    Event::Calibration(i, known, unknown) => {
                        if let Some(p) = self.settings.profiles.get_mut(i) {
                            let result = p.calibrate(&known, &unknown);
                            self.sweep_result(result);
                            self.configure();
                        }
                    }
                    Event::Learned(i, known, unknown) => {
                        // Learning from one recording must not switch off a working profile.
                        if let Some(p) = self.settings.profiles.get_mut(i) {
                            let mut next = p.clone();
                            match next.calibrate(&known, &unknown) {
                                Ok(()) => {
                                    *p = next;
                                    self.configure();
                                }
                                Err(_) if p.threshold.is_some() => {
                                    self.notice = tr(
                                        "This recording could not separate the voices. The previous calibration was kept.",
                                        "이 녹음으로는 목소리를 구분하기 어려워 기존 보정을 유지했습니다.",
                                    )
                                    .into()
                                }
                                Err(e) => self.notice = e.to_string(),
                            }
                        }
                    }
                    Event::Error(msg) => self.notice = msg,
                    Event::Removed => {
                        if !self.settings.model.path(&self.root).is_file() {
                            self.settings.model = Model::ALL
                                .into_iter()
                                .find(|m| m.path(&self.root).is_file())
                                .unwrap_or_default();
                            self.configure();
                        }
                        self.notice = tr("Model removed.", "모델을 삭제했습니다.").into()
                    }
                    _ => unreachable!(),
                }
            }
        }
    }
    fn tick(&mut self) -> Result<()> {
        self.status = self.platform.status()?;
        if !self.status.playing {
            self.playing = None;
        }
        if let Some(i) = self.index(self.active) {
            let e = &mut self.entries[i];
            if self.status.state == PlatformState::Recording {
                e.frames = (self.status.seconds * RATE as f64) as usize;
                self.tray.set_title(Some(format!(
                    "{} {}",
                    if self.paused { "Ⅱ" } else { "●" },
                    clock(e.frames)
                )));
                let loc = &self.status.location;
                if !self.place_checked
                    && self.settings.locate
                    && let Some(suggestion) = loc.suggestion(&self.settings.places)
                {
                    self.place_checked = true;
                    if e.place.is_empty() {
                        e.place = suggestion;
                        e.save(&self.root)?;
                    }
                }
            } else if matches!(
                self.status.state,
                PlatformState::Stopped
                    | PlatformState::Lost
                    | PlatformState::Storage
                    | PlatformState::Denied
            ) {
                e.frames = e
                    .journal()
                    .metadata()
                    .map(|m| m.len() as usize / 2)
                    .unwrap_or_default();
                if self.status.state == PlatformState::Stopped && e.frames > 0 {
                    e.phase = Phase::Queued;
                } else {
                    e.phase = Phase::Interrupted;
                    let reason = match self.status.state {
                        PlatformState::Denied => {
                            tr("Recording permission denied.", "녹음 권한이 없습니다.")
                        }
                        PlatformState::Lost => tr("Audio input lost.", "오디오 입력이 끊겼습니다."),
                        PlatformState::Storage => {
                            tr("Could not save audio.", "녹음을 저장하지 못했습니다.")
                        }
                        _ => tr("No audio was recorded.", "녹음된 오디오가 없습니다."),
                    };
                    e.error = format!(
                        "{reason} {} {}",
                        tr("Recoverable audio", "복구 가능한 녹음"),
                        clock(e.frames)
                    );
                    self.notice = e.error.clone();
                }
                self.active = None;
                self.tray.set_title(Some("◉"));
                self.platform.dispatch(Command::ResetStatus);
                self.persist(i);
            }
        } else if matches!(
            self.status.state,
            PlatformState::Denied | PlatformState::Playback | PlatformState::Login
        ) {
            self.notice = match self.status.state {
                PlatformState::Denied => tr(
                    "Check microphone access in System Settings → Privacy & Security.",
                    "시스템 설정 → 개인정보 보호 및 보안에서 마이크 권한을 확인하세요.",
                ),
                PlatformState::Playback => tr(
                    "Playback failed. Check access to the original audio file.",
                    "재생할 수 없습니다. 원본 오디오 파일과 접근 권한을 확인하세요.",
                ),
                _ => tr(
                    "Check Login Items in System Settings → General.",
                    "시스템 설정 → 일반에서 로그인 항목을 확인하세요.",
                ),
            }
            .into();
            self.platform.dispatch(Command::ResetStatus);
        }
        while let Ok(event) = self.jobs.rx.try_recv() {
            self.event(event);
        }
        if self.processing.is_none() && !self.busy {
            for e in &mut self.entries {
                if e.trash {
                    continue;
                }
                let live = e.phase == Phase::Recording;
                if live
                    && (!live_chunk_ready(e.frames, e.progress)
                        || !e.error.is_empty()
                        || !e.model.path(&self.root).exists())
                {
                    continue;
                }
                if !live && !matches!(e.phase, Phase::Queued | Phase::Processing) {
                    continue;
                }
                if !live {
                    e.phase = Phase::Processing;
                    e.save(&self.root)?;
                }
                self.processing = Some(e.id);
                self.jobs.submit(Job::Transcribe(
                    Box::new(e.clone()),
                    self.settings.profiles.clone(),
                ));
                break;
            }
        }
        if self.last_sweep.elapsed() > Duration::from_secs(3600) {
            self.expire();
        }
        Ok(())
    }
}

impl eframe::App for App {
    fn update(&mut self, ctx: &egui::Context, _: &mut eframe::Frame) {
        if ctx.input(|i| i.viewport().close_requested()) && !self.quit {
            ctx.send_viewport_cmd(ViewportCommand::CancelClose);
            ctx.send_viewport_cmd(ViewportCommand::Visible(false));
        }
        for (key, id) in [(egui::Key::R, "toggle"), (egui::Key::B, "mark")] {
            let chord = egui::Modifiers::COMMAND | egui::Modifiers::ALT;
            if ctx.input_mut(|i| {
                let pressed = i.events.iter().any(|event| {
                    matches!(event,
                        egui::Event::Key { key: k, modifiers, pressed: true, repeat: false, .. }
                        if *k == key && modifiers.matches_exact(chord)
                    )
                });
                if pressed {
                    i.consume_key(chord, key);
                }
                pressed
            }) && let Err(e) = self.command(id, ctx)
            {
                self.notice = e.to_string();
            }
        }
        while let Ok(id) = self.commands.try_recv() {
            if let Err(e) = self.command(&id, ctx) {
                self.notice = e.to_string();
                Self::show(ctx);
            }
        }
        if let Err(e) = self.tick() {
            self.notice = e.to_string();
        }
        let language = self.settings.ui_language.clone();
        self.view(ctx);
        if self.settings.ui_language != language {
            i18n::set_language(&self.settings.ui_language);
            self.sweep_result(localize_tray(&self.tray));
            ctx.request_repaint();
        }
        ctx.request_repaint_after(Duration::from_millis(if self.active.is_some() {
            100
        } else {
            500
        }));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn retention_detail_and_playback_follow_first_export() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let root = dir.path();
        let (settings, _) = load(root)?;
        let mut entry = Entry::new(&settings);
        wave(&entry.audio, std::iter::repeat_n(700, 16))?;
        entry.original = Some(Identity::read(&entry.audio)?);
        entry.turns.push(Turn {
            start: 0,
            end: 16,
            text: "Synthetic speech".into(),
            speaker: String::new(),
        });
        assert_eq!(entry.retention(7, 0), Retention::Pending);
        let completed = 1_700_000_000;
        notes::publish(root, &mut entry, &settings, Choice::Auto, completed)?;

        let now = completed + 7 * 86_400;
        notes::publish(root, &mut entry, &settings, Choice::Auto, completed + 60)?;
        let note = &entry.receipt.as_ref().unwrap().path;
        let audio = fs::read(&entry.audio)?;
        let markdown = fs::read(note)?;
        assert_eq!(entry.retention(7, now - 1), Retention::From(now));
        let local = chrono::DateTime::from_timestamp(now, 0)
            .unwrap()
            .with_timezone(&chrono::Local);
        assert_eq!(
            ui::retention_label(entry.retention(7, now - 1), false),
            format!(
                "{}부터 삭제 대상",
                local.format("%Y년 %-m월 %-d일 %H:%M:%S")
            )
        );
        assert_eq!(
            entry.retention(30, now),
            Retention::From(completed + 30 * 86_400)
        );
        assert!(!entry.eligible(7, now - 1));
        for time in [now, now + 1] {
            assert_eq!(entry.retention(7, time), Retention::Due);
            assert_eq!(
                ui::retention_label(entry.retention(7, time), false),
                "삭제 대상"
            );
        }
        assert!(is_retention_candidate(&entry, 7, now, None));
        assert!(!is_retention_candidate(&entry, 7, now, Some(entry.id)));
        assert!(is_retention_candidate(&entry, 7, now, Some(Uuid::new_v4())));
        assert_eq!(entry.retention(0, now), Retention::Excluded);
        entry.pin = true;
        assert!(!entry.eligible(7, now));
        assert_eq!(
            ui::retention_label(entry.retention(7, now), false),
            "자동 정리 제외"
        );
        entry.pin = false;
        entry.source = Input::Import;
        assert_eq!(entry.retention(7, now), Retention::Excluded);
        assert_eq!(fs::read(&entry.audio)?, audio);
        assert_eq!(fs::read(note)?, markdown);
        Ok(())
    }
}
