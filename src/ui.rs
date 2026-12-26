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

#[derive(Clone, Copy, Debug, Hash, PartialEq, Eq)]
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
fn is_csv(path: &Path) -> bool {
    path.extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| ext.eq_ignore_ascii_case("csv"))
}
fn terms(path: &Path) -> Result<String> {
    if is_csv(path) {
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
    if is_csv(path) {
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

/// The transcript paragraph an enrollment started from.
struct Origin {
    id: Uuid,
    selection: Selection,
}

/// The speaker being enrolled. A voice sample arrives first, then a name with consent.
#[derive(Default)]
pub struct Enrollment {
    origin: Option<Origin>,
    voice: Option<Vec<f32>>,
    name: String,
    consent: bool,
}
impl Enrollment {
    /// Waits for a new voice sample. A typed name stays, but consent never carries over
    /// to another voice.
    fn start(&mut self, origin: Option<Origin>) {
        self.origin = origin;
        self.voice = None;
        self.consent = false;
    }
    pub fn sampled(&mut self, voice: Vec<f32>) {
        self.voice = Some(voice);
    }
    /// The sample is still valid, but a speaker label can now refer to someone else.
    pub(super) fn detach(&mut self, id: Uuid) {
        self.origin.take_if(|o| o.id == id);
    }
    fn can_save(&self) -> bool {
        self.voice.is_some() && self.consent && !self.name.trim().is_empty()
    }
    /// Ends the draft as a new profile, with the paragraph it came from.
    fn save(&mut self) -> Option<(Profile, Option<Origin>)> {
        let draft = std::mem::take(self);
        let profile = Profile::enroll(&draft.name, draft.voice?, draft.consent).ok()?;
        Some((profile, draft.origin))
    }
    /// Ends the draft without a new profile and returns the paragraph it came from.
    fn close(&mut self) -> Option<Origin> {
        std::mem::take(self).origin
    }
}

/// The name of a saved profile while its field has focus.
struct Rename {
    field: egui::Id,
    before: String,
    text: String,
}
/// Edits the name of a saved profile. The field may be empty while typing, but the profile
/// then gets back the name it had, so leaving at any moment never stores a blank name.
fn profile_name(ui: &mut Ui, field: egui::Id, draft: &mut Option<Rename>, name: &mut String) {
    let focused = ui.memory(|m| m.has_focus(field));
    let current = draft.take_if(|d| d.field == field).filter(|_| focused);
    let mut text = current.as_ref().map_or(&*name, |d| &d.text).clone();
    let changed = ui.add(TextEdit::singleline(&mut text).id(field)).changed();
    if !changed {
        if current.is_some() {
            *draft = current;
        }
        return;
    }
    let before = current.map_or_else(|| name.clone(), |d| d.before);
    *name = if text.trim().is_empty() {
        before.clone()
    } else {
        text.clone()
    };
    *draft = Some(Rename {
        field,
        before,
        text,
    });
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

pub struct Screen {
    pub settings: bool,
    hide_sidebar: bool,
    focus_search: bool,
    pub mark: String,
    pub enrollment: Enrollment,
    rename: Option<Rename>,
    tab: SettingsTab,
    filter: LibraryFilter,
    query: String,
    days: i64,
    template: String,
    alias: String,
    edit: Option<(Entry, Entry)>,
    conflict: Option<(Uuid, Option<String>)>,
    sample: Entry,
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
            profile: None,
        });
        example.marks.push((RATE * 4, "Opening".into()));
        Self {
            settings: !s.setup,
            hide_sidebar: false,
            focus_search: false,
            mark: String::new(),
            enrollment: Enrollment::default(),
            rename: None,
            tab: SettingsTab::General,
            filter: LibraryFilter::All,
            query: String::new(),
            days: s.days,
            template: s.template.clone(),
            alias: String::new(),
            edit: None,
            conflict: None,
            sample: example,
            rows: Rows::default(),
        }
    }

    fn keep_edit_for(&mut self, id: Uuid) {
        if self.edit.as_ref().is_some_and(|(entry, _)| entry.id != id) {
            self.edit = None;
        }
    }

    fn save_edit(&mut self, entry: &mut Entry) {
        let (original, edited) = self.edit.take().unwrap();
        self.enrollment.origin.take_if(|origin| {
            origin.id == entry.id
                && original.turns.iter().zip(&edited.turns).any(|(old, new)| {
                    old.speaker != new.speaker
                        && (origin.selection.includes(old) || origin.selection.includes(new))
                })
        });
        entry.apply_edit(&original, edited);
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
            let result = Entry::import(&self.settings, path).and_then(|e| self.add(e));
            self.sweep_result(result);
        }
    }
    fn navigation(&mut self, ui: &mut Ui) {
        let fill = if ui.visuals().dark_mode {
            Color32::from_rgb(28, 29, 32)
        } else {
            Color32::from_rgb(235, 238, 243)
        };
        egui::Panel::left("navigation")
            .default_size(212.)
            .size_range(196.0..=300.0)
            .frame(egui::Frame::new().fill(fill).inner_margin(12))
            .show(ui, |ui| {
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
    fn toolbar(&mut self, ui: &mut Ui) {
        egui::Panel::top("top")
            .frame(
                egui::Frame::new()
                    .fill(ui.visuals().panel_fill)
                    .inner_margin(egui::Margin::symmetric(18, 12)),
            )
            .show(ui, |ui| {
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
                                .id(egui::Id::unique(("bookmark", self.entries[i].id)))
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
    fn list(&mut self, ui: &mut Ui) {
        egui::Panel::left("recordings")
            .default_size(235.)
            .size_range(184.0..=310.0)
            .frame(
                egui::Frame::new()
                    .fill(ui.visuals().panel_fill)
                    .inner_margin(12),
            )
            .show(ui, |ui| {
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
                    let mut clicked = None;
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
                            clicked = Some(e.id);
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
                    if let Some(id) = clicked {
                        self.selected = Some(id);
                        self.screen.keep_edit_for(id);
                    }
                });
            });
    }
    pub fn view(&mut self, ui: &mut Ui) {
        let ctx = &ui.ctx().clone();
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
            self.navigation(ui);
        }
        self.toolbar(ui);
        if !self.screen.settings && (!self.entries.is_empty() || self.screen.focus_search) {
            self.list(ui);
        }
        egui::CentralPanel::default()
            .frame(
                egui::Frame::new()
                    .fill(ui.visuals().panel_fill)
                    .inner_margin(18),
            )
            .show(ui, |ui| {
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
            egui::Modal::new(egui::Id::unique("conflict")).show(ctx, |ui| {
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
            let installed = speaker::path(&self.root).exists();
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
        ui.add_enabled_ui(!self.busy && speaker::path(&self.root).exists(), |ui| {
            if ui
                .button(tr("Choose a dedicated sample…", "등록용 음성 파일 선택…"))
                .clicked()
                && let Some(path) = audio().pick_file()
            {
                self.screen.enrollment.start(None);
                self.submit(Job::Voice(path, None));
            }
            if self.screen.enrollment.voice.is_some() {
                if let Some(o) = &self.screen.enrollment.origin {
                    muted(
                        ui,
                        format!(
                            "{} {} · {}",
                            tr("Selected turn", "선택한 발화"),
                            clock(o.selection.sample().0),
                            o.selection.speaker()
                        ),
                    );
                    if self.settings.profiles.iter().any(Profile::is_named) {
                        ui.horizontal_wrapped(|ui| {
                            muted(ui, tr("Existing speaker:", "기존 화자로 지정:"));
                            let names = Profile::display_names(&self.settings.profiles);
                            for (k, name) in names.iter().enumerate() {
                                // Earlier versions could store a profile without a name.
                                if !self.settings.profiles[k].is_named() {
                                    continue;
                                }
                                if ui.button(name).clicked() {
                                    existing = Some(k);
                                }
                            }
                        });
                        muted(ui, tr("Or save as a new speaker:", "또는 새 화자로 등록:"));
                    }
                }
                ui.add(
                    TextEdit::singleline(&mut self.screen.enrollment.name)
                        .hint_text(tr("Speaker name", "화자 이름")),
                );
                ui.checkbox(
                    &mut self.screen.enrollment.consent,
                    tr(
                        "The speaker consents to local voice recognition.",
                        "화자가 이 Mac에서의 음성 식별에 동의했습니다.",
                    ),
                );
                ui.horizontal(|ui| {
                    if ui
                        .add_enabled(
                            self.screen.enrollment.can_save(),
                            primary(tr("Save profile", "프로필 저장")),
                        )
                        .clicked()
                    {
                        saved = self.screen.enrollment.save();
                    }
                    if ui.button(tr("Cancel", "취소")).clicked() {
                        self.screen.enrollment.close();
                    }
                });
            }
        });
        if let Some((p, origin)) = saved {
            self.enroll(p, origin);
        } else if let Some(k) = existing
            && let Some(origin) = self.screen.enrollment.close()
        {
            self.attach(k, origin, false);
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
        let names = Profile::display_names(&self.settings.profiles);
        for (i, name) in names.iter().enumerate() {
            ui.horizontal(|ui| {
                let p = &mut self.settings.profiles[i];
                let field = egui::Id::unique(("profile name", i));
                profile_name(ui, field, &mut self.screen.rename, &mut p.name);
                muted(
                    ui,
                    if p.is_enabled() {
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
                // Last in the row, so a long name does not push the buttons out.
                if *name != self.settings.profiles[i].name.trim() {
                    muted(ui, name);
                }
            });
        }
        if names
            .iter()
            .zip(&self.settings.profiles)
            .any(|(name, p)| *name != p.name.trim())
        {
            muted(
                ui,
                tr(
                    "Profiles with the same name are numbered in the order they were added. Rename one to tell them apart.",
                    "이름이 같은 프로필에는 등록한 순서대로 번호를 붙입니다. 구분하기 쉽게 이름을 바꿀 수 있습니다.",
                ),
            );
        }
        if let Some(i) = remove {
            self.settings.profiles.remove(i);
            // The rows below moved up, so a draft would belong to another profile.
            self.screen.rename = None;
        }
    }

    /// Saves a consented profile. When it came from a transcript turn, names that
    /// turn's speaker throughout the recording and calibrates from its other turns.
    fn enroll(&mut self, p: Profile, origin: Option<Origin>) {
        self.settings.profiles.push(p);
        self.configure();
        if let Some(origin) = origin {
            self.attach(self.settings.profiles.len() - 1, origin, true);
        }
    }

    /// Names the origin turn's speaker after a profile throughout its recording
    /// and recalibrates that profile from the recording's turns.
    fn attach(&mut self, profile: usize, o: Origin, sampled: bool) {
        let Some(i) = self.index(Some(o.id)).filter(|i| {
            entry_actions(&self.entries[*i], self.processing) == EntryActions::Available
        }) else {
            return;
        };
        let e = &mut self.entries[i];
        let samples = o
            .selection
            .claim(&mut e.turns, &self.settings.profiles, profile, sampled);
        let (path, available) = (e.audio.clone(), e.available());
        e.phase = Phase::Exporting;
        self.persist(i);
        self.publish(i, Choice::Auto);
        if available {
            self.submit(Job::Learn(profile, path, samples));
        }
    }

    fn detail(&mut self, ui: &mut Ui, i: usize) {
        if let Some((_, edit)) = self
            .screen
            .edit
            .as_mut()
            .filter(|(e, _)| e.id == self.entries[i].id)
        {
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
                self.entries[i].rename_speaker(edit, k, &name);
            }
            if save {
                self.screen.save_edit(&mut self.entries[i]);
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
                self.screen.edit = Some((e.clone(), e.clone()));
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
            match e.retry_failed(&self.root, self.settings.model) {
                RetryOutcome::Export => export = Some(Choice::Auto),
                RetryOutcome::Queued => changed = true,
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
        let can_enroll = available && !self.busy && speaker::path(&self.root).is_file();
        let paragraphs = paragraphs(&e.turns);
        let mut rows = std::mem::take(&mut self.screen.rows);
        rows.show(ui, e.id, false, paragraphs.len(), |ui, k| {
            let p = &paragraphs[k];
            ui.horizontal(|ui| {
                if ui
                    .add_enabled(available, Button::new(clock(p.start())).small())
                    .clicked()
                {
                    play = Some(p.start());
                }
                ui.label(RichText::new(p.name()).strong().color(GREEN));
                if ui
                    .add_enabled(can_enroll, Button::new(tr("Enroll…", "화자 등록…")).small())
                    .clicked()
                {
                    enroll = Some(Selection::paragraph(p));
                }
            });
            ui.label(p.text());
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
        if let Some(selection) = enroll {
            let range = selection.sample();
            self.screen.enrollment.start(Some(Origin {
                id: e.id,
                selection,
            }));
            let path = e.audio.clone();
            self.screen.open_settings(SettingsTab::Speakers);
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
                profile: None,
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

    fn editing_with_enrollment() -> (Screen, Entry) {
        let mut screen = Screen::new(&Settings::new(Path::new("fixture")));
        let mut entry = screen.sample.clone();
        entry.turns.push(Turn {
            start: RATE * 7,
            end: RATE * 9,
            speaker: "Speaker 2".into(),
            ..entry.turns[0].clone()
        });
        screen.enrollment.start(Some(Origin {
            id: entry.id,
            selection: Selection::paragraph(&paragraphs(&entry.turns)[0]),
        }));
        screen.enrollment.sampled(vec![1., 0.]);
        screen.enrollment.name = "Kim".into();
        screen.enrollment.consent = true;
        screen.edit = Some((entry.clone(), entry.clone()));
        (screen, entry)
    }

    #[test]
    fn recording_selection_keeps_only_its_own_draft() {
        let (mut screen, mut entry) = editing_with_enrollment();
        screen.edit.as_mut().unwrap().1.turns[0].text = "Correction".into();
        screen.keep_edit_for(entry.id);
        screen.save_edit(&mut entry);
        assert_eq!(entry.turns[0].text, "Correction");

        let (mut screen, _) = editing_with_enrollment();
        screen.keep_edit_for(Uuid::new_v4());
        assert!(screen.edit.is_none());
    }

    #[test]
    fn unrelated_speaker_edit() {
        let (mut screen, mut entry) = editing_with_enrollment();
        screen.edit.as_mut().unwrap().1.turns[1].speaker = "Lee".into();
        screen.save_edit(&mut entry);
        assert_eq!(entry.turns[1].speaker, "Lee");
        let (_, origin) = screen.enrollment.save().unwrap();
        assert_eq!(origin.unwrap().selection.speaker(), "Speaker 1");

        let (mut screen, mut entry) = editing_with_enrollment();
        screen.edit.as_mut().unwrap().1.turns[1].speaker = "Speaker 1".into();
        screen.save_edit(&mut entry);
        assert!(screen.enrollment.save().unwrap().1.is_none());
    }

    #[test]
    fn stale_speaker_selection() {
        let (mut screen, mut entry) = editing_with_enrollment();
        screen.edit.as_mut().unwrap().1.turns[0].speaker = "Lee".into();
        screen.save_edit(&mut entry);
        assert_eq!(entry.turns[0].speaker, "Lee");
        let (profile, origin) = screen.enrollment.save().unwrap();
        assert_eq!(profile.name, "Kim");
        assert!(origin.is_none());
    }

    #[test]
    fn enrollment_selection_survives_unrelated_changes() {
        let (mut screen, mut entry) = editing_with_enrollment();
        screen.edit.as_mut().unwrap().1.turns[0].text = "Correction".into();
        screen.save_edit(&mut entry);
        screen.enrollment.detach(Uuid::new_v4());
        assert_eq!(screen.enrollment.close().unwrap().id, entry.id);

        let (mut screen, entry) = editing_with_enrollment();
        screen.enrollment.detach(entry.id);
        assert!(screen.enrollment.close().is_none());
    }

    #[test]
    fn enrollment_drops_consent_for_each_new_voice_and_hands_over_its_origin() {
        let origin = |id| {
            Some(Origin {
                id,
                selection: Selection::paragraph(&paragraphs(&[Turn::default()])[0]),
            })
        };
        let (first, second) = (Uuid::new_v4(), Uuid::new_v4());
        let mut draft = Enrollment::default();
        draft.start(origin(first));
        draft.name = " Kim ".into();
        draft.consent = true;
        assert!(!draft.can_save());
        draft.sampled(vec![1., 0.]);
        assert!(draft.can_save());

        // Another voice keeps the typed name but needs its own sample and consent.
        draft.start(origin(second));
        assert_eq!(draft.name, " Kim ");
        assert!(draft.voice.is_none() && !draft.consent);
        draft.sampled(vec![0., 1.]);
        assert!(!draft.can_save());
        draft.consent = true;
        let (profile, saved) = draft.save().unwrap();
        assert_eq!(profile.name, "Kim");
        assert_eq!(saved.unwrap().id, second);

        // Nothing of a finished or cancelled draft reaches the next one.
        assert!(draft.voice.is_none() && draft.origin.is_none());
        assert!(draft.name.is_empty() && !draft.consent);
        draft.start(origin(first));
        draft.sampled(vec![1., 0.]);
        draft.name = "Lee".into();
        draft.consent = true;
        assert_eq!(draft.close().unwrap().id, first);
        assert!(draft.voice.is_none() && draft.origin.is_none());
        assert!(draft.name.is_empty() && !draft.consent);

        // A dedicated sample replaces a transcript paragraph.
        draft.start(origin(first));
        draft.start(None);
        assert!(draft.origin.is_none());
    }

    #[test]
    fn clearing_a_profile_name_never_stores_a_blank_one() {
        use egui::{Event, Key, Modifiers};
        let ctx = egui::Context::default();
        let field = egui::Id::unique("field");
        let mut draft = None;
        let mut name = String::from("Lee");
        let mut frame = |events: Vec<Event>, name: &mut String| {
            let input = egui::RawInput {
                events,
                ..Default::default()
            };
            let mut output = ctx.run_ui(input, |ui| {
                egui::CentralPanel::default()
                    .show(ui, |ui| profile_name(ui, field, &mut draft, name));
            });
            // Nothing is painted here, and egui panics on texture updates dropped unhandled.
            output.textures_delta.clear();
            draft.as_ref().map(|d| d.text.clone())
        };
        let key = |key| Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::NONE,
        };
        let text = |s: &str| Event::Text(s.into());
        let focus = || ctx.memory_mut(|m| m.request_focus(field));

        frame(vec![], &mut name);
        focus();
        frame(vec![], &mut name);
        // Whatever moment the screen is left at, the stored name is not blank.
        for shorter in ["Le", "L", "Lee"] {
            frame(vec![key(Key::Backspace)], &mut name);
            assert_eq!(name, shorter);
        }
        assert_eq!(frame(vec![text(" ")], &mut name).as_deref(), Some(" "));
        assert_eq!(name, "Lee");

        // Leaving the field shows the stored name again.
        assert_eq!(frame(vec![key(Key::Escape)], &mut name), None);
        assert_eq!(name, "Lee");

        // A cleared field still takes a new name.
        focus();
        frame(vec![], &mut name);
        let all = Event::Key {
            key: Key::A,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::COMMAND,
        };
        let cleared = frame(vec![all, key(Key::Backspace)], &mut name);
        assert_eq!((cleared.as_deref(), &*name), (Some(""), "Lee"));
        frame(vec![text("Kim")], &mut name);
        assert_eq!(name, "Kim");
    }

    #[test]
    fn vocabulary_csv_extension_case() -> Result<()> {
        let root = tempfile::tempdir()?;
        for ext in ["CSV", "CsV"] {
            let path = root.path().join(format!("terms.{ext}"));
            let text = "한국어\nSwift, \"Cohere\"";
            write_terms(&path, text)?;
            assert_eq!(
                fs::read_to_string(&path)?,
                "term\n한국어\n\"Swift, \"\"Cohere\"\"\"\n"
            );
            assert_eq!(terms(&path)?, text);
            fs::write(&path, "wrong\n한국어\n")?;
            assert!(terms(&path).is_err());
        }
        Ok(())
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
