use crate::engine::{RATE, Turn, Weights, read_pcm};
use anyhow::{Result, ensure};
use diarization::embed::EmbedModel;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    borrow::Cow,
    path::{Path, PathBuf},
};
use uuid::Uuid;

#[derive(Clone, Serialize, Deserialize)]
pub struct Profile {
    pub name: String,
    voice: Vec<f32>,
    pub threshold: Option<f32>,
    /// Absent for profiles saved before turns were linked to them.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    id: Option<Uuid>,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Learning {
    Updated,
    KeptPrevious,
}

/// Samples from one recording to calibrate a profile with, first as the frames of turns, then
/// as their voices. `Selection::claim` groups them and `Profile::learn` decides which count.
#[derive(Debug, Default, PartialEq)]
pub struct Samples<T> {
    /// The person's own.
    pub known: Vec<T>,
    /// Those that only carry the person's name, so the voice has to be checked.
    pub named: Vec<T>,
    /// Other speakers'.
    pub unknown: Vec<T>,
}
impl<T: Clone> Samples<T> {
    /// Replaces each sample with its voice. `embed` gets all of them in one call, so the
    /// recording is decoded once. A sample too short or silent to embed is left out.
    pub fn voices<V>(
        self,
        embed: impl FnOnce(&[T]) -> Result<Vec<Result<V>>>,
    ) -> Result<Samples<V>> {
        let groups = [self.known, self.named, self.unknown];
        let mut voices = embed(&groups.concat())?.into_iter();
        let [known, named, unknown] =
            groups.map(|g| voices.by_ref().take(g.len()).flatten().collect());
        Ok(Samples {
            known,
            named,
            unknown,
        })
    }
}

/// Least similarity of two samples that may be one person's voice.
const SAME_VOICE: f32 = 0.45;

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
            id: Some(Uuid::new_v4()),
        })
    }
    /// Earlier versions could store a blank name. It names nobody, in a list or a transcript.
    pub fn is_named(&self) -> bool {
        !self.name.trim().is_empty()
    }
    /// Whether a recognized voice can get this profile's name.
    pub fn is_enabled(&self) -> bool {
        self.threshold.is_some() && self.is_named()
    }
    /// Identifies this profile across renames. For a profile saved without an id it is
    /// derived from the enrolled voice, which never changes, so nothing has to be migrated.
    fn id(&self) -> Uuid {
        if let Some(id) = self.id {
            return id;
        }
        let mut hash = Sha256::new();
        for x in &self.voice {
            hash.update(x.to_le_bytes());
        }
        let mut bytes = [0; 16];
        bytes.copy_from_slice(&hash.finalize()[..16]);
        uuid::Builder::from_custom_bytes(bytes).into_uuid()
    }
    /// Names a turn after this person and links it to the profile.
    fn mark(&self, turn: &mut Turn) {
        turn.speaker = self.label();
        turn.profile = Some(self.id());
    }
    /// The label this person's turns carry.
    fn label(&self) -> String {
        person_label(&self.name)
    }
    pub fn calibrate(&mut self, known: &[Vec<f32>], unknown: &[Vec<f32>]) -> Result<()> {
        self.threshold = None;
        self.threshold = Some(self.calibration_threshold(known, unknown)?);
        Ok(())
    }

    /// Calibrates one of `profiles` from the voices in a recording. A single recording may
    /// lack enough distinct voices to replace a working calibration.
    pub fn learn(
        profiles: &mut [Self],
        profile: usize,
        samples: Samples<Vec<f32>>,
    ) -> Result<Learning> {
        let mut known = samples.known;
        known.extend(Self::confirm(profiles, profile, samples.named));
        let person = &mut profiles[profile];
        match person.calibration_threshold(&known, &samples.unknown) {
            Ok(threshold) => {
                person.threshold = Some(threshold);
                Ok(Learning::Updated)
            }
            Err(_) if person.threshold.is_some() => Ok(Learning::KeptPrevious),
            Err(error) => Err(error),
        }
    }

    /// Keeps the voices of turns that only carry this profile's name when they can be this
    /// person's: similar enough to calibrate from, and no more similar to another profile.
    /// The others may be left from a deleted or renamed profile of the same name.
    fn confirm(profiles: &[Self], profile: usize, named: Vec<Vec<f32>>) -> Vec<Vec<f32>> {
        let mut voices = named;
        voices.retain(|voice| {
            let score = similarity(&profiles[profile].voice, voice);
            score > SAME_VOICE
                && profiles
                    .iter()
                    .all(|other| similarity(&other.voice, voice) <= score)
        });
        voices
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
                && hit > SAME_VOICE,
            "Insufficient separation"
        );
        Ok(((hit + miss) / 2.).max(SAME_VOICE))
    }
    /// Names to show in a list of profiles, in the same order. Profiles that share a name
    /// are numbered, so a user can tell which one a button or a row stands for.
    pub fn display_names(profiles: &[Self]) -> Vec<String> {
        let names: Vec<_> = profiles.iter().map(|p| p.name.trim()).collect();
        let mut shown: Vec<String> = vec![];
        for name in &names {
            let next = if names.iter().filter(|n| *n == name).count() < 2 {
                name.to_string()
            } else {
                // A number is skipped when another profile is already called that.
                (1..)
                    .map(|n| format!("{name} ({n})"))
                    .find(|s| !names.contains(&s.as_str()) && !shown.contains(s))
                    .unwrap()
            };
            shown.push(next);
        }
        shown
    }
    pub fn identify(voice: &[f32], profiles: &[Self]) -> Option<String> {
        Self::recognize(voice, profiles).map(Self::label)
    }
    fn recognize<'a>(voice: &[f32], profiles: &'a [Self]) -> Option<&'a Self> {
        let mut scores = profiles
            .iter()
            .map(|p| (similarity(&p.voice, voice), p))
            .collect::<Vec<_>>();
        scores.sort_by(|a, b| b.0.total_cmp(&a.0));
        let (score, p) = *scores.first()?;
        (score >= p.threshold? && scores.get(1).is_none_or(|other| score - other.0 > 0.08))
            .then_some(p)
            .filter(|p| p.is_named())
    }
}
/// Label of a turn whose voice could not be told apart.
const UNKNOWN: &str = "Unknown";
/// Prefix of the numbered labels given to anonymous voice clusters.
const CLUSTER: &str = "Speaker ";
/// Suffix that tells a profile's label from an automatic one.
const MARK: &str = " (profile)";

