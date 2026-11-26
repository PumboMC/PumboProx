//! The default config and language files a plugin carries, and how they are kept current.

use std::collections::BTreeMap;
use std::io::Write as _;
use std::path::Path;

use serde_json::Value;

use super::CONFIG_SECTION;

/// Prefix of the sections with language files (`pumbo-lang:lang/pl.yml`).
pub const LANG_SECTION: &str = "pumbo-lang:";

/// Before an instance starts: the default config and language files built
/// into the plugin become `<dir>/config.yml` and `<dir>/lang/<code>.yml`
/// when they are missing (like `saveDefaultConfig` in Paper and the language
/// files of the Pumpkin versions). A copy of what was written goes to
/// `<data>/.generated/` (D-STD-7): a file nobody changed since then follows
/// a new version of the plugin (a config only when none of its values
/// changed); a changed file stays, and options or texts it lacks or still
/// has from the previous version are named in the log. The plugin can write
/// `<data>`, links included, so the copies are reached only through paths
/// that stay inside it (SEC-02); one that does not is skipped with a warning.
pub(crate) fn default_files(id: &str, wasm: &Path, dir: &Path, data: &Path) {
    let Ok(bytes) = std::fs::read(wasm) else {
        return;
    };
    let root = DataDir::open(data)
        .inspect_err(|e| tracing::warn!(plugin = %id, "cannot open {}: {e}", data.display()))
        .ok();
    for payload in wasmparser::Parser::new(0).parse_all(&bytes) {
        let Ok(wasmparser::Payload::CustomSection(s)) = payload else {
            continue;
        };
        let (rel, kind) = if s.name() == CONFIG_SECTION {
            ("config.yml".to_string(), Kind::Config)
        } else if let Some(file) = s.name().strip_prefix(LANG_SECTION).and_then(lang_file) {
            (format!("lang/{file}"), Kind::Lang)
        } else {
            continue;
        };
        let base = Base {
            id,
            root: root.as_ref(),
            rel: Path::new(".generated").join(&rel),
            shown: data.join(".generated").join(&rel),
        };
        default_file(id, &dir.join(&rel), &base, s.data(), kind);
    }
}

/// A plugin's data directory as the plugin itself sees it: paths below it
/// resolve inside it, and `..` or a link leading out is an error.
pub(crate) struct DataDir(std::fs::File);

impl DataDir {
    pub(crate) fn open(dir: &Path) -> std::io::Result<DataDir> {
        cap_primitives::fs::open_ambient_dir(dir, cap_primitives::ambient_authority()).map(DataDir)
    }

    /// A regular file of at most `limit` bytes.
    pub(crate) fn read(&self, rel: &Path, limit: u64) -> std::io::Result<Vec<u8>> {
        use std::io::{Error, Read as _};
        let meta = cap_primitives::fs::stat(&self.0, rel, cap_primitives::fs::FollowSymlinks::Yes)?;
        if !meta.is_file() {
            return Err(Error::other("not a regular file"));
        }
        if meta.len() > limit {
            return Err(Error::other(format!("larger than {limit} bytes")));
        }
        let mut opts = cap_primitives::fs::OpenOptions::new();
        opts.read(true);
        let file = cap_primitives::fs::open(&self.0, rel, &opts)?;
        let mut out = Vec::new();
        file.take(limit).read_to_end(&mut out)?;
        Ok(out)
    }

    /// Creates or replaces `rel` with its parent directories.
    fn write(&self, rel: &Path, bytes: &[u8]) -> std::io::Result<()> {
        let mut dirs: Vec<&Path> = rel.ancestors().skip(1).collect();
        dirs.pop();
        for d in dirs.into_iter().rev() {
            match cap_primitives::fs::create_dir(&self.0, d, &cap_primitives::fs::DirOptions::new())
            {
                Err(e) if e.kind() != std::io::ErrorKind::AlreadyExists => return Err(e),
                _ => {}
            }
        }
        let mut opts = cap_primitives::fs::OpenOptions::new();
        opts.write(true).create(true).truncate(true);
        cap_primitives::fs::open(&self.0, rel, &opts)?.write_all(bytes)
    }
}

/// The copy in `.generated/` of one file the host wrote.
struct Base<'a> {
    id: &'a str,
    root: Option<&'a DataDir>,
    rel: std::path::PathBuf,
    /// The full path, for the log.
    shown: std::path::PathBuf,
}

