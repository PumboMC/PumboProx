//! Modules that forward the player's identity to the backend.

pub mod modern;
pub mod none;

use pumbo_core::registry::{ModuleConfig, ModuleError, ModuleRegistry};

/// Whether `name` can name a forwarding profile: lower-case letters, digits
/// and `-`, 1 to 32 of them. The name goes into a file name.
pub fn is_profile_name(name: &str) -> bool {
    (1..=32).contains(&name.len())
        && name
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

/// The relative files a section of `mode` reads, for the proxy's check of a
/// config that moved to another directory.
pub fn files(mode: &str, cfg: &ModuleConfig) -> Vec<String> {
    match mode {
        modern::NAME => modern::secret_file(cfg).into_iter().collect(),
        _ => Vec::new(),
    }
}

pub fn register(reg: &mut ModuleRegistry) -> Result<(), ModuleError> {
    reg.forwarding.register(modern::NAME, modern::factory)?;
    reg.forwarding.register(none::NAME, none::factory)?;
    Ok(())
}