fn is_cluster(speaker: &str) -> bool {
    speaker
        .strip_prefix(CLUSTER)
        .is_some_and(|n| n.parse::<usize>().is_ok())
}
fn is_automatic(speaker: &str) -> bool {
    speaker == UNKNOWN || is_cluster(speaker)
}
/// The label for a person's name, without the spaces typed around it. A name that reads as
/// an automatic label is marked, so the person is never taken for the anonymous voice of the
/// same label. A name that already ends in the mark gets another, so two names never share
/// a label.
fn person_label(name: &str) -> String {
    let name = name.trim();
    if is_automatic(name.trim_end_matches(MARK)) {
        format!("{name}{MARK}")
    } else {
        name.into()
    }
}
/// The label to show and compare for a turn's stored speaker. Earlier versions kept the
/// spaces around a renamed profile's name. Automatic labels have none, so a label with
/// spaces is a person's name.
pub fn clean_label(speaker: &str) -> Cow<'_, str> {
    if speaker.trim() == speaker {
        speaker.into()
    } else {
        person_label(speaker).into()
    }
}
/// Label turns when no speaker model is installed.
pub fn label_unknown(turns: &mut [Turn]) {
    for t in turns {
        t.speaker = UNKNOWN.into();
    }
}

/// One speaker's transcript paragraph, picked to give that speaker a name.
pub struct Selection {
    /// The longest turn, which gives the steadiest voice sample.
    turn: Turn,
    /// Frames covered by the paragraph.
    span: (usize, usize),
}
impl Selection {
    /// `turns` must be one paragraph: consecutive turns of a single speaker, at least one.
    pub fn paragraph(turns: &[Turn]) -> Self {
        let longest = turns.iter().max_by_key(|t| t.end - t.start).unwrap();
        Self {
            turn: longest.clone(),
            span: (turns[0].start, turns[turns.len() - 1].end),
        }
    }
    /// The label the paragraph had when it was picked.
    pub fn speaker(&self) -> Cow<'_, str> {
        self.turn.name()
    }
    /// Frames of the turn to enroll from.
    pub fn sample(&self) -> (usize, usize) {
        (self.turn.start, self.turn.end)
    }

    /// Names every turn of the selected speaker after `profile` and returns the start and end
    /// frames of the longest turns to calibrate it with. `sampled` leaves out the sample turn
    /// when it is the profile's own enrollment sample.
    /// An anonymous cluster is renamed throughout the recording; any other label
    /// (a person's name or an unknown voice) only within the selected paragraph, so
    /// correcting one wrong name leaves that person's other turns alone.
    /// A turn linked to a profile is only that profile's sample, whatever its name.
    /// An unlinked turn that already carries the name may have been named by hand for this
    /// person or left from an earlier profile, so its voice has to be checked. It is not
    /// returned at all in two cases:
    /// - When another profile has the same name, it may be either person's. A profile
    ///   enrolled just now (`sampled`) cannot have named it, so for that one it counts as
    ///   another speaker's.
    /// - For a profile enrolled just now, it may be left from a deleted or renamed profile,
    ///   unless the selected paragraph is an unlinked turn of that name too.
    pub fn claim(
        &self,
        turns: &mut [Turn],
        profiles: &[Profile],
        profile: usize,
        sampled: bool,
    ) -> Samples<(usize, usize)> {
        let person = &profiles[profile];
        let name = person.label();
        let id = person.id();
        let ids: Vec<_> = profiles.iter().map(Profile::id).collect();
        let shared = profiles
            .iter()
            .enumerate()
            .any(|(i, p)| i != profile && p.label() == name);
        let cluster = is_cluster(&self.turn.speaker);
        let (mut known, mut named, mut unknown) = (vec![], vec![], vec![]);
        for t in turns {
            // Two profiles saved without ids share one when enrolled from the same sample.
            // Their links tell nothing, so only the name counts.
            let link = t
                .profile
                .filter(|link| ids.iter().filter(|id| *id == link).count() < 2);
            let selected = t.name() == self.turn.name()
                && (cluster || (self.span.0 <= t.start && t.end <= self.span.1));
            let own = link == Some(id);
            let by_name = link.is_none()
                && t.name() == name
                && !shared
                && (!sampled || (self.turn.name() == name && self.turn.profile.is_none()));
            // Whether a turn that carries the same name is certainly someone else's.
            let namesake = match link {
                Some(link) => ids.contains(&link),
                None => sampled && shared,
            };
            if selected || own {
                if !(sampled && t.start == self.turn.start) {
                    known.push((t.start, t.end));
                }
            } else if by_name {
                named.push((t.start, t.end));
            } else if t.speaker != UNKNOWN
                // The corrected label's remaining turns may be mislabeled too.
                && !t.may_share_speaker(&self.turn)
                && (t.name() != name || namesake)
            {
                unknown.push((t.start, t.end));
            }
            if selected {
                person.mark(t);
            }
        }
        for v in [&mut known, &mut named, &mut unknown] {
            v.sort_by_key(|&(a, b)| std::cmp::Reverse(b - a));
            v.truncate(20);
        }
        Samples {
            known,
            named,
            unknown,
        }
    }
}
const WEIGHTS: Weights = Weights {
    file: "speaker.onnx",
    url: "https://huggingface.co/FinDIT-Studio/dia-models/resolve/6eef479c954ec180e79cee316af2f16d5f7720bd/wespeaker_resnet34_lm.onnx",
    sha256: "f23f04aa9d0f6b8b0a28de016d226dcbe92d7461a6e58045401acfbed623838a",
    mismatch: "Speaker model checksum failed",
};
/// Where the speaker model is installed.
pub fn path(root: &Path) -> PathBuf {
    WEIGHTS.path(root)
}
pub fn install(root: &Path, progress: impl FnMut(u64)) -> Result<()> {
    WEIGHTS.install(root, progress)
}
pub struct Speaker(EmbedModel);
impl Speaker {
    pub fn open(root: &Path) -> Result<Self> {
        let path = path(root);
        WEIGHTS.verify(&path)?;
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
                t.speaker = UNKNOWN.into();
                continue;
            };
            if let Some(p) = Profile::recognize(&v, profiles) {
                p.mark(t);
                continue;
            }
            let best = clusters
                .iter()
                .enumerate()
                .map(|(i, x)| (i, similarity(x, &v)))
                .max_by(|a, b| a.1.total_cmp(&b.1));
            let index = if let Some((i, _)) = best.filter(|(_, score)| *score >= SAME_VOICE) {
                i
            } else {
                clusters.push(v);
                clusters.len() - 1
            };
            t.speaker = format!("{CLUSTER}{}", index + 1);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::paragraphs;

