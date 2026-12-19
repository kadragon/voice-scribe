use crate::i18n::tr;
pub(super) fn retention_label(status: Retention, playing: bool) -> String {
    let pending = tr("Cleanup date undecided", "삭제 대상 날짜 미정");
    match status {
        Retention::Excluded => tr("Excluded from automatic cleanup", "자동 정리 제외").into(),
        Retention::Pending => pending.into(),
        Retention::Due if playing => tr(
            "Eligible for deletion · paused during playback",
            "삭제 대상 · 재생 중 정리 보류",
        )
        .into(),
        Retention::Due => tr("Eligible for deletion", "삭제 대상").into(),
        Retention::From(at) => {
            let Some(date) = chrono::DateTime::from_timestamp(at, 0) else {
                return pending.into();
            };
            date.with_timezone(&chrono::Local)
                .format(tr(
                    "Eligible for deletion from %Y-%m-%d %H:%M:%S",
                    "%Y년 %-m월 %-d일 %H:%M:%S부터 삭제 대상",
                ))
                .to_string()
        }
    }
}

fn phase_label(phase: Phase) -> &'static str {
    match phase {
        Phase::Recording => tr("Recording", "녹음 중"),
        Phase::Interrupted => tr("Interrupted", "중단됨"),
        Phase::Queued => tr("Queued", "대기 중"),
        Phase::Processing => tr("Processing", "전사 중"),
        Phase::Exporting => tr("Exporting", "내보내는 중"),
        Phase::Conflict => tr("Conflict", "저장 확인 필요"),
        Phase::Complete => tr("Complete", "완료"),
        Phase::Failed => tr("Failed", "실패"),
    }
}
#[derive(Debug, PartialEq)]
enum EntryActions {
    RestoreOnly,
    Waiting,
    Available,
}

fn entry_actions(e: &Entry, processing: Option<Uuid>) -> EntryActions {
    if e.trash {
        EntryActions::RestoreOnly
    } else if processing == Some(e.id)
        || matches!(
            e.phase,
            Phase::Processing | Phase::Queued | Phase::Exporting
        )
    {
        // An interrupted recording can still receive progress from the last live chunk.
        EntryActions::Waiting
    } else {
        EntryActions::Available
    }
}

fn display_title(e: &Entry) -> String {
    if e.topic.trim().is_empty() {
        format!(
            "{} {}",
            tr("Untitled", "제목 없음"),
            e.start.format("%Y-%m-%d %H-%M-%S")
        )
    } else {
        e.title()
    }
}
use super::*;
use egui::{Button, Color32, RichText, TextEdit, Ui};
use rfd::FileDialog;

use egui_phosphor::regular as icon;
const GREEN: Color32 = Color32::from_rgb(0, 103, 207);
const RED: Color32 = Color32::from_rgb(206, 48, 59);

#[derive(Clone, Copy, Hash, PartialEq, Eq)]
enum SettingsTab {
    General,
    Storage,
    LanguageAndPlaces,
    Speakers,
    Markdown,
}

impl SettingsTab {
    const ALL: [Self; 5] = [
        Self::General,
        Self::Storage,
        Self::LanguageAndPlaces,
        Self::Speakers,
        Self::Markdown,
    ];

    fn label(self) -> (&'static str, &'static str) {
        match self {
            Self::General => (icon::SLIDERS, tr("General", "일반")),
            Self::Storage => (icon::HARD_DRIVE, tr("Storage", "저장 공간")),
            Self::LanguageAndPlaces => (icon::TRANSLATE, tr("Language & Places", "언어 및 장소")),
            Self::Speakers => (icon::USERS, tr("Speakers", "화자")),
            Self::Markdown => (icon::FILE_TEXT, "Markdown"),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum LibraryFilter {
    All,
    Favorites,
    Trash,
}

impl LibraryFilter {
    const ALL: [Self; 3] = [Self::All, Self::Favorites, Self::Trash];

    fn label(self) -> (&'static str, &'static str) {
        match self {
            Self::All => (icon::WAVEFORM, tr("All Recordings", "모든 녹음")),
            Self::Favorites => (icon::STAR, tr("Favorites", "즐겨찾기")),
            Self::Trash => (icon::TRASH, tr("Trash", "휴지통")),
        }
    }

    fn recordings<'a>(self, entries: &'a [Entry], query: &str) -> impl Iterator<Item = &'a Entry> {
        entries.iter().filter(move |entry| {
            let in_filter = match self {
                Self::All => !entry.trash,
                Self::Favorites => !entry.trash && entry.favorite,
                Self::Trash => entry.trash,
            };
            in_filter && entry.matches(query)
        })
    }
}

pub fn style(ctx: &egui::Context) {
    let mut fonts = egui::FontDefinitions::default();
    for (key, path) in [("mac", "SFNS.ttf"), ("kr", "AppleSDGothicNeo.ttc")] {
        if let Ok(bytes) = fs::read(format!("/System/Library/Fonts/{path}")) {
            fonts
                .font_data
                .insert(key.into(), egui::FontData::from_owned(bytes).into());
            if key == "mac" {
                fonts
                    .families
                    .get_mut(&egui::FontFamily::Proportional)
                    .unwrap()
                    .insert(0, key.into());
            } else {
                for family in fonts.families.values_mut() {
                    family.push(key.into());
                }
            }
        }
    }
    egui_phosphor::add_to_fonts(&mut fonts, egui_phosphor::Variant::Regular);
    ctx.set_fonts(fonts);
    ctx.all_styles_mut(|s| {
        let v = &mut s.visuals;
        let dark = v.dark_mode;
        v.panel_fill = if dark {
            Color32::from_gray(36)
        } else {
            Color32::from_rgb(249, 249, 251)
        };
        v.selection.bg_fill = if dark {
            Color32::from_rgb(52, 80, 117)
        } else {
            Color32::from_rgb(210, 229, 252)
        };
        v.selection.stroke.color = if dark {
            Color32::WHITE
        } else {
            Color32::from_rgb(0, 75, 157)
        };
        v.widgets.inactive.weak_bg_fill = if dark {
            Color32::from_gray(68)
        } else {
            Color32::from_rgb(232, 233, 237)
        };
        v.widgets.noninteractive.bg_stroke.color = if dark {
            Color32::from_gray(70)
        } else {
            Color32::from_rgb(223, 224, 229)
        };
        for w in [
            &mut v.widgets.inactive,
            &mut v.widgets.hovered,
            &mut v.widgets.active,
            &mut v.widgets.open,
        ] {
            w.corner_radius = 7.into();
        }
        s.spacing.item_spacing = egui::vec2(9., 8.);
        s.spacing.button_padding = egui::vec2(11., 6.);
        s.spacing.interact_size.y = 24.;
        for kind in [egui::TextStyle::Body, egui::TextStyle::Button] {
            s.text_styles.insert(kind, egui::FontId::proportional(14.));
        }
    });
}
fn primary(label: &str) -> Button<'_> {
    Button::new(RichText::new(label).color(Color32::WHITE).strong())
        .corner_radius(8)
        .fill(GREEN)
}
fn muted(ui: &mut Ui, text: impl Into<String>) {
    let color = if ui.visuals().dark_mode {
        Color32::from_gray(190)
    } else {
        Color32::from_rgb(91, 95, 105)
    };
    ui.label(RichText::new(text).color(color).size(13.));
}
fn heading(ui: &mut Ui, text: &str) {
    ui.add_space(4.);
    ui.label(RichText::new(text).size(15.).strong());
}
fn group(ui: &mut Ui, content: impl FnOnce(&mut Ui)) {
    egui::Frame::new()
        .corner_radius(11)
        .stroke(ui.visuals().widgets.noninteractive.bg_stroke)
        .fill(if ui.visuals().dark_mode {
            Color32::from_gray(45)
        } else {
            Color32::WHITE
        })
        .inner_margin(egui::Margin::symmetric(15, 9))
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            content(ui);
        });
}
fn nav(ui: &mut Ui, selected: bool, icon: &str, title: &str) -> bool {
    let text = RichText::new(format!("{icon}   {title}")).size(14.);
    ui.add_sized(
        [ui.available_width(), 31.],
        Button::selectable(selected, text)
            .right_text("")
            .corner_radius(8),
    )
    .clicked()
}
fn audio() -> FileDialog {
    FileDialog::new().add_filter(
        tr("Audio", "오디오"),
        &[
            "wav", "m4a", "mp3", "aac", "aiff", "flac", "caf", "mp4", "mov",
        ],
    )
}
fn pick_dir(ui: &mut Ui, label: &str, path: &mut PathBuf) {
    ui.horizontal(|ui| {
        ui.label(format!("{}   {label}", icon::FOLDER));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if ui.button(tr("Choose…", "선택…")).clicked()
                && let Some(dir) = FileDialog::new().set_directory(&*path).pick_folder()
            {
                if tempfile::NamedTempFile::new_in(&dir).is_ok() {
                    *path = dir;
                } else {
                    rfd::MessageDialog::new()
                        .set_title(tr("Folder unavailable", "사용할 수 없는 폴더"))
                        .set_description(tr(
                            "Choose a writable folder.",
                            "쓰기 권한이 있는 폴더를 선택하세요.",
                        ))
                        .show();
                }
            }
            let short = path
                .components()
                .rev()
                .take(2)
                .map(|c| c.as_os_str().to_string_lossy())
                .collect::<Vec<_>>()
                .into_iter()
                .rev()
                .collect::<Vec<_>>()
                .join(" / ");
            ui.add(egui::Label::new(RichText::new(short).weak()).truncate())
                .on_hover_text(path.display().to_string());
        });
    });
}
fn terms(path: &Path) -> Result<String> {
    if path.extension().is_some_and(|x| x == "csv") {
        let mut csv = csv::Reader::from_path(path)?;
        ensure!(
            csv.headers()?.iter().eq(["term"]),
            tr(
                "Expected one CSV column named term",
                "CSV에는 term 열 하나가 필요합니다."
            )
        );
        Ok(csv
            .records()
            .map(|r| r.map(|row| row[0].to_string()))
            .collect::<std::result::Result<Vec<_>, _>>()?
            .join("\n"))
    } else {
        Ok(fs::read_to_string(path)?)
    }
}
fn write_terms(path: &Path, hints: &str) -> Result<()> {
    if path.extension().is_some_and(|x| x == "csv") {
        let mut w = csv::Writer::from_path(path)?;
        w.write_record(["term"])?;
        for line in hints.lines() {
            w.write_record([line])?;
        }
        w.flush()?;
    } else {
        fs::write(path, hints)?;
    }
    Ok(())
}

