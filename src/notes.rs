use crate::{
    engine::paragraphs,
    library::{Entry, Phase, Settings, clock},
};
use anyhow::{Result, ensure};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    ffi::{CString, c_char, c_int, c_uint},
    fs,
    io::{self, Write},
    os::unix::ffi::OsStrExt,
    path::{Path, PathBuf},
};

pub const DEFAULT: &str = "# {{title}}\n\n{{date}} {{time}} · {{duration}} · {{source}}\n{{location}}\n{{audio}}\n\n{{bookmarks}}\n\n## Transcript\n\n{{transcript}}";
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Receipt {
    pub path: PathBuf,
    pub hash: String,
}
pub enum Choice {
    Auto,
    Copy,
    Overwrite(String),
    Cancel,
}
fn hash(data: &[u8]) -> String {
    crate::hex(&Sha256::digest(data))
}
pub fn external(path: &Path) -> Result<Option<String>> {
    if !path.try_exists()? {
        return Ok(None);
    }
    ensure!(path.symlink_metadata()?.is_file(), "Not a regular note");
    Ok(Some(hash(&fs::read(path)?)))
}

pub fn render(e: &Entry, template: &str, link: bool) -> Result<String> {
    let title = e.title();
    let names = e
        .turns
        .iter()
        .map(|t| t.name())
        .filter(|name| !name.is_empty())
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect::<Vec<_>>()
        .join(", ");
    let mut fields = BTreeMap::from([
        ("id", e.id.to_string()),
        ("title", title),
        ("source", format!("{:?}", e.source)),
        ("duration", clock(e.frames)),
        ("model", e.model.name().to_string()),
        ("revision", e.revision.clone()),
        ("language", e.language.clone()),
    ]);
    if e.known_date {
        fields.insert("recorded", e.start.to_rfc3339());
    }
    if let Some(d) = e.imported {
        fields.insert("imported", d.to_rfc3339());
    }
    for (k, v) in [
        ("participants", names),
        ("location", e.place.clone()),
        ("tags", e.tags.clone()),
    ] {
        if !v.is_empty() {
            fields.insert(k, v);
        }
    }
    let yaml = serde_yaml_ng::to_string(&fields)?;
    ensure!(
        template.contains("{{transcript}}") && !template.trim_start().starts_with("---"),
        "Keep the transcript slot. Front matter is generated automatically."
    );
    if e.known_date {
        fields.insert("date", e.start.format("%Y-%m-%d").to_string());
        fields.insert("time", e.start.format("%H:%M:%S %:z").to_string());
    }
    for key in [
        "participants",
        "location",
        "tags",
        "date",
        "time",
        "recorded",
        "imported",
    ] {
        fields.entry(key).or_default();
    }
    fields.insert(
        "audio",
        if link && !e.expired {
            format!(
                "[Audio](<{}>)",
                url::Url::from_file_path(&e.audio)
                    .map_err(|_| anyhow::anyhow!("Invalid audio path"))?
            )
        } else {
            String::new()
        },
    );
    fields.insert(
        "bookmarks",
        e.marks
            .iter()
            .map(|(at, text)| format!("- [{}] {text}", clock(*at)))
            .collect::<Vec<_>>()
            .join("\n"),
    );
    fields.insert(
        "transcript",
        paragraphs(&e.turns)
            .iter()
            .map(|p| format!("- [{}] **{}** {}", clock(p.start()), p.name(), p.text()))
            .collect::<Vec<_>>()
            .join("\n"),
    );
    let mut out = format!("---\n{yaml}---\n\n");
    let undated;
    let mut rest = if !e.known_date && template == DEFAULT {
        undated = DEFAULT.replace("{{date}} {{time}} · ", "");
        undated.as_str()
    } else {
        template
    };
    while let Some((prefix, tail)) = rest.split_once("{{") {
        ensure!(!prefix.contains("}}"), "Unmatched delimiter");
        let (key, after) = tail
            .split_once("}}")
            .ok_or_else(|| anyhow::anyhow!("Unclosed slot"))?;
        out.push_str(prefix);
        out.push_str(
            fields
                .get(key)
                .ok_or_else(|| anyhow::anyhow!("Unknown template slot"))?,
        );
        rest = after;
    }
    ensure!(!rest.contains("}}"), "Unmatched delimiter");
    out.push_str(rest);
    out.push('\n');
    Ok(out)
}
fn finish(root: &Path, e: &mut Entry, now: i64) -> Result<()> {
    e.receipt = e.publishing.take();
    e.completed.get_or_insert(now);
    e.copy_pending = false;
    if e.pending.is_some() {
        e.phase = Phase::Failed;
    } else {
        e.error.clear();
        e.phase = Phase::Complete;
    }
    e.save(root)
}