    fn turn(start: usize, len: usize, speaker: &str) -> Turn {
        Turn {
            start,
            end: start + len,
            text: String::new(),
            speaker: speaker.into(),
            profile: None,
        }
    }

    fn profile(name: &str) -> Profile {
        Profile::enroll(name, vec![1., 0.], true).unwrap()
    }

    #[test]
    fn a_profile_named_like_an_automatic_label_stays_apart_from_that_voice() {
        // The name may come from enrollment or from a later rename in Settings.
        let mut renamed = profile("Lee");
        renamed.name = "Speaker 1".into();
        for person in [profile("Speaker 1"), renamed] {
            let mut turns = vec![
                turn(0, 2, "Speaker 1"),
                turn(10, 5, "Speaker 2"),
                turn(20, 3, "Speaker 2"),
            ];
            let Samples { known, unknown, .. } = Selection::paragraph(&turns[1..2]).claim(
                &mut turns,
                std::slice::from_ref(&person),
                0,
                true,
            );
            assert_eq!(known, [(20, 23)]);
            assert_eq!(unknown, [(0, 2)]);
            assert_eq!(turns[0].speaker, "Speaker 1");
            assert_eq!(turns[1].speaker, turns[2].speaker);

            // Correcting one paragraph of that person leaves the other one alone.
            let label = turns[2].speaker.clone();
            Selection::paragraph(&turns[1..2]).claim(&mut turns, &[profile("Kim")], 0, false);
            let speakers: Vec<_> = turns.iter().map(|t| t.speaker.as_str()).collect();
            assert_eq!(speakers, ["Speaker 1", "Kim", &label]);

            // Recognition in a later recording gives the same label.
            let mut person = person;
            person
                .calibrate(&[vec![0.9, 0.1]], &[vec![0., 1.]])
                .unwrap();
            assert_eq!(Profile::identify(&[1., 0.], &[person]), Some(label));
        }

        // A profile named like a marked label is still someone else.
        assert_ne!(
            profile("Speaker 1").label(),
            profile("Speaker 1 (profile)").label()
        );

        // Turns without a recognizable voice are no one's samples either.
        let mut turns = vec![turn(0, 2, "Unknown"), turn(10, 5, "Speaker 1")];
        let Samples { known, .. } =
            Selection::paragraph(&turns[1..]).claim(&mut turns, &[profile("Unknown")], 0, true);
        assert!(known.is_empty());
        assert_eq!(turns[0].speaker, "Unknown");
    }

