//! Machine-readable plugin descriptions (plan §6.6.5): declared metrics in
//! Prometheus text, config validation and redaction, the description as
//! JSON for `pumboprox describe`, and the umbrella command `/pumbo`.

use pumbo_text::Component;

use crate::HostInner;
use crate::commands::CommandOutcome;
use crate::wit::types::Text;

mod describe;
mod help;
mod proxy;
mod umbrella;

pub(crate) use describe::Metrics;
pub use describe::description_json;
pub use help::{HELP_PER_PAGE, HelpEntry, HelpHeader, help_page, pad};
pub(crate) use proxy::{proxy_admin, proxy_command};
pub(crate) use umbrella::{umbrella, umbrella_manifest};

/// Standard subcommands every plugin with a short name has.
pub const STANDARD: &[&str] = &["reload", "version", "debug"];

/// Colours of the Pumbo plugins (`pumbo_common::style`): name and commands.
const BRAND: &str = "#F28C28";
const COMMAND: &str = "#FFC27A";

/// `/prox debug perms check`: the extra rule of `pumbo.proxy.op`.
fn op_rule(node: &str) -> &'static str {
    if node.eq_ignore_ascii_case("pumbo.proxy.op") {
        ", and only for an operator"
    } else {
        ""
    }
}

fn reply(host: &HostInner, lines: Vec<String>) -> CommandOutcome {
    CommandOutcome::Reply(lines.iter().map(|l| host.message(l)).collect())
}

fn text_of(host: &HostInner, t: &Text) -> Component {
    crate::text::component(host, t, None, None)
}
