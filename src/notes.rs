use crate::{
    engine::paragraphs,
    library::{Entry, Phase, Settings, clock},
};
use anyhow::{Result, ensure};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    io::Write,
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
pub fn publish(root: &Path, e: &mut Entry, s: &Settings, choice: Choice, now: i64) -> Result<()> {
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
    let mut temp = tempfile::NamedTempFile::new_in(folder)?;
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
            hash: digest,
        });
        e.save(root)?;
        if external(&r.path)?.as_ref() != Some(&expected) {
            e.phase = Phase::Conflict;
            e.publishing = None;
            return e.save(root);
        }
        temp.persist(r.path)?;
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