    #[test]
    fn spaces_around_a_renamed_profile_do_not_reach_turns_or_split_the_person() {
        let mut lee = profile("Kim");
        lee.name = " Lee ".into();
        // The first two turns were named before this rename and by an earlier version.
        let stored = vec![
            turn(0, 3, "Lee"),
            turn(3, 2, " Lee "),
            turn(10, 5, "Speaker 1"),
            turn(20, 4, "Park"),
        ];
        let mut turns = stored.clone();
        let Samples {
            known,
            named,
            unknown,
        } = Selection::paragraph(&turns[2..3]).claim(&mut turns, &[lee], 0, false);
        assert_eq!(turns[2].speaker, "Lee");
        assert_eq!(known, [(10, 15)]);
        assert_eq!(named, [(0, 3), (3, 5)]);
        assert_eq!(unknown, [(20, 24)]);
        assert_eq!(turns[..2], stored[..2]);

        // Both spellings read as one paragraph, and assigning it names all of it.
        assert_eq!(paragraphs(&turns), [0..3, 3..4]);
        Selection::paragraph(&turns[..2]).claim(&mut turns, &[profile("Kim")], 0, false);
        let speakers: Vec<_> = turns.iter().map(|t| t.speaker.as_str()).collect();
        assert_eq!(speakers, ["Kim", "Kim", "Lee", "Park"]);

        // Without its spaces such a name may read as an automatic label.
        let mut person = profile("Kim");
        person.name = "Speaker 1 ".into();
        let mut turns = vec![
            turn(0, 3, "Speaker 1 "),
            turn(3, 5, "Speaker 1"),
            turn(20, 4, "Speaker 2"),
        ];
        assert_eq!(paragraphs(&turns), [0..1, 1..2, 2..3]);
        let shown = Selection::paragraph(&turns[..1]);
        assert_eq!(shown.speaker(), "Speaker 1 (profile)");
        let Samples { named, unknown, .. } =
            Selection::paragraph(&turns[2..]).claim(&mut turns, &[person], 0, false);
        assert_eq!(turns[2].speaker, "Speaker 1 (profile)");
        assert_eq!(named, [(0, 3)]);
        assert_eq!(unknown, [(3, 8)]);
    }