impl Base<'_> {
    /// None when missing (a file of an older host) or refused.
    fn read(&self) -> Option<String> {
        match self.root?.read(&self.rel, 16 << 20) {
            Ok(b) => Some(String::from_utf8_lossy(&b).into_owned()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
            Err(e) => {
                tracing::warn!(plugin = %self.id, "ignoring {}: {e}", self.shown.display());
                None
            }
        }
    }

    fn write(&self, bytes: &[u8]) {
        let Some(root) = self.root else { return };
        if let Err(e) = root.write(&self.rel, bytes) {
            tracing::warn!(plugin = %self.id, "cannot write {}: {e}", self.shown.display());
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Config,
    Lang,
}

/// `lang/pl.yml` → `pl.yml`: the name of a language file the host writes
/// (the section name comes from the plugin, so no other path).
fn lang_file(path: &str) -> Option<&str> {
    let name = path.rsplit('/').next()?;
    let code = name.strip_suffix(".yml")?;
    let ok = !code.is_empty()
        && code
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-');
    ok.then_some(name)
}

fn default_file(id: &str, path: &Path, base: &Base, template: &[u8], kind: Kind) {
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let created = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)
        .and_then(|mut f| f.write_all(template));
    match created {
        Ok(()) => {
            base.write(template);
            tracing::info!(plugin = %id, "created {}", path.display());
        }
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
            let text = std::fs::read_to_string(path).unwrap_or_default();
            let bytes = template;
            let template = String::from_utf8_lossy(template);
            // What the host wrote last time; none for files of older hosts,
            // whose language files are compared as they are.
            let old = base.read();
            let since = match kind {
                Kind::Lang => Some(old.as_deref().unwrap_or(&text)),
                Kind::Config => old.as_deref(),
            };
            let stale = since
                .map(|o| stale_options(&template, o, &text))
                .unwrap_or_default();
            let unchanged = old.as_deref() == Some(text.as_str());
            if text != template && unchanged && (kind == Kind::Lang || stale.is_empty()) {
                match std::fs::write(path, bytes) {
                    Ok(()) => {
                        base.write(bytes);
                        tracing::info!(
                            plugin = %id,
                            "updated {} to the new built-in {}",
                            path.display(),
                            if kind == Kind::Lang { "texts" } else { "template" }
                        );
                    }
                    Err(e) => tracing::warn!(plugin = %id, "cannot write {}: {e}", path.display()),
                }
                return;
            }
            if text == template && old.as_deref() != Some(&*template) {
                base.write(bytes);
            }
            let (lacks, kept) = match kind {
                Kind::Config => (
                    "options of this version, their defaults apply",
                    "keeps the previous defaults (they apply) for",
                ),
                Kind::Lang => (
                    "texts of this version, the built-in ones apply",
                    "differs from the new built-in texts (delete the file to get them) for",
                ),
            };
            let missing = missing_options(&template, &text);
            if !missing.is_empty() {
                tracing::warn!(
                    plugin = %id,
                    "{} lacks {lacks}: {}",
                    path.display(),
                    missing.join(", ")
                );
            }
            if !stale.is_empty() {
                tracing::warn!(
                    plugin = %id,
                    "{} {kept}: {}",
                    path.display(),
                    stale.join(", ")
                );
            }
        }
        Err(e) => tracing::warn!(plugin = %id, "cannot write {}: {e}", path.display()),
    }
}

/// Dotted names of the options whose built-in value changed from `old` to
/// `template` while `text` still has the old one. Lists are values.
fn stale_options(template: &str, old: &str, text: &str) -> Vec<String> {
    fn leaves(v: &Value, path: &str, out: &mut BTreeMap<String, Value>) {
        match v {
            Value::Object(m) => {
                for (k, v) in m {
                    let full = if path.is_empty() {
                        k.clone()
                    } else {
                        format!("{path}.{k}")
                    };
                    leaves(v, &full, out);
                }
            }
            v => {
                out.insert(path.to_string(), v.clone());
            }
        }
    }
    let read = |t: &str| {
        let mut out = BTreeMap::new();
        if let Ok(v) = pumbo_core::yaml::from_str::<Value>(t) {
            leaves(&v, "", &mut out);
        }
        out
    };
    let (t, o, u) = (read(template), read(old), read(text));
    t.into_iter()
        .filter(|(k, v)| o.get(k).is_some_and(|ov| ov != v && u.get(k) == Some(ov)))
        .map(|(k, _)| k)
        .collect()
}

/// Dotted names of the options of `template` that `text` lacks; a missing
/// section is named once. Lists are values. Text that is not valid YAML
/// gives none: the plugin reports it with the line.
fn missing_options(template: &str, text: &str) -> Vec<String> {
    fn walk(t: &Value, u: &Value, path: &str, out: &mut Vec<String>) {
        let empty = serde_json::Map::new();
        let Value::Object(t) = t else {
            return;
        };
        let u = match u {
            Value::Object(u) => u,
            Value::Null => &empty,
            _ => return,
        };
        for (key, tv) in t {
            let full = if path.is_empty() {
                key.clone()
            } else {
                format!("{path}.{key}")
            };
            match u.get(key) {
                Some(uv) => walk(tv, uv, &full, out),
                None => out.push(full),
            }
        }
    }
    let read = pumbo_core::yaml::from_str::<Value>;
    let (Ok(t), Ok(u)) = (read(template), read(text)) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    walk(&t, &u, "", &mut out);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn language_file_names() {
        assert_eq!(lang_file("lang/pl.yml"), Some("pl.yml"));
        assert_eq!(lang_file("assets/lang/en_us.yml"), Some("en_us.yml"));
        for bad in [
            "../../x.toml",
            "lang/.yml",
            "lang/a.b.yml",
            "..\\x.yml",
            "pl",
        ] {
            assert_eq!(lang_file(bad), None, "{bad}");
        }
    }

    #[test]
    fn missing_options_of_a_newer_version() {
        let template = "# header\na: 1\nb:\n  c: 2 # note\n  d: [x]\ne:\n  f: 3\nlist: [1]\n";
        assert!(missing_options(template, template).is_empty());
        assert_eq!(
            missing_options(template, "a: 5\nb:\n  c: 7\nlist: []\nown: 1\n"),
            ["b.d", "e"]
        );
        assert_eq!(missing_options(template, ""), ["a", "b", "e", "list"]);
        // Broken YAML is the plugin's to report, with the line.
        assert!(missing_options(template, "a: [\n").is_empty());
    }

    #[test]
    fn options_left_at_the_previous_default() {
        let old = "a: 1\nb:\n  c: x\n  d: [1]\ne: 5\n";
        let new = "a: 2\nb:\n  c: y\n  d: [1, 2]\ne: 5\nf: 1\n";
        assert_eq!(stale_options(new, old, old), ["a", "b.c", "b.d"]);
        // Changed by the admin, or gone from the file: not stale.
        assert_eq!(stale_options(new, old, "a: 9\nb:\n  c: x\n"), ["b.c"]);
        assert!(stale_options(new, new, old).is_empty());
        assert!(stale_options(new, "a: [\n", old).is_empty());
    }
}
