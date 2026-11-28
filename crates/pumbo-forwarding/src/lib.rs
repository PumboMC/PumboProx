//! Modules that forward the player's identity to the backend.

pub mod modern;
pub mod none;

use pumbo_core::registry::{ModuleConfig, ModuleError, ModuleRegistry};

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
