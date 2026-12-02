//! The `colors:` section of a plugin's config: the server's own colours for
//! the plugin's chat look.

use serde::{Deserialize, Serialize};

use crate::config::Check;
use crate::text::Color;

use super::Palette;

/// The four colours of a plugin's [`Palette`] as `#rrggbb`; an empty value
/// keeps the built-in colour. The colours of punishments in PumboBans are not
/// here: they say which punishment it is.
///
/// ```yaml
/// colors:
///   brackets: ""
///   dark: "#4d8dff"
///   light: ""
///   labels: ""
/// ```
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "kebab-case")]
pub struct Colors {
    /// The brackets of the tag.
    pub brackets: String,
    /// The first letter of the tag, the left half of bars, active arrows,
    /// meters.
    pub dark: String,
    /// The second letter of the tag, the name, command words, titles, the
    /// right half of bars.
    pub light: String,
    /// Labels of fields.
    pub labels: String,
}

/// `#rrggbb` (the `#` may be left out) as `0xRRGGBB`.
fn hex(value: &str) -> Option<u32> {
    let digits = value.trim().trim_start_matches('#');
    if digits.len() != 6 || !digits.chars().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    u32::from_str_radix(digits, 16).ok()
}

impl Colors {
    /// A value that is not a colour like `#4d8dff` is dropped with a warning
    /// naming the option; the built-in colour stays.
    pub fn validate(&mut self, check: &mut Check<'_>) {
        for (key, value) in [
            ("brackets", &mut self.brackets),
            ("dark", &mut self.dark),
            ("light", &mut self.light),
            ("labels", &mut self.labels),
        ] {
            if !value.trim().is_empty() && hex(value).is_none() {
                let option = format!("colors.{key}");
                check.warn(
                    &option,
                    format!("'{value}' in '{option}' is not a colour like #4d8dff, using the built-in one"),
                );
                value.clear();
            }
        }
    }

    /// `builtin` with the colours set here in place of its own.
    pub fn palette(&self, builtin: Palette) -> Palette {
        let pick = |value: &str, own: Color| hex(value).map_or(own, Color::Rgb);
        Palette {
            brackets: pick(&self.brackets, builtin.brackets),
            dark: pick(&self.dark, builtin.dark),
            light: pick(&self.light, builtin.light),
            labels: pick(&self.labels, builtin.labels),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::{self, Settings};
    use crate::ui::AUTH;

    #[derive(Debug, Default, PartialEq, Serialize, Deserialize)]
    #[serde(default, rename_all = "kebab-case")]
    struct Cfg {
        colors: Colors,
    }

    impl Settings for Cfg {
        fn validate(&mut self, check: &mut Check<'_>) {
            self.colors.validate(check);
        }
    }

    #[test]
    fn colours_from_the_config() {
        let (cfg, w) = config::load::<Cfg>(
            "colors:\n  brackets: \"#112233\"\n  dark: \"#445566\"\n  light: \"778899\"\n  labels: \"#AABBCC\"\n",
        );
        assert!(w.is_empty(), "{w:?}");
        let p = cfg.colors.palette(AUTH.palette);
        assert_eq!(
            (p.brackets, p.dark, p.light, p.labels),
            (Color::Rgb(0x112233), Color::Rgb(0x445566), Color::Rgb(0x778899), Color::Rgb(0xAABBCC))
        );
        // empty or missing: the built-in colours
        let (cfg, w) = config::load::<Cfg>("colors:\n  dark: \"\"\n");
        assert!(w.is_empty(), "{w:?}");
        assert_eq!(cfg.colors.palette(AUTH.palette), AUTH.palette);
        assert_eq!(config::load::<Cfg>("").0.colors.palette(AUTH.palette), AUTH.palette);
        // a wrong value: a warning with the option, the built-in colour
        let (cfg, w) = config::load::<Cfg>("colors:\n  light: blue\n  labels: \"#12345\"\n");
        assert_eq!(w.len(), 2, "{w:?}");
        assert!(w[0].to_string().contains("colors.light"), "{}", w[0]);
        assert!(w[1].to_string().contains("colors.labels"), "{}", w[1]);
        assert_eq!(cfg.colors.palette(AUTH.palette), AUTH.palette);
    }
}
