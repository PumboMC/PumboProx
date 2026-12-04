//! Tests of loading, merging and checking a config file.

use std::collections::BTreeMap;

use serde::Deserialize;

use super::*;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Mode {
    Fast,
    Safe,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "kebab-case")]
struct Cfg {
    mode: Mode,
    language: String,
    world: World,
    limits: Limits,
    presets: BTreeMap<String, u32>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "kebab-case")]
struct World {
    name: String,
    height: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "kebab-case")]
struct Limits {
    attempts: u32,
    timeout_seconds: u32,
    blocked: Vec<String>,
}

impl Default for Cfg {
    fn default() -> Self {
        let presets = BTreeMap::from([("spam".to_string(), 10)]);
        Self { mode: Mode::Safe, language: "en".into(), world: World::default(), limits: Limits::default(), presets }
    }
}

impl Default for World {
    fn default() -> Self {
        Self { name: "pumbo".into(), height: 512.0 }
    }
}

impl Default for Limits {
    fn default() -> Self {
        Self { attempts: 3, timeout_seconds: 60, blocked: Vec::new() }
    }
}

impl Settings for Cfg {
    const RENAMED_SECTIONS: &'static [(&'static str, &'static str)] = &[("limbo", "world")];
    const REMOVED_OPTIONS: &'static [(&'static str, &'static str)] = &[("world.main-world", "not needed")];
    const FREE_SECTIONS: &'static [&'static str] = &["presets"];

    fn validate(&mut self, c: &mut Check<'_>) {
        c.clamp("limits.attempts", &mut self.limits.attempts, 1, 100);
        c.ensure("world.height", &mut self.world.height, 512.0, |h| h.is_finite() && *h > 0.0);
        c.ensure("language", &mut self.language, "en".into(), |l| !l.trim().is_empty());
    }
}

fn options(w: &[Warning]) -> Vec<String> {
    w.iter().filter_map(|w| w.option.clone()).collect()
}

#[test]
fn empty_file_gives_defaults() {
    let (c, w) = load::<Cfg>("");
    assert!(w.is_empty(), "{w:?}");
    assert_eq!(c, Cfg::default());
}

#[test]
fn bad_values_fall_back_per_option() {
    let text = "mode: weird\nlanguage: pl\nbogus: 1\nlimits:\n  attempts: 0\n  timeout-seconds: x\n  blocked: [a, 2]\nworld:\n  height: -1\n";
    let (c, w) = load::<Cfg>(text);
    assert_eq!(c.mode, Mode::Safe);
    assert_eq!(c.language, "pl");
    assert_eq!(c.limits.attempts, 1);
    assert_eq!(c.limits.timeout_seconds, 60);
    assert!(c.limits.blocked.is_empty());
    assert!((c.world.height - 512.0).abs() < f64::EPSILON);
    let mut names = options(&w);
    names.sort();
    assert_eq!(
        names,
        vec!["bogus", "limits.attempts", "limits.blocked", "limits.timeout-seconds", "mode", "world.height"]
    );
    // every warning names its option and the value used instead
    assert!(w.iter().any(|w| w.message.contains("'limits.attempts'") && w.message.contains("using 1")));
    assert!(w.iter().any(|w| w.message.contains("'mode'") && w.message.contains("\"safe\"")));
}

#[test]
fn yes_no_on_off_are_read_as_true_and_false() {
    #[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
    #[serde(default)]
    struct Switches {
        a: bool,
        b: bool,
        c: bool,
    }
    impl Default for Switches {
        fn default() -> Self {
            Self { a: true, b: false, c: true }
        }
    }
    impl Settings for Switches {}
    let (s, w) = load::<Switches>("a: no\nb: On\nc: maybe\n");
    assert_eq!(s, Switches { a: false, b: true, c: true });
    assert_eq!(options(&w), vec!["a", "b", "c"]);
    assert!(w.iter().all(|w| !w.fatal), "{w:?}");
    assert!(w.iter().any(|w| w.message.contains("'a: no' is read as false")), "{w:?}");
}

#[test]
fn broken_yaml_gives_defaults_and_a_fatal_warning() {
    // `mode` indented by one space, neither under `world` nor at the top
    let (c, w) = load::<Cfg>("world:\n  name: x\n mode: fast\n");
    assert_eq!(c, Cfg::default());
    assert_eq!(w.len(), 1);
    assert!(w[0].option.is_none() && w[0].fatal);
    assert!(w[0].message.contains("line 3, column 2"), "{}", w[0].message);
    let (_, w) = load::<Cfg>("- a\n- b\n");
    assert!(w.len() == 1 && w[0].fatal, "{w:?}");
}

