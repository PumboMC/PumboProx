//! The command tree, with argument parsers as the client has them.

use crate::Ctx;
use crate::version::V1_21_6;
use crate::wire::{Get, Put, copy_str, copy_var_int};

// ---------------------------------------------------------------- commands

const FLAG_ARGUMENT: u8 = 2;
const FLAG_REDIRECT: u8 = 8;
const FLAG_SUGGESTIONS: u8 = 16;
/// New in 1.21.6.
const FLAG_RESTRICTED: u8 = 32;

/// Bytes of an argument parser's properties.
fn parser_properties<'a>(parser: &str, r: &mut &'a [u8]) -> Option<&'a [u8]> {
    let start = *r;
    match parser {
        "brigadier:float" | "brigadier:integer" | "brigadier:double" | "brigadier:long" => {
            let flags = r.get_u8()?;
            let size = if parser.ends_with("float") || parser.ends_with("integer") {
                4
            } else {
                8
            };
            r.bytes(size * (usize::from(flags & 1) + usize::from((flags >> 1) & 1)))?;
        }
        "brigadier:string" => {
            r.get_var_int()?;
        }
        "entity" | "score_holder" => {
            r.get_u8()?;
        }
        "time" => {
            r.get_i32()?;
        }
        "resource_or_tag"
        | "resource_or_tag_key"
        | "resource"
        | "resource_key"
        | "resource_selector" => {
            r.get_str()?;
        }
        _ => {}
    }
    start.get(..start.len() - r.len())
}

/// `commands`: argument parsers as the client's; parsers it lacks become
/// quotable strings (ported, see NOTICE).
pub(super) fn commands(ctx: &mut Ctx<'_>, mut r: &[u8]) -> Option<Vec<u8>> {
    let client = ctx.client();
    let parsers = ctx.t.registry("command_argument_type")?;
    let server_parsers = ctx.t.server.registry("command_argument_type");
    let string = ctx
        .t
        .client
        .registry("command_argument_type")
        .iter()
        .position(|n| n == "brigadier:string");
    let mut out = Vec::with_capacity(r.len());
    let n = r.get_len()?;
    out.put_len(n);
    for _ in 0..n {
        let mut flags = r.get_u8()?;
        if client < V1_21_6 {
            flags &= !FLAG_RESTRICTED;
        }
        out.put_u8(flags);
        let children = r.get_len()?;
        out.put_len(children);
        for _ in 0..children {
            copy_var_int(&mut r, &mut out)?;
        }
        if flags & FLAG_REDIRECT != 0 {
            copy_var_int(&mut r, &mut out)?;
        }
        if flags & 3 != 0 {
            copy_str(&mut r, &mut out)?;
        }
        if flags & 3 == FLAG_ARGUMENT {
            let id = r.get_var_int()?;
            let name = server_parsers.get(usize::try_from(id).ok()?)?;
            let name = name.strip_prefix("minecraft:").unwrap_or(name);
            let props = parser_properties(name, &mut r)?;
            match parsers.get(id) {
                Some(client_id) => {
                    out.put_var_int(client_id);
                    out.put_slice(props);
                }
                None => {
                    out.put_var_int(i32::try_from(string?).ok()?);
                    out.put_var_int(1);
                }
            }
        }
        if flags & FLAG_SUGGESTIONS != 0 {
            copy_str(&mut r, &mut out)?;
        }
    }
    copy_var_int(&mut r, &mut out)?;
    Some(out)
}
