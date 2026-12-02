//! Message files follow a new version line by line.
//!
//! A message file the admin changed keeps every change, and the rest follows
//! the new built-in texts: a line that still has the previous built-in text
//! gets the new one, a key of the new version is added at the end, and a line
//! of a key the new version dropped goes when nobody changed it. Comments,
//! blank lines and the order stay. A file with a text over several lines is
//! left as it is (the warnings name what it lacks).

use std::collections::{HashMap, HashSet};
use std::path::Path;

use serde_json::Value;

use crate::config::{Warning, parse_yaml};

/// One line of a message file.
enum Entry<'a> {
    /// A comment or a blank line.
    Other(&'a str),
    /// `key: text`.
    Pair(String, Value, &'a str),
}

/// The lines of `text`, or `None` when one is neither a comment, a blank
/// line nor `key: text` on its own.
fn lines(text: &str) -> Option<Vec<Entry<'_>>> {
    text.lines()
        .map(|line| {
            let trimmed = line.trim();
            if trimmed.is_empty() || trimmed.starts_with('#') {
                return Some(Entry::Other(line));
            }
            if line.starts_with(char::is_whitespace) {
                return None;
            }
            match parse_yaml(line).ok()? {
                Value::Object(map) if map.len() == 1 => {
                    let (key, value) = map.into_iter().next()?;
                    (!value.is_object() && !value.is_array()).then_some(Entry::Pair(key, value, line))
                }
                _ => None,
            }
        })
        .collect()
}

/// Merges the admin's `text` (a message file at `path`) with the new
/// `template`, given `old`, the template the file was written from. Writes the
/// merged file, keeps the admin's file as `.generated/<name>.old` first and
/// the new template as `.generated/<name>`. `None` when nothing changes or a
/// file cannot be read line by line; the caller then keeps the file.
pub(crate) fn follow(path: &str, text: &str, old: &str, template: &str) -> Option<(String, Vec<Warning>)> {
    let (user, old, new) = (lines(text)?, lines(old)?, lines(template)?);
    let old: HashMap<String, Value> = old
        .into_iter()
        .filter_map(|e| match e {
            Entry::Pair(k, v, _) => Some((k, v)),
            Entry::Other(_) => None,
        })
        .collect();
    let new_pairs: Vec<(String, Value, &str)> = new
        .into_iter()
        .filter_map(|e| match e {
            Entry::Pair(k, v, raw) => Some((k, v, raw)),
            Entry::Other(_) => None,
        })
        .collect();
    let by_key: HashMap<&str, (&Value, &str)> = new_pairs.iter().map(|(k, v, raw)| (k.as_str(), (v, *raw))).collect();
    let (mut out, mut seen) = (Vec::new(), HashSet::new());
    let (mut updated, mut removed) = (0, 0);
    for entry in &user {
        match entry {
            Entry::Other(line) => out.push(line.to_string()),
            Entry::Pair(key, value, line) => {
                seen.insert(key.as_str());
                let untouched = old.get(key) == Some(value);
                match by_key.get(key.as_str()) {
                    Some((new_value, raw)) if untouched && *new_value != value => {
                        out.push(raw.to_string());
                        updated += 1;
                    }
                    None if untouched => removed += 1,
                    _ => out.push(line.to_string()),
                }
            }
        }
    }
    let mut added = 0;
    for (key, _, raw) in &new_pairs {
        if !seen.contains(key.as_str()) {
            out.push(raw.to_string());
            added += 1;
        }
    }
    if updated + added + removed == 0 {
        return None;
    }
    let mut merged = out.join("\n");
    merged.push('\n');
    let file = Path::new(path);
    let dir = file.parent().unwrap_or(Path::new("")).join(".generated");
    let name = file.file_name().unwrap_or_default().to_string_lossy().to_string();
    let written = std::fs::create_dir_all(&dir)
        .and_then(|()| std::fs::write(dir.join(format!("{name}.old")), text))
        .and_then(|()| std::fs::write(file, &merged))
        .and_then(|()| std::fs::write(dir.join(&name), template));
    let note = match written {
        Ok(()) => format!(
            "updated {path} line by line (texts that follow the new version: {updated}, added: {added}, \
             removed: {removed}); your own texts stay, the file before is .generated/{name}.old"
        ),
        Err(e) => return Some((text.to_string(), vec![Warning::new(None, format!("cannot write {path}: {e}"))])),
    };
    Some((merged, vec![Warning::new(None, note)]))
}

#[cfg(test)]
mod tests {
    use crate::config::read_or_create;

    const OLD: &str = "# PumboTest messages\n\
        prefix: \"&#f28c28PumboTest &8» \"\n\
        hello: Hello {0}.\n\
        bye: Bye.\n\
        gone: An old text.\n\
        gone-changed: Another old text.\n";
    const NEW: &str = "# PumboTest messages\n\
        prefix: \"\"\n\
        hello: \"Hello, {0}.\"\n\
        bye: See you.\n\
        fresh: A new text.\n";

    fn dir(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("pumbo-common-follow-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("lang")).unwrap();
        dir
    }

    #[test]
    fn a_changed_file_follows_line_by_line() {
        let dir = dir("changed");
        let path = dir.join("lang/en.yml");
        let path = path.to_str().unwrap();
        // the plugin wrote the old version, the admin changed two lines
        let (_, w) = read_or_create(path, OLD);
        assert!(w.is_empty(), "{w:?}");
        let edited = OLD
            .replace("bye: Bye.", "# our own goodbye\nbye: Bye, see you soon!")
            .replace("Another old text.", "Kept.");
        std::fs::write(path, &edited).unwrap();
        let (text, w) = read_or_create(path, NEW);
        assert_eq!(
            text,
            "# PumboTest messages\n\
             prefix: \"\"\n\
             hello: \"Hello, {0}.\"\n\
             # our own goodbye\n\
             bye: Bye, see you soon!\n\
             gone-changed: Kept.\n\
             fresh: A new text.\n"
        );
        assert_eq!(w.len(), 1, "{w:?}");
        let note = w[0].to_string();
        assert!(note.contains("follow the new version: 2, added: 1, removed: 1"), "{note}");
        assert_eq!(std::fs::read_to_string(path).unwrap(), text);
        assert_eq!(std::fs::read_to_string(dir.join("lang/.generated/en.yml.old")).unwrap(), edited);
        assert_eq!(std::fs::read_to_string(dir.join("lang/.generated/en.yml")).unwrap(), NEW);
        // a second start changes nothing
        let (again, w) = read_or_create(path, NEW);
        assert_eq!(again, text);
        assert!(w.iter().all(|w| !w.to_string().contains("line by line")), "{w:?}");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_text_over_several_lines_stays_as_it_is() {
        let dir = dir("multi");
        let path = dir.join("lang/en.yml");
        let path = path.to_str().unwrap();
        read_or_create(path, OLD);
        let edited = OLD.replace("bye: Bye.", "bye: |\n  Bye,\n  see you.");
        std::fs::write(path, &edited).unwrap();
        let (text, w) = read_or_create(path, NEW);
        assert_eq!(text, edited);
        assert!(!w.is_empty() && w.iter().all(|w| !w.to_string().contains("line by line")), "{w:?}");
        assert!(!dir.join("lang/.generated/en.yml.old").exists());
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
