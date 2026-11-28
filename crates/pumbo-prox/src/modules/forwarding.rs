//! Forwarding profiles: the mode a login to each server uses.

use std::sync::Arc;

use pumbo_core::forwarding::ForwardingMode;
use pumbo_core::registry::{ModuleError, ModuleRegistry};

use crate::config::Config;
use crate::server::Runtime;

/// The forwarding profiles and the mode of every server.
#[derive(Debug, Clone)]
pub struct Forwarding {
    default: Arc<dyn ForwardingMode>,
}

impl Forwarding {
    pub(super) fn build(reg: &ModuleRegistry, cfg: &Config) -> Result<Self, ModuleError> {
        let mut fwd = cfg.forwarding.rest.clone();
        if cfg.check_only {
            fwd.insert(pumbo_forwarding::modern::NO_CREATE.into(), true.into());
        }
        let default = (reg.forwarding.get(&cfg.forwarding.mode)?)(&fwd)?;
        Ok(Self { default })
    }

    /// The mode a login to `server` uses.
    pub fn of(&self, _server: &str) -> &Arc<dyn ForwardingMode> {
        &self.default
    }

    /// The mode of the `forwarding` section.
    pub fn default_profile(&self) -> &Arc<dyn ForwardingMode> {
        &self.default
    }
}

/// What `check-config` prints about forwarding. Never a secret.
pub fn forwarding_lines(rt: &Runtime) -> Vec<String> {
    let default = rt.modules.forwarding.default_profile();
    vec![format!("forwarding: {}", default.name())]
}

/// The relative secret files of the `forwarding` section, for the check of
/// a moved config.
pub fn forwarding_files(cfg: &Config) -> Vec<String> {
    pumbo_forwarding::files(&cfg.forwarding.mode, &cfg.forwarding.rest)
}