/// The transcript turn an enrollment started from.
struct Origin {
    id: Uuid,
    speaker: String,
    /// The enrollment turn's start frame.
    start: usize,
    /// Frames covered by the selected paragraph.
    span: (usize, usize),
}

/// Labels the speaker model assigns to an anonymous voice cluster.
fn anonymous(speaker: &str) -> bool {
    speaker
        .strip_prefix("Speaker ")
        .is_some_and(|n| n.parse::<usize>().is_ok())
}

/// Measured transcript row heights, so off-screen rows only reserve space.
#[derive(Default)]
struct Rows {
    key: Option<(Uuid, bool, u32, usize)>,
    heights: Vec<f32>,
}
impl Rows {
    fn show(
        &mut self,
        ui: &mut Ui,
        id: Uuid,
        editing: bool,
        n: usize,
        mut row: impl FnMut(&mut Ui, usize),
    ) {
        let width = ui.available_width();
        let key = (id, editing, width.round() as u32, n);
        if self.key != Some(key) {
            self.key = Some(key);
            self.heights.clear();
        }
        self.heights.resize(n, 0.);
        for (k, height) in self.heights.iter_mut().enumerate() {
            let size = egui::vec2(width, *height);
            if size.y > 0. && !ui.is_rect_visible(egui::Rect::from_min_size(ui.cursor().min, size))
            {
                ui.allocate_space(size);
                continue;
            }
            *height = ui.scope(|ui| row(ui, k)).response.rect.height();
        }
    }
}

type Ranges = Vec<(usize, usize)>;

/// Names every turn of the origin's speaker and returns the longest turns of that
/// person and of other speakers, for calibration. `sampled` leaves out the origin
/// turn when it is the profile's own enrollment sample.
/// An anonymous cluster is renamed throughout the recording; any other label
/// (a person's name or "Unknown") only within the selected paragraph, so
/// correcting one wrong name leaves that person's other turns alone.
fn claim(turns: &mut [Turn], o: &Origin, name: &str, sampled: bool) -> (Ranges, Ranges) {
    let cluster = anonymous(&o.speaker);
    let (mut known, mut unknown) = (vec![], vec![]);
    for t in turns {
        let selected =
            t.speaker == o.speaker && (cluster || (o.span.0 <= t.start && t.end <= o.span.1));
        if selected || t.speaker == name {
            if !(sampled && t.start == o.start) {
                known.push((t.start, t.end));
            }
            t.speaker = name.into();
        } else if t.speaker != "Unknown" && t.speaker != o.speaker {
            // The corrected label's remaining turns may be mislabeled too.
            unknown.push((t.start, t.end));
        }
    }
    for v in [&mut known, &mut unknown] {
        v.sort_by_key(|&(a, b)| std::cmp::Reverse(b - a));
        v.truncate(20);
    }
    (known, unknown)
}

pub struct Screen {
    pub settings: bool,
    hide_sidebar: bool,
    focus_search: bool,
    pub mark: String,
    pub voice: Option<Vec<f32>>,
    tab: SettingsTab,
    filter: LibraryFilter,
    query: String,
    days: i64,
    template: String,
    alias: String,
    name: String,
    consent: bool,
    edit: Option<Entry>,
    conflict: Option<(Uuid, Option<String>)>,
    sample: Entry,
    origin: Option<Origin>,
    rows: Rows,
}
impl Screen {
    pub fn new(s: &Settings) -> Self {
        let mut example = Entry::new(s);
        example.audio = "/Example/Audio.wav".into();
        example.topic = "Project: Roadmap\nQ&A".into();
        example.frames = RATE * 52;
        example.turns.push(Turn {
            start: RATE * 2,
            end: RATE * 6,
            text: "Welcome to the meeting.".into(),
            speaker: "Speaker 1".into(),
        });
        example.marks.push((RATE * 4, "Opening".into()));
        Self {
            settings: !s.setup,
            hide_sidebar: false,
            focus_search: false,
            mark: String::new(),
            voice: None,
            tab: SettingsTab::General,
            filter: LibraryFilter::All,
            query: String::new(),
            days: s.days,
            template: s.template.clone(),
            alias: String::new(),
            name: String::new(),
            consent: false,
            edit: None,
            conflict: None,
            sample: example,
            origin: None,
            rows: Rows::default(),
        }
    }

    fn open_settings(&mut self, tab: SettingsTab) {
        self.settings = true;
        self.tab = tab;
    }
}
impl App {
    pub(super) fn show_recordings(&mut self) {
        self.screen.settings = false;
        self.screen.filter = LibraryFilter::All;
        self.screen.query.clear();
    }

    fn select_first_recording(&mut self) {
        self.selected = self
            .screen
            .filter
            .recordings(&self.entries, &self.screen.query)
            .next()
            .map(|entry| entry.id);
    }