    #[test]
    fn profiles_with_the_same_name_are_shown_apart() {
        // The spaces and the number may be typed in Settings.
        let shown = |names: &[&str]| {
            let profiles: Vec<_> = names
                .iter()
                .map(|name| {
                    let mut p = profile("Lee");
                    p.name = name.to_string();
                    p
                })
                .collect();
            Profile::display_names(&profiles)
        };
        assert_eq!(shown(&["Kim", "Lee"]), ["Kim", "Lee"]);
        assert_eq!(
            shown(&["Kim", "Lee", "Kim "]),
            ["Kim (1)", "Lee", "Kim (2)"]
        );
        assert_eq!(
            shown(&["Kim", "Kim (1)", "Kim"]),
            ["Kim (2)", "Kim (1)", "Kim (3)"]
        );
    }

    #[test]
    fn profiles_with_the_same_name_do_not_share_calibration_turns() {
        // The second name may come from enrollment or from a later rename in Settings.
        let mut renamed = profile("Lee");
        renamed.name = "Kim".into();
        for second in [profile("Kim"), renamed] {
            let profiles = [profile("Kim"), second];
            let mut turns = vec![
                turn(0, 9, "Kim"),
                turn(10, 5, "Speaker 1"),
                turn(20, 3, "Speaker 1"),
                turn(30, 4, "Lee"),
            ];
            let selection = Selection::paragraph(&turns[1..2]);

            // The turns named before a new profile existed belong to the other person.
            let Samples { known, unknown, .. } =
                selection.claim(&mut turns.clone(), &profiles, 1, true);
            assert_eq!(known, [(20, 23)]);
            assert_eq!(unknown, [(0, 9), (30, 34)]);

            // For an existing profile they may be either person's, so they are no samples.
            for k in [0, 1] {
                let Samples {
                    known,
                    named,
                    unknown,
                } = selection.claim(&mut turns.clone(), &profiles, k, false);
                assert_eq!(known, [(10, 15), (20, 23)]);
                assert!(named.is_empty());
                assert_eq!(unknown, [(30, 34)]);
            }

            // The same holds when the picked paragraph already carries the name.
            let selection = Selection::paragraph(&turns[..1]);
            turns[1].speaker = "Kim".into();
            let Samples { known, unknown, .. } = selection.claim(&mut turns, &profiles, 1, false);
            assert_eq!(known, [(0, 9)]);
            assert_eq!(unknown, [(30, 34), (20, 23)]);
        }
    }

    /// A profile with its own voice, unlike `profile`.
    fn person(name: &str, voice: [f32; 2]) -> Profile {
        Profile::enroll(name, voice.into(), true).unwrap()
    }