#[test]
fn yaml_1_2_words_stay_text() {
    let (c, w) = load::<Cfg>("language: no\nworld:\n  name: off\n");
    assert!(w.is_empty(), "{w:?}");
    assert_eq!((c.language.as_str(), c.world.name.as_str()), ("no", "off"));
    // ...so they are not booleans either
    let (_, w) = load::<Cfg>("mode: yes\n");
    assert_eq!(options(&w), vec!["mode"]);
}

#[test]
fn unknown_options_get_a_hint() {
    // a typo, and an option indented under the wrong section
    let (_, w) = load::<Cfg>("languag: pl\nattempts: 5\nzzz: 1\n");
    let messages: Vec<&str> = w.iter().map(|w| w.message.as_str()).collect();
    assert!(messages.contains(&"unknown option 'languag' ignored (did you mean 'language'?)"), "{messages:?}");
    assert!(messages.contains(&"unknown option 'attempts' ignored (did you mean 'limits.attempts'?)"), "{messages:?}");
    assert!(messages.contains(&"unknown option 'zzz' ignored"), "{messages:?}");
}

#[test]
fn integer_for_float_and_negative_for_unsigned() {
    let (c, w) = load::<Cfg>("world:\n  height: 600\nlimits:\n  timeout-seconds: -5\n");
    assert!((c.world.height - 600.0).abs() < f64::EPSILON);
    assert_eq!(c.limits.timeout_seconds, 60);
    assert_eq!(options(&w), vec!["limits.timeout-seconds"]);
}

#[test]
fn section_given_as_value() {
    let (c, w) = load::<Cfg>("world: 5\n");
    assert_eq!(c.world, World::default());
    assert_eq!(options(&w), vec!["world"]);
}

#[test]
fn renamed_section_and_removed_option() {
    let (c, w) = load::<Cfg>("limbo:\n  name: old\n  main-world: x\n");
    assert_eq!(c.world.name, "old");
    assert_eq!(w.len(), 1);
    assert!(w[0].message.contains("world.main-world") && w[0].message.contains("no longer used"), "{w:?}");
    // the new name wins when both are present
    let (c, w) = load::<Cfg>("limbo:\n  name: old\nworld:\n  height: 100\n");
    assert!(w.is_empty(), "{w:?}");
    assert_eq!(c.world.name, "pumbo");
    assert!((c.world.height - 100.0).abs() < f64::EPSILON);
}

#[test]
fn free_sections_take_user_keys() {
    let (c, w) = load::<Cfg>("presets:\n  hacking: 30\n  bad: x\n");
    assert_eq!(c.presets.get("hacking"), Some(&30));
    assert_eq!(c.presets.get("spam"), Some(&10));
    assert!(!c.presets.contains_key("bad"));
    assert_eq!(options(&w), vec!["presets.bad"]);
    let (c, _) = load::<Cfg>("presets:\n  spam: 5\n");
    assert_eq!(c.presets.get("spam"), Some(&5));
}

#[test]
fn check_helpers() {
    let mut w = Vec::new();
    let mut c = Check::new(&mut w);
    let mut x = f64::NAN;
    c.clamp("x", &mut x, 1.0, 2.0);
    let mut y = 50u32;
    c.clamp("y", &mut y, 1, 10);
    c.warn("z", "note");
    assert!((x - 1.0).abs() < f64::EPSILON);
    assert_eq!(y, 10);
    assert_eq!(options(&w), vec!["x", "y", "z"]);
}

#[test]
fn read_or_create_writes_the_template() {
    let dir = std::env::temp_dir().join(format!("pumbo-common-cfg-{}", std::process::id()));
    let path = dir.join("sub").join("config.yml");
    let path = path.to_str().unwrap();
    let (text, w) = read_or_create(path, "a: 1\n");
    assert_eq!(text, "a: 1\n");
    assert!(w.is_empty());
    std::fs::write(path, "a: 2\n").unwrap();
    assert_eq!(read_or_create(path, "a: 1\n").0, "a: 2\n");
    let _ = std::fs::remove_dir_all(&dir);
}

/// A plugin data folder with `lang/en.yml` written by a version whose
/// texts were `old`.
fn installed(name: &str, old: &str) -> (std::path::PathBuf, String) {
    let (dir, _) = start_dirs(name);
    let path = dir.join("lang/en.yml").to_str().unwrap().to_string();
    let (text, w) = read_or_create(&path, old);
    assert!(text == old && w.is_empty(), "{w:?}");
    (dir, path)
}

const OLD: &str = "prefix: \"&#f28c28PumboX &8» \"\nbye: \"Do not move\"\n";
const NEW: &str = "prefix: \"&#f28c28Pumbo&#ffff55X &8» \"\nbye: \"Don't move\"\nhello: \"Hi\"\n";

