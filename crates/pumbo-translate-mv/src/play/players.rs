//! The player list and teams.

use crate::version::{V1_21_2, V1_21_4, eras};
use crate::wire::{Get, Put, copy, copy_bool, copy_str, copy_var_int};
use crate::{Ctx, nbt};

// ---------------------------------------------------------------- players and teams

const ACTION_ADD: u8 = 0x01;
const ACTION_CHAT: u8 = 0x02;
const ACTION_GAME_MODE: u8 = 0x04;
const ACTION_LISTED: u8 = 0x08;
const ACTION_LATENCY: u8 = 0x10;
const ACTION_DISPLAY_NAME: u8 = 0x20;
const ACTION_LIST_ORDER: u8 = 0x40;
const ACTION_HAT: u8 = 0x80;

/// `player_info_update`: the list order (1.21.2+) and hat (1.21.4+) actions
/// are dropped for clients without them. Added profiles are remembered for
/// spawns that come before them (see `Translator::hold`).
pub(super) fn player_info_update(ctx: &mut Ctx<'_>, mut r: &[u8]) -> Option<Vec<u8>> {
    let client = ctx.client();
    let mut keep = 0xFFu8;
    if client < V1_21_2 {
        keep &= !ACTION_LIST_ORDER;
    }
    if client < V1_21_4 {
        keep &= !ACTION_HAT;
    }
    let actions = r.get_u8()?;
    let mut out = Vec::with_capacity(r.len() + 1);
    out.put_u8(actions & keep);
    let n = r.get_len()?;
    out.put_len(n);
    for _ in 0..n {
        let uuid: [u8; 16] = r.array()?;
        out.put_slice(&uuid);
        if actions & ACTION_ADD != 0 {
            ctx.s.players.insert(uuid);
            ctx.s.waiting.retain(|w| *w != uuid);
            copy_str(&mut r, &mut out)?;
            let props = r.get_len()?;
            out.put_len(props);
            for _ in 0..props {
                copy_str(&mut r, &mut out)?;
                copy_str(&mut r, &mut out)?;
                if copy_bool(&mut r, &mut out)? {
                    copy_str(&mut r, &mut out)?;
                }
            }
        }
        if actions & ACTION_CHAT != 0 && copy_bool(&mut r, &mut out)? {
            copy(&mut r, 24, &mut out)?;
            for _ in 0..2 {
                let len = r.get_len()?;
                out.put_len(len);
                copy(&mut r, len, &mut out)?;
            }
        }
        if actions & ACTION_GAME_MODE != 0 {
            copy_var_int(&mut r, &mut out)?;
        }
        if actions & ACTION_LISTED != 0 {
            copy(&mut r, 1, &mut out)?;
        }
        if actions & ACTION_LATENCY != 0 {
            copy_var_int(&mut r, &mut out)?;
        }
        if actions & ACTION_DISPLAY_NAME != 0 {
            nbt::opt_text(client, &mut r, &mut out)?;
        }
        if actions & ACTION_LIST_ORDER != 0 {
            let order = r.get_var_int()?;
            if keep & ACTION_LIST_ORDER != 0 {
                out.put_var_int(order);
            }
        }
        if actions & ACTION_HAT != 0 {
            let hat = r.get_bool()?;
            if keep & ACTION_HAT != 0 {
                out.put_bool(hat);
            }
        }
    }
    Some(out)
}

/// `player_info_remove`: forgotten profiles; the payload is unchanged.
pub(super) fn player_info_remove(ctx: &mut Ctx<'_>, payload: &[u8]) -> Option<Vec<u8>> {
    let mut r = payload;
    for _ in 0..r.get_len()? {
        let uuid: [u8; 16] = r.array()?;
        ctx.s.players.remove(&uuid);
    }
    Some(payload.to_vec())
}

eras! {
    enum TeamFormat {
        /// Rules as strings.
        V1_21 = V1_21,
        /// Rules as IDs.
        V1_21_5 = V1_21_5,
        /// Prefix and suffix before the rules, optional color, flags last; same as the server.
        V26_2 = V26_2,
    }
}

const VISIBILITY: [&str; 4] = ["always", "never", "hideForOtherTeams", "hideForOwnTeam"];
const COLLISION: [&str; 4] = ["always", "never", "pushOtherTeams", "pushOwnTeam"];
/// `ChatFormatting.RESET`, the color of a team without one.
const RESET: i32 = 21;

pub(super) fn set_player_team(ctx: &mut Ctx<'_>, mut r: &[u8]) -> Option<Vec<u8>> {
    let format = TeamFormat::of(ctx.client());
    if format == TeamFormat::V26_2 {
        return Some(r.to_vec());
    }
    let mut out = Vec::with_capacity(r.len() + 16);
    copy_str(&mut r, &mut out)?;
    let method = r.get_i8()?;
    out.put_i8(method);
    if method == 0 || method == 2 {
        let display = nbt::split(&mut r)?;
        let prefix = nbt::split(&mut r)?;
        let suffix = nbt::split(&mut r)?;
        let visibility = r.get_var_int()?;
        let collision = r.get_var_int()?;
        let color = if r.get_bool()? {
            r.get_var_int()?
        } else {
            RESET
        };
        let flags = r.get_i8()?;
        nbt::text(ctx.client(), &mut &display[..], &mut out)?;
        out.put_i8(flags);
        if format == TeamFormat::V1_21 {
            out.put_str(
                VISIBILITY
                    .get(usize::try_from(visibility).ok()?)
                    .copied()
                    .unwrap_or("always"),
            );
            out.put_str(
                COLLISION
                    .get(usize::try_from(collision).ok()?)
                    .copied()
                    .unwrap_or("always"),
            );
        } else {
            out.put_var_int(visibility);
            out.put_var_int(collision);
        }
        out.put_var_int(color);
        nbt::text(ctx.client(), &mut &prefix[..], &mut out)?;
        nbt::text(ctx.client(), &mut &suffix[..], &mut out)?;
    }
    out.put_slice(r);
    Some(out)
}