    #[test]
    fn a_reused_name_does_not_take_over_the_first_persons_turns() {
        let first = person("Kim", [1., 0.]);
        let second = person("Kim", [0., 1.]);
        let mut turns = vec![
            turn(0, 9, "Speaker 2"),
            turn(10, 5, "Speaker 1"),
            turn(20, 3, "Speaker 1"),
            turn(30, 4, "Lee"),
            turn(40, 2, "Speaker 2"),
        ];
        Selection::paragraph(&turns[..1]).claim(&mut turns, std::slice::from_ref(&first), 0, true);
        assert_eq!(turns[4].speaker, "Kim");
        let selection = Selection::paragraph(&turns[1..2]);

        // The first profile was deleted. Its turns may still be the same person's, enrolled
        // again, so they are not another speaker's samples either.
        for (sampled, expected) in [(true, vec![(20, 23)]), (false, vec![(10, 15), (20, 23)])] {
            let Samples { known, unknown, .. } = selection.claim(
                &mut turns.clone(),
                std::slice::from_ref(&second),
                0,
                sampled,
            );
            assert_eq!(known, expected);
            assert_eq!(unknown, [(30, 34)]);
        }

        // The first profile was renamed, or still has the name.
        for name in ["Park", "Kim"] {
            let mut first = first.clone();
            first.name = name.into();
            let profiles = [first, second.clone()];
            let mut turns = turns.clone();
            let Samples { known, unknown, .. } = selection.claim(&mut turns, &profiles, 1, false);
            assert_eq!(known, [(10, 15), (20, 23)]);
            assert_eq!(unknown, [(0, 9), (30, 34), (40, 42)]);

            // Each profile keeps its own turns as samples, even under an old name.
            let Samples { known, unknown, .. } =
                Selection::paragraph(&turns[3..4]).claim(&mut turns, &profiles, 0, false);
            assert_eq!(known, [(0, 9), (30, 34), (40, 42)]);
            assert_eq!(unknown, [(10, 15), (20, 23)]);
            assert_eq!(turns[0].speaker, "Kim");
        }
    }

    #[test]
    fn a_new_profile_does_not_take_unlinked_turns_left_under_its_name() {
        // A transcript saved before links existed.
        let turns = vec![
            turn(0, 9, "Kim"),
            turn(10, 5, "Speaker 1"),
            turn(20, 3, "Speaker 1"),
            turn(30, 4, "Kim"),
        ];
        let kim = [profile("Kim")];
        let Samples {
            known,
            named,
            unknown,
        } = Selection::paragraph(&turns[1..2]).claim(&mut turns.clone(), &kim, 0, true);
        assert_eq!(known, [(20, 23)]);
        assert!(named.is_empty() && unknown.is_empty());

        // Enrolling from a paragraph named by hand considers that name in this recording.
        let Samples {
            known,
            named,
            unknown,
        } = Selection::paragraph(&turns[..1]).claim(&mut turns.clone(), &kim, 0, true);
        assert!(known.is_empty());
        assert_eq!(named, [(30, 34)]);
        assert_eq!(unknown, [(10, 15), (20, 23)]);
    }

    #[test]
    fn unlinked_turns_under_a_name_are_samples_only_with_that_persons_voice() {
        // Saved before links existed: the first Kim's profile was deleted or renamed, and
        // the second Kim's turn was named by hand.
        let turns = vec![
            turn(0, 9, "Kim"),
            turn(10, 5, "Speaker 1"),
            turn(20, 4, "Kim"),
            turn(30, 3, "Lee"),
        ];
        let voices = |ranges: Vec<(usize, usize)>| -> Vec<Vec<f32>> {
            let voice = |start| match start {
                0 => vec![0.6, 0.8],
                10 => vec![0.95, 0.1],
                20 => vec![0.9, 0.2],
                _ => vec![0., 1.],
            };
            ranges.into_iter().map(|(start, _)| voice(start)).collect()
        };
        let by_hand = voices(vec![(20, 24)]);
        let kim = person("Kim", [1., 0.]);
        let renamed = person("Park", [0.5, 0.85]);
        let mut unlike = kim.clone();
        unlike.voice = vec![1., -0.5];
        // The first Kim is told apart by a voice unlike the second one's, or by being more
        // like that of the renamed profile.
        for mut profiles in [vec![unlike], vec![kim, renamed]] {
            let Samples {
                known,
                named,
                unknown,
            } = Selection::paragraph(&turns[1..2]).claim(&mut turns.clone(), &profiles, 0, false);
            assert_eq!(known, [(10, 15)]);
            assert_eq!(named, [(0, 9), (20, 24)]);
            assert_eq!(unknown, [(30, 33)]);
            let samples = Samples {
                known: voices(known),
                named: voices(named),
                unknown: voices(unknown),
            };
            let mut expected = profiles[0].clone();
            let trusted = [&samples.known[..], &by_hand].concat();
            expected.calibrate(&trusted, &samples.unknown).unwrap();
            let learned = Profile::learn(&mut profiles, 0, samples).unwrap();
            assert_eq!(learned, Learning::Updated);
            assert_eq!(profiles[0].threshold, expected.threshold);
        }
    }