// macOS <sys/stdio.h>
const RENAME_SWAP: c_uint = 0x00000002;
const RENAME_EXCL: c_uint = 0x00000004;

fn rename_note(a: &Path, b: &Path, flags: c_uint) -> io::Result<()> {
    unsafe extern "C" {
        fn renamex_np(from: *const c_char, to: *const c_char, flags: c_uint) -> c_int;
    }
    let a = CString::new(a.as_os_str().as_bytes())?;
    let b = CString::new(b.as_os_str().as_bytes())?;
    // SAFETY: Both NUL-terminated paths live through the call.
    if unsafe { renamex_np(a.as_ptr(), b.as_ptr(), flags) } == 0 {
        Ok(())
    } else {
        Err(io::Error::last_os_error())
    }
}

fn swap_files(a: &Path, b: &Path) -> io::Result<()> {
    rename_note(a, b, RENAME_SWAP)
}

// Some volumes only support exclusive moves. Reserve the displaced note
// first, then install or restore without replacing any new arrival.
fn replace_exclusive(
    mut temp: tempfile::NamedTempFile,
    path: &Path,
    expected: &str,
) -> Result<bool> {
    let backup = temp.path().with_extension("previous.md.bak");
    match rename_note(path, &backup, RENAME_EXCL) {
        Ok(()) => {}
        Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(false),
        Err(err) => return Err(err.into()),
    }
    let result = external(&backup).and_then(|actual| {
        if actual.as_deref() != Some(expected) {
            return Ok(false);
        }
        match rename_note(temp.path(), path, RENAME_EXCL) {
            Ok(()) => {
                temp.disable_cleanup(true);
                let _ = fs::remove_file(&backup);
                Ok(true)
            }
            Err(err) if err.kind() == io::ErrorKind::AlreadyExists => Ok(false),
            Err(err) => Err(err.into()),
        }
    });
    if !matches!(result, Ok(true))
        && let Err(err) = rename_note(&backup, path, RENAME_EXCL)
        && err.kind() != io::ErrorKind::AlreadyExists
    {
        return Err(err.into());
    }
    result
}

fn replace_note(
    mut temp: tempfile::NamedTempFile,
    path: &Path,
    expected: &str,
    written: &str,
    mut swap: impl FnMut(&Path, &Path) -> io::Result<()>,
) -> Result<bool> {
    if external(path)?.as_deref() != Some(expected) {
        return Ok(false);
    }
    match swap(temp.path(), path) {
        Ok(()) => temp.disable_cleanup(true),
        Err(err) if err.kind() == io::ErrorKind::Unsupported => {
            return replace_exclusive(temp, path, expected);
        }
        Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(false),
        Err(err) => return Err(err.into()),
    }
    // The staging name now holds the actual displaced file. Keep it on any
    // error, including a failed rollback, instead of unlinking it on drop.
    let displaced = external(temp.path());
    if matches!(&displaced, Ok(Some(d)) if d == expected) {
        temp.disable_cleanup(false);
        return Ok(true);
    }
    // A second writer may race the rollback too. Check both sides again
    // and only discard our own generated content.
    if external(path)?.as_deref() == Some(written) {
        swap(temp.path(), path)?;
        if external(temp.path())?.as_deref() == Some(written) {
            temp.disable_cleanup(false);
        }
    }
    displaced?;
    Ok(false)
}

pub fn publish(root: &Path, e: &mut Entry, s: &Settings, choice: Choice, now: i64) -> Result<()> {
    publish_with_swap(root, e, s, choice, now, swap_files)
}