#[test]
fn untouched_lang_file_follows_update() {
    let (dir, path) = installed("lang-update", OLD);
    let (text, w) = read_or_create(&path, NEW);
    assert_eq!(text, NEW);
    assert_eq!(std::fs::read_to_string(&path).unwrap(), NEW);
    assert!(w.len() == 1 && w[0].message.contains("updated") && !w[0].fatal, "{w:?}");
    // the next start finds nothing to do
    assert!(read_or_create(&path, NEW).1.is_empty());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn edited_lang_file_follows_line_by_line() {
    let (dir, path) = installed("lang-edited", OLD);
    let edited = "prefix: \"&#f28c28PumboX &8» \"\nbye: \"Stay still\"\n";
    std::fs::write(&path, edited).unwrap();
    let (text, w) = read_or_create(&path, NEW);
    // `prefix` still had the old built-in text, `bye` is the admin's own
    let merged = "prefix: \"&#f28c28Pumbo&#ffff55X &8» \"\nbye: \"Stay still\"\nhello: \"Hi\"\n";
    assert_eq!(text, merged);
    assert_eq!(std::fs::read_to_string(&path).unwrap(), merged);
    assert!(w.len() == 1 && w[0].message.contains("line by line"), "{w:?}");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn released_file_without_copy_follows_update() {
    assert_eq!(fnv("a"), 0xaf63_dc4c_8601_ec8c);
    let (dir, _) = start_dirs("lang-released");
    let path = dir.join("lang/en.yml").to_str().unwrap().to_string();
    std::fs::create_dir_all(dir.join("lang")).unwrap();
    std::fs::write(&path, OLD).unwrap();
    let (text, w) = read_or_create_known(&path, NEW, &[fnv(OLD)]);
    assert!(text == NEW && w.len() == 1 && w[0].message.contains("updated"), "{w:?}");
    assert_eq!(std::fs::read_to_string(dir.join("lang/.generated/en.yml")).unwrap(), NEW);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn unknown_file_without_copy_is_compared_from_now_on() {
    let (dir, _) = start_dirs("lang-unknown");
    let path = dir.join("lang/en.yml").to_str().unwrap().to_string();
    std::fs::create_dir_all(dir.join("lang")).unwrap();
    let own = "prefix: \"[X] \"\nbye: \"Don't move\"\nhello: \"Hi\"\n";
    std::fs::write(&path, own).unwrap();
    // the admin's own texts are not listed
    let (text, w) = read_or_create_known(&path, NEW, &[fnv(OLD)]);
    assert!(text == own && w.is_empty(), "{w:?}");
    // from now on a line with the built-in text follows the next version
    let newer = NEW.replace("Don't move", "Stand still");
    let (text, w) = read_or_create_known(&path, &newer, &[fnv(OLD)]);
    assert!(text == own.replace("Don't move", "Stand still") && w.len() == 1, "{w:?}");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn deleted_lang_file_returns() {
    let (dir, path) = installed("lang-deleted", OLD);
    std::fs::remove_file(&path).unwrap();
    let (text, w) = read_or_create(&path, NEW);
    assert!(text == NEW && w.is_empty(), "{w:?}");
    assert_eq!(std::fs::read_to_string(&path).unwrap(), NEW);
    // and counts as untouched for the version after
    let newer = format!("{NEW}extra: \"x\"\n");
    assert_eq!(read_or_create(&path, &newer).0, newer);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn untouched_config_keeps_changed_defaults() {
    let (dir, _) = start_dirs("cfg-update");
    let path = dir.join("config.yml").to_str().unwrap().to_string();
    read_or_create(&path, "a: 1\n");
    // only an option added: the file follows
    assert_eq!(read_or_create(&path, "a: 1\nb: 2\n").0, "a: 1\nb: 2\n");
    // a default changed: the old value stays in force
    let (text, w) = read_or_create(&path, "a: 5\nb: 2\n");
    assert_eq!(text, "a: 1\nb: 2\n");
    assert!(w.len() == 1 && w[0].message.ends_with("keeps the previous defaults (they apply) for: a"), "{w:?}");
    // a config from before the copy existed is never replaced
    std::fs::remove_dir_all(dir.join(".generated")).unwrap();
    let (text, w) = read_or_create(&path, "a: 1\nb: 2\nc: 3\n");
    assert_eq!(text, "a: 1\nb: 2\n");
    assert!(w.len() == 1 && w[0].message.ends_with("lacks options of this version, their defaults apply: c"));
    let _ = std::fs::remove_dir_all(&dir);
}

fn commands(yaml: &str) -> Commands {
    #[derive(Debug, Default, PartialEq, Serialize, Deserialize)]
    #[serde(default, rename_all = "kebab-case")]
    struct C {
        commands: Commands,
    }
    impl Settings for C {
        fn validate(&mut self, check: &mut Check<'_>) {
            self.commands.validate(check);
        }
    }
    let (c, w) = load::<C>(yaml);
    assert!(w.is_empty(), "{w:?}");
    c.commands
}

#[test]
fn aliases_come_from_config() {
    let c = commands("commands:\n  aliases: [/Perms, p, perms, pumboperms]\n  disabled: [Editor]\n");
    assert_eq!(c.aliases_to_register("pumboperms", |_| None).0, vec!["perms", "p"]);
    assert_eq!(c.disabled, vec!["editor"]);
    let mut bad = Commands { aliases: vec!["two words".into(), "ok".into()], disabled: Vec::new() };
    let mut w = Vec::new();
    bad.validate(&mut Check::new(&mut w));
    assert_eq!((bad.aliases, options(&w)), (vec!["ok".to_string()], vec!["commands.aliases".to_string()]));
}

#[test]
fn cleared_alias_list_registers_only_full_name() {
    let c = commands("commands:\n  aliases: []\n");
    let (aliases, w) = c.aliases_to_register("pumboperms", |_| None);
    assert!(aliases.is_empty() && w.is_empty(), "{aliases:?} {w:?}");
}

#[test]
fn taken_alias_is_skipped_with_warning() {
    let c = commands("commands:\n  aliases: [pp, ban]\n");
    let (aliases, w) = c.aliases_to_register("pumboperms", |a| (a == "ban").then(|| "Pumpkin".to_string()));
    assert_eq!(aliases, vec!["pp"]);
    assert_eq!(w.len(), 1);
    assert_eq!(w[0].message, "/ban belongs to Pumpkin, not registered; /pumboperms works");
}

#[test]
fn old_toml_files_are_reported() {
    let dir = std::env::temp_dir().join(format!("pumbo-common-old-{}", std::process::id()));
    std::fs::create_dir_all(dir.join("lang")).unwrap();
    let d = dir.to_str().unwrap();
    assert!(old_files(d).is_empty());
    std::fs::write(dir.join("config.toml"), "").unwrap();
    std::fs::write(dir.join("lang/pl.toml"), "").unwrap();
    std::fs::write(dir.join("lang/pl.yml"), "").unwrap();
    let w: Vec<String> = old_files(d).into_iter().map(|w| w.message).collect();
    assert_eq!(
        w,
        vec![
            "found config.toml, this version reads config.yml - convert it (see README)",
            "found lang/pl.toml, this version reads lang/pl.yml - convert it (see README)",
        ]
    );
    for f in ["config.toml", "lang/pl.toml", "lang/pl.yml"] {
        let _ = std::fs::remove_file(dir.join(f));
    }
    let _ = std::fs::remove_dir(dir.join("lang"));
    let _ = std::fs::remove_dir(&dir);
}

fn start_dirs(name: &str) -> (std::path::PathBuf, String) {
    let dir = std::env::temp_dir().join(format!("pumbo-common-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let d = dir.to_str().unwrap().to_string();
    (dir, d)
}

#[test]
fn fatal_config_at_start_uses_last_good_copy() {
    let (dir, d) = start_dirs("last-good");
    std::fs::write(dir.join("config.yml"), "language: pl\n").unwrap();
    let (c, w) = load_with_last_good::<Cfg>(&d, &d).unwrap();
    assert!(w.is_empty(), "{w:?}");
    assert_eq!(c.language, "pl");
    assert_eq!(std::fs::read_to_string(dir.join(LAST_GOOD)).unwrap(), "language: pl\n");
    std::fs::write(dir.join("config.yml"), "language: [pl\n").unwrap();
    let (c, w) = load_with_last_good::<Cfg>(&d, &d).unwrap();
    assert_eq!(c.language, "pl", "the copy, not the defaults");
    assert!(w.first().is_some_and(|w| w.fatal && w.message.contains(LAST_GOOD)), "{w:?}");
    assert_eq!(std::fs::read_to_string(dir.join(LAST_GOOD)).unwrap(), "language: pl\n", "copy kept");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn fatal_config_without_copy_refuses_start() {
    let (dir, d) = start_dirs("no-copy");
    std::fs::write(dir.join("config.yml"), "language: [pl\n").unwrap();
    let err = load_with_last_good::<Cfg>(&d, &d).unwrap_err();
    assert!(err.contains("not valid YAML") && err.contains(LAST_GOOD), "{err}");
    // No file at all is the defaults, not an error.
    std::fs::remove_file(dir.join("config.yml")).unwrap();
    let (c, w) = load_with_last_good::<Cfg>(&d, &d).unwrap();
    assert!(w.is_empty() && c == Cfg::default(), "{w:?}");
    let _ = std::fs::remove_dir_all(&dir);
}