    #[test]
    fn samples_keep_their_groups_when_some_cannot_be_embedded() {
        let samples = Samples {
            known: vec![1, 2],
            named: vec![3],
            unknown: vec![4, 5, 6],
        };
        let voices = samples.voices(|all| {
            assert_eq!(all, [1, 2, 3, 4, 5, 6]);
            Ok(all
                .iter()
                .map(|&n| {
                    ensure!(![1, 3, 5].contains(&n), "Need a longer speech sample");
                    Ok(n * 10)
                })
                .collect())
        });
        let expected = Samples {
            known: vec![20],
            named: vec![],
            unknown: vec![40, 60],
        };
        assert_eq!(voices.unwrap(), expected);
        let failed = Samples::<usize>::default().voices::<usize>(|_| anyhow::bail!("Undecodable"));
        assert_eq!(failed.unwrap_err().to_string(), "Undecodable");
    }

    #[test]
    fn a_paragraph_never_joins_two_profiles_with_the_same_name() {
        let profiles = [person("Kim", [1., 0.]), person("Kim", [0., 1.])];
        let mut turns = vec![turn(0, 2, ""), turn(2, 2, ""), turn(4, 2, "Kim")];
        profiles[0].mark(&mut turns[0]);
        profiles[1].mark(&mut turns[1]);
        assert_eq!(paragraphs(&turns), [0..1, 1..3]);
        // An unlinked turn between them does not bridge the two.
        turns.swap(1, 2);
        assert_eq!(paragraphs(&turns), [0..2, 2..3]);

        turns.swap(1, 2);
        let Samples { known, .. } =
            Selection::paragraph(&turns[..1]).claim(&mut turns, &profiles, 0, false);
        assert_eq!(known, [(0, 2)]);
        assert_eq!(turns[1].profile, Some(profiles[1].id()));
    }

    #[test]
    fn a_profile_keeps_its_id_when_saved_renamed_and_calibrated() {
        let voice: Vec<f32> = (1..=256).map(|i| (i as f32).sin() / 7.).collect();
        let enrolled = Profile::enroll("Kim", voice, true).unwrap();
        let mut released = enrolled.clone();
        released.id = None;
        assert_ne!(released.id(), enrolled.id());
        for saved in [enrolled, released] {
            let json = serde_json::to_string(&saved).unwrap();
            let mut loaded: Profile = serde_json::from_str(&json).unwrap();
            // A profile saved without an id stays as it was.
            assert_eq!(json.contains("\"id\""), saved.id.is_some());
            assert_eq!(serde_json::to_string(&loaded).unwrap(), json);
            loaded.name = "Park".into();
            loaded.threshold = Some(0.5);
            assert_eq!(loaded.id(), saved.id());
        }
    }