fn publish_with_swap(
    root: &Path,
    e: &mut Entry,
    s: &Settings,
    choice: Choice,
    now: i64,
    swap: impl FnMut(&Path, &Path) -> io::Result<()>,
) -> Result<()> {
    if matches!(choice, Choice::Cancel) {
        return Ok(());
    }
    if matches!(choice, Choice::Copy) {
        // An explicit new destination supersedes any interrupted write.
        e.publishing = None;
        e.copy_pending = true;
        e.phase = Phase::Exporting;
        e.save(root)?;
    }
    // Keep links to offline volumes. A file at the path must still match the recording.
    let link = s.link && (e.available() || e.audio.symlink_metadata().is_err());
    let note = render(e, &s.template, link)?;
    let digest = hash(note.as_bytes());
    if let Some(p) = &e.publishing {
        // Older entries recorded only the destination of an interrupted copy.
        if e.receipt.as_ref().is_some_and(|r| r.path != p.path) {
            e.copy_pending = true;
        }
        if external(&p.path)?.as_ref() == Some(&p.hash) {
            if digest == p.hash {
                return finish(root, e, now);
            }
            // The interrupted write landed, but the transcript has since changed.
            // Refresh that same destination with the usual external edit check.
            e.receipt = Some(p.clone());
            e.copy_pending = false;
        } else if e.receipt.is_none() && p.path.try_exists()? {
            e.receipt = Some(p.clone());
        }
        e.publishing = None;
    }
    let old = e.receipt.clone().filter(|_| !e.copy_pending);
    if let Some(receipt) = &old
        && !receipt.path.try_exists()?
    {
        e.phase = Phase::Conflict;
        return e.save(root);
    }
    let folder = old
        .as_ref()
        .and_then(|r| r.path.parent())
        .unwrap_or(&s.export);
    let mut temp = if old.is_some() {
        tempfile::Builder::new()
            .prefix("Voice Scribe Recovery ")
            .suffix(".md.bak")
            .tempfile_in(folder)?
    } else {
        tempfile::NamedTempFile::new_in(folder)?
    };
    temp.write_all(note.as_bytes())?;
    temp.as_file().sync_all()?;
    e.phase = Phase::Exporting;
    if let Some(r) = old {
        let expected = match choice {
            Choice::Overwrite(d) => d,
            _ => r.hash,
        };
        e.publishing = Some(Receipt {
            path: r.path.clone(),
            hash: digest.clone(),
        });
        e.save(root)?;
        let replaced = replace_note(temp, &r.path, &expected, &digest, swap);
        if !matches!(replaced, Ok(true)) {
            // A failed rollback can leave our bytes at the destination.
            // Do not let a retry infer success from that digest alone.
            e.publishing = None;
            replaced?;
            e.phase = Phase::Conflict;
            return e.save(root);
        }
    } else {
        let clean = e
            .title()
            .replace(|c: char| c.is_control() || "/:\\*?\"<>|".contains(c), "-");
        let mut stem = clean.trim_matches([' ', '.']).to_string();
        while stem.len() > 180 {
            stem.pop();
        }
        if stem.is_empty() {
            stem = e.id.to_string();
        }
        for n in 1.. {
            let path = folder.join(if n == 1 {
                format!("{stem}.md")
            } else {
                format!("{stem} ({n}).md")
            });
            if path.try_exists()? {
                continue;
            }
            e.publishing = Some(Receipt {
                path: path.clone(),
                hash: digest.clone(),
            });
            e.save(root)?;
            match temp.persist_noclobber(path) {
                Ok(_) => break,
                Err(err) if err.error.kind() == std::io::ErrorKind::AlreadyExists => {
                    temp = err.file;
                }
                Err(err) => return Err(err.into()),
            }
        }
    }
    finish(root, e, now)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{engine::Turn, library::load};

    #[test]
    fn edit_at_replacement_survives_refresh_and_confirmed_overwrite() -> Result<()> {
        for overwrite in [false, true] {
            let dir = tempfile::tempdir()?;
            let root = dir.path();
            let (s, _) = load(root)?;
            let mut e = Entry::new(&s);
            fs::write(&e.audio, b"synthetic audio")?;
            publish(root, &mut e, &s, Choice::Auto, 1)?;
            let old = e.receipt.clone().unwrap();
            let choice = if overwrite {
                fs::write(&old.path, "confirmed edit")?;
                Choice::Overwrite(external(&old.path)?.unwrap())
            } else {
                Choice::Auto
            };
            e.topic = "Local revision".into();
            let mut first = true;
            publish_with_swap(root, &mut e, &s, choice, 2, |temp, path| {
                if first {
                    first = false;
                    let edit = root.join("editor.md");
                    fs::write(&edit, "late edit")?;
                    fs::rename(edit, path)?;
                }
                swap_files(temp, path)
            })?;
            let mut e = load(root)?.1.remove(0);
            assert_eq!(e.phase, Phase::Conflict);
            assert_eq!(e.receipt.as_ref(), Some(&old));
            assert!(e.publishing.is_none());
            assert_eq!(fs::read_to_string(&old.path)?, "late edit");
            assert_eq!(fs::read_dir(&s.export)?.count(), 1);
            publish(root, &mut e, &s, Choice::Copy, 3)?;
            assert_eq!(fs::read_to_string(old.path)?, "late edit");
            let copy = fs::read_to_string(&e.receipt.as_ref().unwrap().path)?;
            assert_eq!(copy, render(&e, &s.template, false)?);
            assert_eq!(fs::read(e.audio)?, b"synthetic audio");
        }
        Ok(())
    }

    #[test]
    fn second_edit_during_rollback_keeps_both_files() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let root = dir.path();
        let (s, _) = load(root)?;
        let mut e = Entry::new(&s);
        publish(root, &mut e, &s, Choice::Auto, 1)?;
        e.topic = "Local revision".into();
        let mut backup = PathBuf::new();
        let mut edits = ["first edit", "second edit"].into_iter();
        publish_with_swap(root, &mut e, &s, Choice::Auto, 2, |temp, path| {
            backup = temp.to_owned();
            fs::write(path, edits.next().unwrap())?;
            swap_files(temp, path)
        })?;
        assert_eq!(e.phase, Phase::Conflict);
        let path = e.receipt.unwrap().path;
        assert_eq!(fs::read_to_string(&path)?, "first edit");
        assert_eq!(fs::read_to_string(backup)?, "second edit");
        Ok(())
    }

    #[test]
    fn failed_rollback_keeps_the_edit_and_retry_requires_confirmation() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let root = dir.path();
        let (s, _) = load(root)?;
        let mut e = Entry::new(&s);
        publish(root, &mut e, &s, Choice::Auto, 1)?;
        e.topic = "Local revision".into();
        let mut backup = PathBuf::new();
        let result = publish_with_swap(root, &mut e, &s, Choice::Auto, 2, |temp, path| {
            if backup.exists() {
                return Err(io::Error::other("rollback failed"));
            }
            backup = temp.to_owned();
            fs::write(path, "late edit")?;
            swap_files(temp, path)
        });
        assert!(result.is_err());
        e.phase = Phase::Failed;
        e.save(root)?;
        let mut e = load(root)?.1.remove(0);
        publish(root, &mut e, &s, Choice::Auto, 3)?;
        assert_eq!(e.phase, Phase::Conflict);
        assert_eq!(fs::read_to_string(backup)?, "late edit");
        Ok(())
    }

    #[test]
    fn cleanup_failure_does_not_invalidate_a_successful_refresh() -> Result<()> {
        use std::os::unix::fs::PermissionsExt;

        let dir = tempfile::tempdir()?;
        let root = dir.path();
        let (s, _) = load(root)?;
        let mut e = Entry::new(&s);
        publish(root, &mut e, &s, Choice::Auto, 1)?;
        e.topic = "Local revision".into();
        let permissions = s.export.metadata()?.permissions();
        let result = publish_with_swap(root, &mut e, &s, Choice::Auto, 2, |temp, path| {
            swap_files(temp, path)?;
            fs::set_permissions(&s.export, fs::Permissions::from_mode(0o500))
        });
        fs::set_permissions(&s.export, permissions)?;
        result?;
        let e = load(root)?.1.remove(0);
        assert_eq!(e.phase, Phase::Complete);
        let receipt = e.receipt.as_ref().unwrap();
        assert_eq!(external(&receipt.path)?.as_ref(), Some(&receipt.hash));
        let note = fs::read_to_string(&receipt.path)?;
        assert_eq!(note, render(&e, DEFAULT, false)?);
        Ok(())
    }

    #[test]
    fn exclusive_moves_refresh_or_restore_without_swap_support() -> Result<()> {
        for collision in [false, true] {
            let dir = tempfile::tempdir()?;
            let root = dir.path();
            let (s, _) = load(root)?;
            let mut e = Entry::new(&s);
            publish(root, &mut e, &s, Choice::Auto, 1)?;
            let old = e.receipt.clone().unwrap();
            e.topic = "Local revision".into();
            publish_with_swap(root, &mut e, &s, Choice::Auto, 2, |_, path| {
                if collision {
                    fs::write(path, "late edit")?;
                }
                Err(io::ErrorKind::Unsupported.into())
            })?;
            let note = fs::read_to_string(old.path)?;
            if collision {
                assert_eq!(e.phase, Phase::Conflict);
                assert_eq!(note, "late edit");
            } else {
                assert_eq!(e.phase, Phase::Complete);
                assert_eq!(note, render(&e, &s.template, false)?);
            }
            assert_eq!(fs::read_dir(s.export)?.count(), 1);
        }
        Ok(())
    }

    fn failed_refresh(root: &Path) -> Result<(Settings, Entry, PathBuf)> {
        let (s, _) = load(root)?;
        let mut e = Entry::new(&s);
        e.turns.push(Turn {
            text: "First revision".into(),
            ..Default::default()
        });
        publish(root, &mut e, &s, Choice::Auto, 1)?;
        let path = e.receipt.as_ref().unwrap().path.clone();
        fs::rename(&path, root.join("moved.md"))?;
        fs::create_dir(&path)?;
        assert!(publish(root, &mut e, &s, Choice::Auto, 2).is_err());
        e.phase = Phase::Failed;
        e.save(root)?;
        Ok((s, load(root)?.1.remove(0), path))
    }

    #[test]
    fn save_as_new_after_failed_refresh_skips_the_old_destination() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let root = dir.path();
        let (s, mut e, path) = failed_refresh(root)?;
        let original = fs::read(root.join("moved.md"))?;
        publish(root, &mut e, &s, Choice::Copy, 3)?;
        assert!(path.is_dir());
        assert_eq!(fs::read(e.receipt.unwrap().path)?, original);
        assert_eq!(fs::read(root.join("moved.md"))?, original);
        Ok(())
    }

    #[test]
    fn edits_after_a_failed_refresh_reach_the_note() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let root = dir.path();
        let (s, mut e, path) = failed_refresh(root)?;
        fs::remove_dir(&path)?;
        fs::rename(root.join("moved.md"), &path)?;
        e.turns[0].text = "Latest revision".into();
        publish(root, &mut e, &s, Choice::Auto, 3)?;
        assert_eq!(e.phase, Phase::Complete);
        assert!(fs::read_to_string(path)?.contains("Latest revision"));
        assert_eq!(fs::read_dir(s.export)?.count(), 1);
        Ok(())
    }

    #[test]
    fn previewed_recording_slot_is_blank_for_an_undated_import() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let (s, _) = load(dir.path())?;
        let template = "Recorded [{{recorded}}]\n{{transcript}}";
        let sample = Entry::new(&s);
        assert!(
            render(&sample, template, false)?
                .contains(&format!("Recorded [{}]", sample.start.to_rfc3339()))
        );
        let both = "Imported [{{imported}}] Recorded [{{recorded}}]\n{{transcript}}";
        assert!(render(&sample, both, false)?.contains("Imported []"));
        fs::write(&sample.audio, b"fixture")?;
        let imported = Entry::import(&s, sample.audio)?;
        let note = render(&imported, template, false)?;
        assert!(note.contains("Recorded []"));
        assert!(!note.contains("recorded:"));
        Ok(())
    }
}