    fn import_file(&mut self) {
        if let Some(path) = audio().pick_file() {
            let result = Entry::import(&self.settings, path, None).and_then(|e| self.add(e));
            self.sweep_result(result);
        }
    }
    fn navigation(&mut self, ctx: &egui::Context) {
        let fill = if ctx.style().visuals.dark_mode {
            Color32::from_rgb(28, 29, 32)
        } else {
            Color32::from_rgb(235, 238, 243)
        };
        egui::SidePanel::left("navigation")
            .default_width(212.)
            .width_range(196.0..=300.0)
            .frame(egui::Frame::new().fill(fill).inner_margin(12))
            .show(ctx, |ui| {
                ui.spacing_mut().item_spacing.y = 3.;
                ui.horizontal(|ui| {
                    ui.add_space(4.);
                    ui.label(
                        RichText::new(icon::WAVEFORM)
                            .color(if ui.visuals().dark_mode {
                                Color32::LIGHT_BLUE
                            } else {
                                GREEN
                            })
                            .size(28.),
                    );
                    ui.label(RichText::new("Voice Scribe").strong().size(17.));
                });
                ui.add_space(15.);
                muted(ui, tr("   Library", "   보관함"));
                for filter in LibraryFilter::ALL {
                    let (symbol, name) = filter.label();
                    if nav(
                        ui,
                        !self.screen.settings && self.screen.filter == filter,
                        symbol,
                        name,
                    ) {
                        self.screen.settings = false;
                        self.screen.filter = filter;
                        self.select_first_recording();
                    }
                }
                ui.add_space(16.);
                muted(ui, tr("   Settings", "   설정"));
                for tab in SettingsTab::ALL {
                    let (symbol, name) = tab.label();
                    if nav(
                        ui,
                        self.screen.settings && self.screen.tab == tab,
                        symbol,
                        name,
                    ) {
                        self.screen.open_settings(tab);
                    }
                }
                ui.with_layout(egui::Layout::bottom_up(egui::Align::LEFT), |ui| {
                    muted(
                        ui,
                        format!("  {}  {}", icon::LOCK, tr("On this Mac", "이 Mac에 저장")),
                    );
                    ui.add_space(4.);
                    ui.separator();
                });
            });
    }
    fn toolbar(&mut self, ctx: &egui::Context) {
        egui::TopBottomPanel::top("top")
            .frame(
                egui::Frame::new()
                    .fill(ctx.style().visuals.panel_fill)
                    .inner_margin(egui::Margin::symmetric(18, 12)),
            )
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    if ui
                        .add(Button::new(RichText::new(icon::SIDEBAR).size(19.)).frame(false))
                        .on_hover_text(tr(
                            "Toggle sidebar (Control-Command-S)",
                            "사이드바 보기 또는 가리기 (⌃⌘S)",
                        ))
                        .clicked()
                    {
                        self.screen.hide_sidebar = !self.screen.hide_sidebar;
                    }
                    let title = if self.screen.settings {
                        self.screen.tab.label().1
                    } else {
                        self.screen.filter.label().1
                    };
                    ui.label(RichText::new(title).size(19.).strong());
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let active = self.active.is_some();
                        let label = if active {
                            tr("Stop", "중지")
                        } else {
                            tr("Record", "녹음")
                        };
                        let button = Button::new(
                            RichText::new(format!("{}  {label}", icon::RECORD))
                                .strong()
                                .color(Color32::WHITE),
                        )
                        .fill(RED)
                        .corner_radius(15);
                        if ui
                            .add_enabled(
                                !active || self.status.state == PlatformState::Recording,
                                button,
                            )
                            .on_hover_text("Option-Command-R")
                            .clicked()
                            && let Err(e) = self.toggle()
                        {
                            self.notice = e.to_string();
                        }
                        ui.add_enabled_ui(!active, |ui| {
                            egui::ComboBox::from_id_salt("input")
                                .selected_text(format!(
                                    "{}  {}",
                                    icon::MICROPHONE,
                                    match self.settings.input {
                                        Input::Microphone => tr("Microphone", "마이크"),
                                        Input::System => tr("System audio", "시스템 오디오"),
                                        Input::Both => tr("Microphone + system", "마이크 + 시스템"),
                                        Input::Import => tr("Audio", "오디오"),
                                    }
                                ))
                                .width(130.)
                                .show_ui(ui, |ui| {
                                    for (input, name) in [
                                        (Input::Microphone, tr("Microphone", "마이크")),
                                        (Input::System, tr("System audio", "시스템 오디오")),
                                        (Input::Both, tr("Microphone + system", "마이크 + 시스템")),
                                    ] {
                                        ui.selectable_value(&mut self.settings.input, input, name);
                                    }
                                });
                        });
                        ui.separator();
                        if ui
                            .button(format!(
                                "{}  {}",
                                icon::ARROW_SQUARE_IN,
                                tr("Import…", "가져오기…")
                            ))
                            .on_hover_text("Command-O")
                            .clicked()
                        {
                            self.import_file();
                        }
                    });
                });
                if let Some(i) = self.index(self.active)
                    && self.status.state == PlatformState::Recording
                {
                    ui.horizontal(|ui| {
                        ui.colored_label(
                            RED,
                            if self.paused {
                                tr("Paused", "일시 정지됨")
                            } else {
                                tr("Recording", "녹음 중")
                            },
                        );
                        ui.monospace(clock(self.entries[i].frames));
                        ui.add(
                            egui::ProgressBar::new(self.status.level.sqrt().min(1.))
                                .desired_width(80.)
                                .fill(GREEN),
                        );
                        if ui
                            .button(if self.paused {
                                tr("Resume", "계속")
                            } else {
                                tr("Pause", "일시 정지")
                            })
                            .clicked()
                        {
                            self.paused = !self.paused;
                            self.platform.dispatch(Command::SetPaused(self.paused));
                        }
                        if ui
                            .add(
                                TextEdit::singleline(&mut self.entries[i].topic)
                                    .desired_width(160.)
                                    .hint_text(tr("Topic", "주제")),
                            )
                            .changed()
                        {
                            self.persist(i);
                        }
                        ui.add(
                            TextEdit::singleline(&mut self.screen.mark)
                                .desired_width(130.)
                                .hint_text(tr("Bookmark note", "책갈피 메모")),
                        );
                        if ui
                            .button(tr("Bookmark", "책갈피"))
                            .on_hover_text("Option-Command-B")
                            .clicked()
                        {
                            self.mark();
                        }
                    });
                }
                if self.busy {
                    ui.horizontal(|ui| {
                        ui.spinner();
                        if let Some(bytes) = self.downloaded {
                            muted(
                                ui,
                                format!(
                                    "{}  {:.1} MB",
                                    tr("Downloading and verifying…", "다운로드 및 검증 중…"),
                                    bytes as f64 / 1e6
                                ),
                            );
                        } else {
                            muted(ui, tr("Working…", "처리 중…"));
                        }
                    });
                }
                if !self.notice.is_empty() {
                    ui.horizontal_wrapped(|ui| {
                        if ui.small_button(tr("Dismiss", "닫기")).clicked() {
                            self.notice.clear();
                        }
                        ui.label(crate::i18n::message(&self.notice));
                    });
                }
            });
    }
    fn list(&mut self, ctx: &egui::Context) {
        egui::SidePanel::left("recordings")
            .default_width(235.)
            .width_range(184.0..=310.0)
            .frame(
                egui::Frame::new()
                    .fill(ctx.style().visuals.panel_fill)
                    .inner_margin(12),
            )
            .show(ctx, |ui| {
                let field = ui.add(
                    TextEdit::singleline(&mut self.screen.query)
                        .desired_width(f32::INFINITY)
                        .hint_text(tr("Search transcripts", "전사 내용 검색"))
                        .margin(egui::Margin::symmetric(8, 6)),
                );
                if std::mem::take(&mut self.screen.focus_search) {
                    field.request_focus();
                }
                if field.changed() {
                    self.select_first_recording();
                }
                ui.separator();
                egui::ScrollArea::vertical().show(ui, |ui| {
                    for e in self
                        .screen
                        .filter
                        .recordings(&self.entries, &self.screen.query)
                    {
                        let selected = Some(e.id) == self.selected;
                        let title = display_title(e).replace('\n', " ");
                        if ui
                            .add_sized(
                                [ui.available_width(), 32.],
                                Button::selectable(selected, RichText::new(title).strong())
                                    .truncate(),
                            )
                            .clicked()
                        {
                            self.selected = Some(e.id);
                            self.screen.edit = None;
                        }
                        muted(
                            ui,
                            format!(
                                "{}   ·   {}",
                                e.start.format(tr("%b %d", "%m월 %d일")),
                                clock(e.frames)
                            ),
                        );
                        muted(
                            ui,
                            if self.paused && self.active == Some(e.id) {
                                tr("Paused", "일시 정지됨")
                            } else {
                                phase_label(e.phase)
                            },
                        );
                        ui.separator();
                    }
                });
            });
    }
    pub fn view(&mut self, ctx: &egui::Context) {
        let before = serde_json::to_vec(&self.settings).ok();
        if ctx.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, egui::Key::Comma)) {
            self.screen.open_settings(SettingsTab::General);
        }
        if ctx.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, egui::Key::O)) {
            self.import_file();
        }
        if ctx.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, egui::Key::F)) {
            self.screen.settings = false;
            self.screen.focus_search = true;
        }
        if ctx.input_mut(|i| {
            i.consume_key(
                egui::Modifiers::COMMAND | egui::Modifiers::CTRL,
                egui::Key::S,
            )
        }) {
            self.screen.hide_sidebar = !self.screen.hide_sidebar;
        }
        if !self.screen.hide_sidebar {
            self.navigation(ctx);
        }
        self.toolbar(ctx);
        if !self.screen.settings && (!self.entries.is_empty() || self.screen.focus_search) {
            self.list(ctx);
        }
        egui::CentralPanel::default()
            .frame(
                egui::Frame::new()
                    .fill(ctx.style().visuals.panel_fill)
                    .inner_margin(18),
            )
            .show(ctx, |ui| {
                egui::ScrollArea::vertical()
                    .id_salt((self.screen.settings, self.screen.tab, self.selected))
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        if self.screen.settings {
                            self.settings_view(ui);
                        } else if let Some(i) = self
                            .index(self.selected)
                            .filter(|i| self.entries[*i].trash == (self.screen.filter == LibraryFilter::Trash))
                        {
                            self.detail(ui, i);
                        } else {
                            ui.add_space(ui.available_height().min(630.) * 0.22);
                            ui.vertical_centered(|ui| {
                                ui.label(RichText::new(icon::WAVEFORM).size(70.).color(GREEN));
                                ui.label(RichText::new(tr("No recordings", "녹음이 없습니다")).size(23.).strong());
                                muted(ui, tr("Record from the menu bar or import a local audio file.", "메뉴 막대에서 녹음을 시작하거나 오디오 파일을 가져오세요."));
                                muted(
                                    ui,
                                    tr("Keep imports accessible for playback and re-transcription.", "다시 듣거나 전사하려면 원본 파일을 같은 위치에 보관하세요."),
                                );
                                if ui.add(primary(tr("Import audio…", "오디오 가져오기…"))).clicked() {
                                    self.import_file();
                                }
                                if ui.link(tr("Model and folder settings", "모델 및 폴더 설정")).clicked() {
                                    self.screen.open_settings(SettingsTab::General);
                                }
                            });
                        }
                    });
            });
        if let Some((id, hash)) = self.screen.conflict.clone()
            && let Some(i) = self.index(Some(id))
        {
            egui::Modal::new("conflict".into()).show(ctx, |ui| {
                ui.heading(if hash.is_some() {
                    tr(
                        "Note edited outside Voice Scribe",
                        "다른 앱에서 노트를 수정했습니다",
                    )
                } else {
                    tr("Note missing or moved", "노트가 이동했거나 삭제되었습니다")
                });
                ui.label(format!(
                    "{}{}{}",
                    tr("Save a new note in ", ""),
                    self.settings.export.display(),
                    tr("?", "에 새 노트를 저장할까요?")
                ));
                ui.horizontal(|ui| {
                    if ui
                        .add(primary(tr("Save as new", "새 노트로 저장")))
                        .clicked()
                    {
                        self.publish(i, Choice::Copy);
                        self.screen.conflict = None;
                    }
                    if let Some(hash) = hash
                        && ui.button(tr("Overwrite", "덮어쓰기")).clicked()
                    {
                        self.publish(i, Choice::Overwrite(hash));
                        self.screen.conflict = None;
                    }
                    if ui.button(tr("Cancel", "취소")).clicked() {
                        self.screen.conflict = None;
                    }
                });
            });
        }
        if before != serde_json::to_vec(&self.settings).ok() {
            self.configure();
        }
    }

    fn settings_view(&mut self, ui: &mut Ui) {
        match self.screen.tab {
            SettingsTab::General => {
                heading(ui, tr("Menu language", "메뉴 언어"));
                group(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.radio_value(&mut self.settings.ui_language, "ko".to_owned(), "한국어");
                        ui.radio_value(&mut self.settings.ui_language, "en".to_owned(), "English");
                    });
                });
                heading(ui, tr("Transcription model", "전사 모델"));
                muted(
                    ui,
                    tr(
                        "Models run on this Mac. Download one to turn recordings into notes.",
                        "이 Mac에서 녹음을 전사하려면 모델을 하나 내려받으세요.",
                    ),
                );
                group(ui, |ui| {
                    for (index, m) in Model::ALL.into_iter().enumerate() {
                        if index > 0 {
                            ui.separator();
                        }
                        let installed = m.path(&self.root).is_file();
                        ui.horizontal(|ui| {
                            ui.vertical(|ui| {
                                ui.spacing_mut().item_spacing.y = 3.;
                                ui.horizontal(|ui| {
                                    if installed {
                                        ui.radio_value(&mut self.settings.model, m, m.name());
                                    } else {
                                        ui.label(RichText::new(m.name()).strong());
                                    }
                                    if m == Model::Cohere {
                                        ui.label(
                                            RichText::new(tr("Recommended", "추천"))
                                                .size(12.)
                                                .color(if ui.visuals().dark_mode {
                                                    Color32::LIGHT_BLUE
                                                } else {
                                                    GREEN
                                                }),
                                        );
                                    }
                                });
                                muted(ui, m.info());
                            });
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    let label = format!(
                                        "{}  {}",
                                        icon::CLOUD_ARROW_DOWN,
                                        tr("Download", "다운로드")
                                    );
                                    let button = if installed {
                                        Button::new(tr("Remove", "삭제"))
                                    } else if m == Model::Cohere {
                                        primary(&label)
                                    } else {
                                        Button::new(&label)
                                    };
                                    if ui
                                        .add_enabled(
                                            !self.busy
                                                && self.processing.is_none()
                                                && !(installed && self.active.is_some()),
                                            button,
                                        )
                                        .clicked()
                                    {
                                        self.submit(if installed {
                                            Job::Remove(Some(m))
                                        } else {
                                            Job::Download(Some(m))
                                        });
                                    }
                                },
                            );
                        });
                    }
                });
                heading(ui, tr("Files", "파일"));
                group(ui, |ui| {
                    pick_dir(ui, tr("Recordings", "녹음"), &mut self.settings.recording);
                    ui.separator();
                    pick_dir(ui, "Markdown", &mut self.settings.export);
                    ui.separator();
                    ui.checkbox(
                        &mut self.settings.link,
                        tr(
                            "Include a local audio link in notes",
                            "노트에 로컬 오디오 링크 포함",
                        ),
                    );
                });
                muted(
                    ui,
                    tr(
                        "Selected folders may sync. Keep imported originals available for playback.",
                        "선택한 폴더가 동기화될 수 있습니다. 가져온 파일을 재생하려면 원본을 그대로 두세요.",
                    ),
                );
                heading(ui, tr("System", "시스템"));
                group(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(format!(
                            "{}   {}",
                            icon::MICROPHONE,
                            tr("Microphone access", "마이크 접근 권한")
                        ));
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui
                                .add_enabled(
                                    self.active.is_none(),
                                    Button::new(tr("Check permissions", "권한 확인")),
                                )
                                .clicked()
                            {
                                self.platform.dispatch(Command::RequestMicrophoneAccess);
                                self.settings.setup = true;
                            }
                        });
                    });
                    ui.separator();
                    ui.horizontal(|ui| {
                        if ui
                            .add_enabled(
                                self.active.is_none(),
                                egui::Checkbox::new(
                                    &mut self.status.login,
                                    tr("Launch at login", "로그인 시 실행"),
                                ),
                            )
                            .changed()
                        {
                            self.platform
                                .dispatch(Command::SetLaunchAtLogin(self.status.login));
                        }
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if self.status.updates {
                                if ui
                                    .button(tr("Check for updates", "업데이트 확인"))
                                    .clicked()
                                {
                                    self.platform.dispatch(Command::CheckForUpdates);
                                }
                            } else {
                                muted(
                                    ui,
                                    tr(
                                        "Local build · Updates disabled",
                                        "로컬 빌드 · 업데이트 꺼짐",
                                    ),
                                );
                            }
                        });
                    });
                });
                muted(
                    ui,
                    tr(
                        "macOS asks for system audio access the first time you record it.",
                        "시스템 소리를 처음 녹음할 때 macOS에서 접근 권한을 요청합니다.",
                    ),
                );
            }
            SettingsTab::Storage => {
                heading(ui, tr("Managed audio", "녹음 보관"));
                ui.label(format!(
                    "{:.1} MB {}",
                    self.entries.iter().map(Entry::usage).sum::<u64>() as f64 / 1e6,
                    tr("in use", "사용 중")
                ));
                muted(
                    ui,
                    tr(
                        "Age starts at first successful export. Pins protect audio. Favorites do not. Notes and transcripts remain.",
                        "보관 기간은 처음 내보낸 날부터 계산합니다. 고정한 녹음은 삭제하지 않습니다. 즐겨찾기만 해 둔 녹음은 삭제됩니다. 노트와 전사문은 남습니다.",
                    ),
                );
                ui.horizontal(|ui| {
                    for days in [0, 7, 30, 90] {
                        ui.radio_value(
                            &mut self.screen.days,
                            days,
                            if days == 0 {
                                tr("Forever", "계속 보관").to_string()
                            } else {
                                format!("{days}{}", tr(" days", "일"))
                            },
                        );
                    }
                });
                let now = chrono::Utc::now().timestamp();
                heading(ui, tr("Files to expire now", "지금 삭제할 파일"));
                let mut count = 0;
                for e in self
                    .entries
                    .iter()
                    .filter(|e| is_retention_candidate(e, self.screen.days, now, self.playing))
                {
                    ui.label(e.audio.display().to_string());
                    count += 1;
                }
                ui.label(format!("{count}{}", tr(" files", "개 파일")));
                if ui
                    .add(primary(if self.screen.days == 0 {
                        tr("Keep indefinitely", "계속 보관하기")
                    } else {
                        tr("Apply and delete listed audio", "적용하고 목록의 녹음 삭제")
                    }))
                    .clicked()
                {
                    self.settings.days = self.screen.days;
                    self.expire();
                }
            }
            SettingsTab::LanguageAndPlaces => self.context(ui),
            SettingsTab::Speakers => self.speakers(ui),
            SettingsTab::Markdown => {
                heading(ui, tr("Markdown template", "Markdown 서식"));
                muted(
                    ui,
                    tr(
                        "YAML is automatic. Use {{title}} {{date}} {{time}} {{duration}} {{location}} {{participants}} {{language}} {{model}} {{source}} {{audio}} {{tags}} {{bookmarks}} and {{transcript}}.",
                        "YAML은 자동으로 생성됩니다. 사용할 수 있는 변수는 {{title}} {{date}} {{time}} {{duration}} {{location}} {{participants}} {{language}} {{model}} {{source}} {{audio}} {{tags}} {{bookmarks}} {{transcript}}입니다.",
                    ),
                );
                ui.add(
                    TextEdit::multiline(&mut self.screen.template)
                        .desired_rows(8)
                        .desired_width(f32::INFINITY),
                );
                let demo = notes::render(
                    &self.screen.sample,
                    &self.screen.template,
                    self.settings.link,
                );
                ui.horizontal(|ui| {
                    if ui.button(tr("Restore default", "기본값 복원")).clicked() {
                        self.screen.template = notes::DEFAULT.into();
                    }
                    if ui
                        .add_enabled(demo.is_ok(), primary(tr("Activate", "적용")))
                        .clicked()
                    {
                        self.settings.template = self.screen.template.clone();
                    }
                });
                heading(ui, tr("Preview", "미리보기"));
                ui.monospace(
                    demo.unwrap_or_else(|e| crate::i18n::message(&e.to_string()).to_owned()),
                );
            }
        }
    }
    fn speaker_model(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            ui.label(tr("WeSpeaker · speaker labels", "WeSpeaker · 화자 구분"));
            muted(ui, "27 MB · Apache-2.0");
            let installed = self.root.join("speaker.onnx").exists();
            if ui
                .add_enabled(
                    !self.busy && self.processing.is_none(),
                    Button::new(if installed {
                        tr("Remove", "삭제")
                    } else {
                        tr("Download", "다운로드")
                    }),
                )
                .clicked()
            {
                self.submit(if installed {
                    Job::Remove(None)
                } else {
                    Job::Download(None)
                });
            }
        });
    }
    fn context(&mut self, ui: &mut Ui) {
        heading(ui, tr("Language", "전사 언어"));
        ui.horizontal_wrapped(|ui| {
            for (key, label) in [
                ("ko", tr("Korean / English", "한국어 / 영어")),
                ("auto", tr("Auto", "자동 감지")),
                ("en", tr("English", "영어")),
                ("ja", tr("Japanese", "일본어")),
                ("zh", tr("Chinese", "중국어")),
            ] {
                ui.radio_value(&mut self.settings.language, key.to_owned(), label);
            }
        });
        heading(ui, tr("Vocabulary", "용어 목록"));
        muted(
            ui,
            tr(
                "Whisper uses the first 500 characters as hints. Cohere Transcribe 2 does not support hints. Text is never replaced automatically.",
                "Whisper는 처음 500자를 전사에 참고합니다. Cohere Transcribe 2는 이 기능을 지원하지 않습니다. 전사문 속 단어를 자동으로 바꾸지는 않습니다.",
            ),
        );
        ui.add(
            TextEdit::multiline(&mut self.settings.hints)
                .desired_rows(4)
                .desired_width(f32::INFINITY)
                .hint_text(tr("One term per line", "한 줄에 한 용어씩 입력하세요")),
        );
        ui.horizontal(|ui| {
            if ui
                .button(tr("Import TXT or CSV", "TXT 또는 CSV 가져오기"))
                .clicked()
                && let Some(path) = FileDialog::new()
                    .add_filter(tr("Terms", "용어"), &["csv", "txt"])
                    .pick_file()
            {
                match terms(&path) {
                    Ok(text) => self.settings.hints = text,
                    Err(e) => self.notice = e.to_string(),
                }
            }
            for ext in ["csv", "txt"] {
                if ui
                    .button(format!(
                        "{} {}",
                        ext.to_uppercase(),
                        tr("export", "내보내기")
                    ))
                    .clicked()
                    && let Some(path) = FileDialog::new()
                        .set_file_name(format!("terms.{ext}"))
                        .save_file()
                {
                    self.sweep_result(write_terms(&path, &self.settings.hints));
                }
            }
        });
        heading(ui, tr("Places", "장소"));
        ui.checkbox(
            &mut self.settings.locate,
            tr(
                "Request location once at recording start",
                "녹음을 시작할 때 한 번만 위치 요청",
            ),
        );
        muted(
            ui,
            tr(
                "Save aliases during a recording. Coordinates stay in the private library.",
                "녹음 중에 장소 별칭을 저장할 수 있습니다. 좌표는 로컬 보관함에만 저장합니다.",
            ),
        );
        if self.active.is_some()
            && let (Some(lat), Some(lon)) = (self.status.location.lat, self.status.location.lon)
        {
            ui.horizontal(|ui| {
                ui.text_edit_singleline(&mut self.screen.alias);
                if ui.button(tr("Save alias", "별칭 저장")).clicked()
                    && !self.screen.alias.trim().is_empty()
                {
                    self.settings.places.push(Place {
                        name: std::mem::take(&mut self.screen.alias),
                        lat,
                        lon,
                    });
                }
            });
        }
        self.settings.places.retain_mut(|p| {
            ui.horizontal(|ui| {
                ui.text_edit_singleline(&mut p.name);
                !ui.button(tr("Delete", "삭제")).clicked()
            })
            .inner
        });
    }
    fn speakers(&mut self, ui: &mut Ui) {
        heading(
            ui,
            tr("Consented speaker profiles", "등록에 동의한 화자의 프로필"),
        );
        self.speaker_model(ui);
        muted(
            ui,
            tr(
                "Enroll from a voice sample or a transcript turn. Names remain off until calibrated. Removing a profile leaves historical notes unchanged.",
                "음성 파일이나 전사문의 발화 구간으로 화자를 등록하세요. 보정을 마쳐야 이름을 표시합니다. 프로필을 삭제해도 기존 노트는 바뀌지 않습니다.",
            ),
        );
        let mut saved = None;
        let mut existing = None;
        ui.add_enabled_ui(
            !self.busy && self.root.join("speaker.onnx").exists(),
            |ui| {
                if ui
                    .button(tr("Choose a dedicated sample…", "등록용 음성 파일 선택…"))
                    .clicked()
                    && let Some(path) = audio().pick_file()
                {
                    self.screen.voice = None;
                    self.screen.origin = None;
                    self.screen.consent = false;
                    self.submit(Job::Voice(path, None));
                }
                if self.screen.voice.is_some() {
                    if let Some(o) = &self.screen.origin {
                        muted(
                            ui,
                            format!(
                                "{} {} · {}",
                                tr("Selected turn", "선택한 발화"),
                                clock(o.start),
                                o.speaker
                            ),
                        );
                        if !self.settings.profiles.is_empty() {
                            ui.horizontal_wrapped(|ui| {
                                muted(ui, tr("Existing speaker:", "기존 화자로 지정:"));
                                for (k, p) in self.settings.profiles.iter().enumerate() {
                                    if ui.button(&p.name).clicked() {
                                        existing = Some(k);
                                    }
                                }
                            });
                            muted(ui, tr("Or save as a new speaker:", "또는 새 화자로 등록:"));
                        }
                    }
                    ui.add(
                        TextEdit::singleline(&mut self.screen.name)
                            .hint_text(tr("Speaker name", "화자 이름")),
                    );
                    ui.checkbox(
                        &mut self.screen.consent,
                        tr(
                            "The speaker consents to local voice recognition.",
                            "화자가 이 Mac에서의 음성 식별에 동의했습니다.",
                        ),
                    );
                    ui.horizontal(|ui| {
                        if ui
                            .add_enabled(
                                self.screen.consent && !self.screen.name.trim().is_empty(),
                                primary(tr("Save profile", "프로필 저장")),
                            )
                            .clicked()
                        {
                            saved = Profile::enroll(
                                &self.screen.name,
                                self.screen.voice.take().unwrap(),
                                self.screen.consent,
                            )
                            .ok();
                            self.screen.name.clear();
                            self.screen.consent = false;
                        }
                        if ui.button(tr("Cancel", "취소")).clicked() {
                            self.screen.voice = None;
                            self.screen.origin = None;
                            self.screen.name.clear();
                            self.screen.consent = false;
                        }
                    });
                }
            },
        );
        if let Some(p) = saved {
            self.enroll(p);
        } else if let Some(k) = existing {
            self.screen.voice = None;
            self.screen.name.clear();
            self.screen.consent = false;
            self.attach(k, false);
        }
        ui.separator();
        muted(
            ui,
            tr(
                "Calibrate with separate consented speech from this speaker, then unrelated and similar voices.",
                "보정에는 동의를 받은 음성만 사용하세요. 먼저 이 화자의 다른 녹음을 선택한 뒤, 목소리가 다르거나 비슷한 다른 화자의 녹음을 선택하세요.",
            ),
        );
        let mut remove = None;
        for i in 0..self.settings.profiles.len() {
            ui.horizontal(|ui| {
                let p = &mut self.settings.profiles[i];
                ui.text_edit_singleline(&mut p.name);
                muted(
                    ui,
                    if p.threshold.is_some() {
                        tr("Enabled", "사용 중")
                    } else {
                        tr("Off", "꺼짐")
                    },
                );
                if ui
                    .add_enabled(!self.busy, Button::new(tr("Calibrate…", "보정…")))
                    .clicked()
                    && let Some(known) = audio()
                        .set_title(tr(
                            "Separate known voice samples",
                            "등록한 화자의 다른 녹음 선택",
                        ))
                        .pick_files()
                    && let Some(unknown) = audio()
                        .set_title(tr(
                            "Other consenting speakers",
                            "동의한 다른 화자의 녹음 선택",
                        ))
                        .pick_files()
                {
                    self.submit(Job::Calibrate(i, known, unknown));
                }
                if ui
                    .add_enabled(
                        !self.busy && self.processing.is_none(),
                        Button::new(tr("Delete", "삭제")),
                    )
                    .clicked()
                {
                    remove = Some(i);
                }
            });
        }
        if let Some(i) = remove {
            self.settings.profiles.remove(i);
        }
    }

    /// Saves a consented profile. When it came from a transcript turn, names that
    /// turn's speaker throughout the recording and calibrates from its other turns.
    fn enroll(&mut self, p: Profile) {
        self.settings.profiles.push(p);
        self.configure();
        self.attach(self.settings.profiles.len() - 1, true);
    }

    /// Names the origin turn's speaker after a profile throughout its recording
    /// and recalibrates that profile from the recording's turns.
    fn attach(&mut self, profile: usize, sampled: bool) {
        let name = self.settings.profiles[profile].name.clone();
        let Some(o) = self.screen.origin.take() else {
            return;
        };
        let Some(i) = self.index(Some(o.id)).filter(|i| {
            entry_actions(&self.entries[*i], self.processing) == EntryActions::Available
        }) else {
            return;
        };
        let e = &mut self.entries[i];
        let (known, unknown) = claim(&mut e.turns, &o, &name, sampled);
        let (path, available) = (e.audio.clone(), e.available());
        e.phase = Phase::Exporting;
        self.persist(i);
        self.publish(i, Choice::Auto);
        if available {
            self.submit(Job::Learn(profile, path, known, unknown));
        }
    }

    fn detail(&mut self, ui: &mut Ui, i: usize) {
        if self
            .screen
            .edit
            .as_ref()
            .is_some_and(|e| e.id == self.entries[i].id)
        {
            let edit = self.screen.edit.as_mut().unwrap();
            let mut save = false;
            let mut cancel = false;
            ui.horizontal(|ui| {
                save = ui
                    .add(primary(tr("Save and refresh note", "저장하고 노트 갱신")))
                    .clicked();
                cancel = ui.button(tr("Cancel", "취소")).clicked();
            });
            ui.add(TextEdit::singleline(&mut edit.topic).hint_text(tr("Topic", "주제")));
            ui.add(TextEdit::singleline(&mut edit.tags).hint_text(tr("Tags", "태그")));
            ui.horizontal(|ui| {
                ui.add(TextEdit::singleline(&mut edit.place).hint_text(tr("Place", "장소")));
                for p in &self.settings.places {
                    if ui.button(&p.name).clicked() {
                        edit.place = p.name.clone();
                    }
                }
            });
            let mut rename = None;
            let mut rows = std::mem::take(&mut self.screen.rows);
            rows.show(ui, edit.id, true, edit.turns.len(), |ui, k| {
                let t = &mut edit.turns[k];
                ui.horizontal(|ui| {
                    muted(ui, clock(t.start));
                    ui.text_edit_singleline(&mut t.speaker);
                    if ui
                        .button(tr("Rename all turns", "이 화자의 이름 일괄 변경"))
                        .clicked()
                    {
                        rename = Some((k, t.speaker.clone()));
                    }
                });
                ui.add(
                    TextEdit::multiline(&mut t.text)
                        .desired_rows(2)
                        .desired_width(f32::INFINITY),
                );
            });
            self.screen.rows = rows;
            if let Some((k, name)) = rename {
                let old = &self.entries[i].turns[k].speaker;
                for (a, b) in edit.turns.iter_mut().zip(&self.entries[i].turns) {
                    if &b.speaker == old {
                        a.speaker = name.clone();
                    }
                }
            }
            if save {
                let mut e = self.screen.edit.take().unwrap();
                e.phase = Phase::Exporting;
                self.entries[i] = e;
                self.persist(i);
                self.publish(i, Choice::Auto);
            } else if cancel {
                self.screen.edit = None;
            }
            return;
        }
        let e = &mut self.entries[i];
        ui.label(RichText::new(display_title(e)).strong().size(24.));
        muted(
            ui,
            format!(
                "{}  ·  {}  ·  {}  ·  {}",
                format_args!(
                    "{}{}",
                    if e.known_date {
                        ""
                    } else {
                        tr("Imported ", "가져온 시각 ")
                    },
                    e.start.format("%Y-%m-%d %H:%M %:z")
                ),
                match e.source {
                    Input::Microphone => tr("Microphone", "마이크"),
                    Input::System => tr("System audio", "시스템 오디오"),
                    Input::Both => tr("Microphone + system", "마이크 + 시스템 오디오"),
                    Input::Import => tr("Imported file", "가져온 파일"),
                },
                clock(e.frames),
                e.model.name()
            ),
        );
        if !e.error.is_empty() {
            ui.colored_label(RED, crate::i18n::message(&e.error));
        }
        let status = e.retention(self.settings.days, chrono::Utc::now().timestamp());
        if !e.expired && !e.trash && matches!(status, Retention::Excluded | Retention::Pending) {
            muted(ui, retention_label(status, false));
        }
        if e.phase == Phase::Recording {
            if ui
                .add(
                    TextEdit::singleline(&mut e.place)
                        .hint_text(tr("Location (optional)", "장소 (선택)")),
                )
                .changed()
            {
                self.persist(i);
            }
            return;
        }
        match entry_actions(e, self.processing) {
            EntryActions::RestoreOnly => {
                if ui.button(tr("Restore", "복원")).clicked() {
                    e.trash = false;
                    self.persist(i);
                }
                return;
            }
            EntryActions::Available => {}
            EntryActions::Waiting => {
                ui.spinner();
                ui.label(format!(
                    "{} · {} {}",
                    phase_label(e.phase),
                    clock(e.progress),
                    tr("processed", "처리 완료")
                ));
                return;
            }
        }
        let available = e.available();
        if available && matches!(status, Retention::From(_) | Retention::Due) {
            muted(ui, retention_label(status, self.playing == Some(e.id)));
        }
        let mut changed = false;
        let mut play = None;
        let mut enroll = None;
        let mut export = None;
        if !available {
            muted(
                ui,
                if e.expired {
                    tr(
                        "Managed audio expired",
                        "녹음 파일 보관 기간이 만료되었습니다.",
                    )
                } else {
                    tr(
                        "Audio unavailable. Check the original or recover below.",
                        "오디오를 열 수 없습니다. 원본을 확인하거나 아래에서 복구하세요.",
                    )
                },
            );
        }
        ui.horizontal_wrapped(|ui| {
            if ui
                .add_enabled(
                    available,
                    primary(if self.playing == Some(e.id) {
                        tr("Stop", "정지")
                    } else {
                        tr("Play", "재생")
                    }),
                )
                .clicked()
            {
                play = Some(0);
            }
            if ui
                .add_enabled(!e.turns.is_empty(), Button::new(tr("Edit", "편집")))
                .clicked()
            {
                self.screen.edit = Some(e.clone());
            }
            changed |= ui
                .checkbox(&mut e.favorite, tr("Favorite", "즐겨찾기"))
                .changed();
            if e.source != Input::Import {
                changed |= ui
                    .checkbox(&mut e.pin, tr("Pin audio", "녹음 파일 영구 보관"))
                    .changed();
            }
            if ui.button(tr("Trash", "휴지통으로 이동")).clicked() {
                e.trash = true;
                changed = true;
            }
        });
        if e.phase == Phase::Conflict
            && ui
                .add(primary(tr(
                    "Review external changes…",
                    "외부 변경 사항 검토…",
                )))
                .clicked()
        {
            let hash = e
                .receipt
                .as_ref()
                .and_then(|r| notes::external(&r.path).ok().flatten());
            self.screen.conflict = Some((e.id, hash));
        }
        if (e.phase == Phase::Failed || e.phase == Phase::Interrupted)
            && ui
                .button(if e.phase == Phase::Interrupted {
                    tr("Recover recording", "녹음 복구")
                } else {
                    tr("Retry", "다시 시도")
                })
                .clicked()
        {
            if !e.turns.is_empty() && e.pending.is_none() {
                export = Some(Choice::Auto);
            } else {
                e.retry(
                    e.pending
                        .filter(|m| m.path(&self.root).exists())
                        .unwrap_or(self.settings.model),
                );
                changed = true;
            }
        }
        ui.horizontal_wrapped(|ui| {
            if let Some(receipt) = &e.receipt
                && ui
                    .button(tr("Open in Obsidian", "Obsidian에서 열기"))
                    .clicked()
            {
                let mut url = url::Url::parse("obsidian://open").unwrap();
                url.query_pairs_mut()
                    .append_pair("path", &receipt.path.to_string_lossy());
                let _ = std::process::Command::new("open").arg(url.as_str()).spawn();
            }
            if !e.turns.is_empty() && ui.button(tr("Save new note", "새 노트로 저장")).clicked()
            {
                export = Some(Choice::Copy);
            }
            if available {
                ui.menu_button(tr("Transcribe again", "다시 전사"), |ui| {
                    for m in Model::ALL {
                        if ui
                            .add_enabled(m.path(&self.root).exists(), Button::new(m.name()))
                            .clicked()
                        {
                            e.retry(m);
                            changed = true;
                            ui.close();
                        }
                    }
                });
            }
        });
        if !e.place.is_empty() {
            ui.label(&e.place);
        }
        for (at, text) in &e.marks {
            if ui
                .button(format!(
                    "{}  {}   {text}",
                    tr("Bookmark", "책갈피"),
                    clock(*at)
                ))
                .clicked()
            {
                play = Some(*at);
            }
        }
        ui.separator();
        let can_enroll = available && !self.busy && self.root.join("speaker.onnx").is_file();
        let groups = paragraphs(&e.turns);
        let mut rows = std::mem::take(&mut self.screen.rows);
        rows.show(ui, e.id, false, groups.len(), |ui, g| {
            let group = &e.turns[groups[g].clone()];
            let t = &group[0];
            ui.horizontal(|ui| {
                if ui
                    .add_enabled(available, Button::new(clock(t.start)).small())
                    .clicked()
                {
                    play = Some(t.start);
                }
                ui.label(RichText::new(&t.speaker).strong().color(GREEN));
                if ui
                    .add_enabled(can_enroll, Button::new(tr("Enroll…", "화자 등록…")).small())
                    .clicked()
                {
                    // The longest turn gives the steadiest voice sample.
                    let longest = (0..group.len())
                        .max_by_key(|&k| group[k].end - group[k].start)
                        .unwrap();
                    let span = (t.start, group[group.len() - 1].end);
                    enroll = Some((groups[g].start + longest, span));
                }
            });
            let text: Vec<_> = group.iter().map(|t| t.text.trim()).collect();
            ui.label(text.join(" "));
            ui.add_space(4.);
        });
        self.screen.rows = rows;
        if let Some(at) = play
            && available
        {
            if at == 0 && self.playing == Some(e.id) {
                self.platform.dispatch(Command::StopPlayback);
                self.playing = None;
            } else {
                self.platform.dispatch(Command::Play {
                    path: &e.audio,
                    start_frame: at,
                });
                self.playing = Some(e.id);
            }
        }
        if let Some((k, span)) = enroll {
            let t = &e.turns[k];
            let range = (t.start, t.end);
            self.screen.origin = Some(Origin {
                id: e.id,
                speaker: t.speaker.clone(),
                start: t.start,
                span,
            });
            let path = e.audio.clone();
            self.screen.open_settings(SettingsTab::Speakers);
            self.screen.consent = false;
            self.screen.voice = None;
            self.submit(Job::Voice(path, Some(range)));
        }
        if changed {
            self.persist(i);
        }
        if let Some(choice) = export {
            self.publish(i, choice);
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn library_filter_preserves_match_order_and_first_selection() {
        let settings = Settings::new(Path::new("fixture"));
        let entries = [
            ("Needle regular", "", false, false),
            ("Favorite", "needle in transcript", true, false),
            ("Second favorite", "", true, false),
            ("Needle trashed", "", true, true),
        ]
        .map(|(topic, transcript, favorite, trash)| {
            let mut entry = Entry::new(&settings);
            entry.topic = topic.into();
            entry.favorite = favorite;
            entry.trash = trash;
            entry.turns.push(Turn {
                start: 0,
                end: RATE,
                text: transcript.into(),
                speaker: String::new(),
            });
            entry
        });
        for (filter, query, expected) in [
            (
                LibraryFilter::All,
                "",
                &["Needle regular", "Favorite", "Second favorite"][..],
            ),
            (
                LibraryFilter::All,
                "NEEDLE",
                &["Needle regular", "Favorite"],
            ),
            (
                LibraryFilter::Favorites,
                "",
                &["Favorite", "Second favorite"],
            ),
            (LibraryFilter::Favorites, "NEEDLE", &["Favorite"]),
            (LibraryFilter::Trash, "NEEDLE", &["Needle trashed"]),
            (LibraryFilter::Trash, "missing", &[]),
        ] {
            let titles: Vec<_> = filter
                .recordings(&entries, query)
                .map(|entry| entry.topic.as_str())
                .collect();
            assert_eq!(titles, expected, "{filter:?}, query {query:?}");
        }
    }

    #[test]
    fn trash_allows_only_restore_even_for_previously_queued_entries() -> Result<()> {
        let root = tempfile::tempdir()?;
        let (settings, _) = load(root.path())?;
        let mut e = Entry::new(&settings);
        e.trash = true;
        for phase in [Phase::Queued, Phase::Interrupted, Phase::Complete] {
            e.phase = phase;
            e.save(root.path())?;
            let mut reopened = load(root.path())?.1.remove(0);
            assert_eq!(entry_actions(&reopened, None), EntryActions::RestoreOnly);
            reopened.trash = false;
            assert_eq!(
                entry_actions(&reopened, None),
                if phase == Phase::Queued {
                    EntryActions::Waiting
                } else {
                    EntryActions::Available
                }
            );
        }
        Ok(())
    }

    #[test]
    fn recovery_waits_for_the_same_recordings_live_chunk() -> Result<()> {
        let root = tempfile::tempdir()?;
        let (settings, _) = load(root.path())?;
        let mut e = Entry::new(&settings);
        e.phase = Phase::Interrupted;
        assert_eq!(entry_actions(&e, Some(e.id)), EntryActions::Waiting);
        assert_eq!(
            entry_actions(&e, Some(Uuid::new_v4())),
            EntryActions::Available
        );
        assert_eq!(entry_actions(&e, None), EntryActions::Available);
        Ok(())
    }

    #[test]
    fn enrolling_from_a_turn_names_that_speaker_and_collects_calibration_turns() {
        let turn = |start: usize, len: usize, speaker: &str| Turn {
            start,
            end: start + len,
            text: String::new(),
            speaker: speaker.into(),
        };
        let mut turns = vec![
            turn(0, 2, "Speaker 1"),
            turn(10, 5, "Speaker 2"),
            turn(20, 1, "Speaker 1"),
            turn(30, 3, "Speaker 1"),
            turn(40, 4, "Unknown"),
        ];
        let origin = Origin {
            id: Uuid::new_v4(),
            speaker: "Speaker 1".into(),
            start: 0,
            span: (0, 2),
        };
        let (known, unknown) = claim(&mut turns.clone(), &origin, "Kim", true);
        assert_eq!(known, [(30, 33), (20, 21)]);
        assert_eq!(unknown, [(10, 15)]);

        // An existing profile keeps the origin turn and turns already named for it.
        turns[1].speaker = "Kim".into();
        let (known, unknown) = claim(&mut turns, &origin, "Kim", false);
        let speakers: Vec<_> = turns.iter().map(|t| t.speaker.as_str()).collect();
        assert_eq!(speakers, ["Kim", "Kim", "Kim", "Kim", "Unknown"]);
        assert_eq!(known, [(10, 15), (30, 33), (0, 2), (20, 21)]);
        assert!(unknown.is_empty());

        // Correcting a named paragraph renames only that paragraph, and the old
        // name's other turns are not trusted as other speakers.
        turns[3].speaker = "Lee".into();
        turns[1].speaker = "Park".into();
        let correction = Origin {
            speaker: "Kim".into(),
            ..origin
        };
        let (known, unknown) = claim(&mut turns, &correction, "Lee", false);
        let speakers: Vec<_> = turns.iter().map(|t| t.speaker.as_str()).collect();
        assert_eq!(speakers, ["Lee", "Park", "Kim", "Lee", "Unknown"]);
        assert_eq!(known, [(30, 33), (0, 2)]);
        assert_eq!(unknown, [(10, 15)]);
    }

    #[test]
    fn vocabulary_roundtrip() -> Result<()> {
        let root = tempfile::tempdir()?;
        for ext in ["txt", "csv"] {
            let path = root.path().join(format!("terms.{ext}"));
            let text = "한국어\nSwift, \"Cohere\"";
            write_terms(&path, text)?;
            assert_eq!(terms(&path)?, text);
        }
        Ok(())
    }
}