    #[test]
    fn profiles_enrolled_from_the_same_sample_keep_their_turns_apart() {
        let enrolled = [profile("Kim"), profile("Lee")];
        let mut released = enrolled.clone();
        for p in &mut released {
            p.id = None;
        }
        for profiles in [enrolled, released] {
            let mut turns = vec![
                turn(0, 2, "Kim"),
                turn(10, 5, "Lee"),
                turn(20, 3, "Speaker 1"),
            ];
            profiles[0].mark(&mut turns[0]);
            profiles[1].mark(&mut turns[1]);
            let Samples {
                known,
                named,
                unknown,
            } = Selection::paragraph(&turns[2..]).claim(&mut turns, &profiles, 1, false);
            // A link that two profiles share leaves only the name to go by.
            if profiles[0].id.is_some() {
                assert_eq!(known, [(10, 15), (20, 23)]);
                assert!(named.is_empty());
            } else {
                assert_eq!(known, [(20, 23)]);
                assert_eq!(named, [(10, 15)]);
            }
            assert_eq!(unknown, [(0, 2)]);
        }
    }

    #[test]
    fn enrolling_from_a_turn_names_that_speaker_and_collects_calibration_turns() {
        let mut turns = vec![
            turn(0, 2, "Speaker 1"),
            turn(10, 5, "Speaker 2"),
            turn(20, 1, "Speaker 1"),
            turn(30, 3, "Speaker 1"),
            turn(40, 4, "Unknown"),
        ];
        let selection = Selection::paragraph(&turns[..1]);
        let Samples { known, unknown, .. } =
            selection.claim(&mut turns.clone(), &[profile("Kim")], 0, true);
        assert_eq!(known, [(30, 33), (20, 21)]);
        assert_eq!(unknown, [(10, 15)]);

        // An existing profile keeps the sample turn and turns already named for it.
        turns[1].speaker = "Kim".into();
        let Samples {
            known,
            named,
            unknown,
        } = selection.claim(&mut turns, &[profile("Kim")], 0, false);
        let speakers: Vec<_> = turns.iter().map(|t| t.speaker.as_str()).collect();
        assert_eq!(speakers, ["Kim", "Kim", "Kim", "Kim", "Unknown"]);
        assert_eq!(known, [(30, 33), (0, 2), (20, 21)]);
        assert_eq!(named, [(10, 15)]);
        assert!(unknown.is_empty());

        // Correcting a named paragraph renames only that paragraph, and the old
        // name's other turns are not trusted as other speakers.
        turns[3] = turn(30, 3, "Lee");
        turns[1] = turn(10, 5, "Park");
        let correction = Selection::paragraph(&turns[..1]);
        let Samples {
            known,
            named,
            unknown,
        } = correction.claim(&mut turns, &[person("Lee", [0., 1.])], 0, false);
        let speakers: Vec<_> = turns.iter().map(|t| t.speaker.as_str()).collect();
        assert_eq!(speakers, ["Lee", "Park", "Kim", "Lee", "Unknown"]);
        assert_eq!(known, [(0, 2)]);
        assert_eq!(named, [(30, 33)]);
        assert_eq!(unknown, [(10, 15)]);
    }

    #[test]
    fn selecting_a_paragraph_samples_its_longest_turn_and_names_all_of_it() {
        let mut turns = vec![
            turn(0, 2, "Lee"),
            turn(2, 4, "Lee"),
            turn(6, 4, "Lee"),
            turn(90, 9, "Lee"),
        ];
        let selection = Selection::paragraph(&turns[..3]);
        assert_eq!(selection.speaker(), "Lee");
        // The later of two equally long turns.
        assert_eq!(selection.sample(), (6, 10));
        let Samples { known, unknown, .. } =
            selection.claim(&mut turns, &[profile("Kim")], 0, true);
        let speakers: Vec<_> = turns.iter().map(|t| t.speaker.as_str()).collect();
        assert_eq!(speakers, ["Kim", "Kim", "Kim", "Lee"]);
        assert_eq!(known, [(2, 6), (0, 2)]);
        assert!(unknown.is_empty());

        // Without a speaker model every turn is unknown, so only the paragraph is named.
        label_unknown(&mut turns);
        let selection = Selection::paragraph(&turns[..1]);
        selection.claim(&mut turns, &[profile("Kim")], 0, true);
        let speakers: Vec<_> = turns.iter().map(|t| t.speaker.as_str()).collect();
        assert_eq!(speakers, ["Kim", "Unknown", "Unknown", "Unknown"]);
    }
}
