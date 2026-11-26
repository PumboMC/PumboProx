//! Clientbound dispatch and the play packets without a module of their own.

use crate::version::{V1_21_2, V1_21_4, V1_21_5, V1_21_6, V26_3};
use crate::wire::{Get, Put, copy, copy_bool, copy_str, copy_var_int};
use crate::{Ctx, Handler, Phase, chunk, config, entity, item, nbt};

mod commands;
mod effects;
mod players;
mod spawn;

use commands::commands;
use effects::{explode, level_particles, sound, stop_sound};
pub(crate) use effects::{particle, sound_holder};
use players::{player_info_remove, player_info_update, set_player_team};
use spawn::{login, player_position, player_rotation, respawn, set_time, spawn_position};

/// The handler of a server packet (by server name), if its payload changes.
pub(crate) fn to_client(phase: Phase, name: &str) -> Option<Handler> {
    Some(match (phase, name) {
        (Phase::Configuration, "select_known_packs") => config::known_packs_to_client,
        (Phase::Configuration, "registry_data") => config::registry_data,
        (Phase::Configuration, "finish_configuration") => config::finish_configuration,
        (_, "update_tags") => config::update_tags,
        (Phase::Configuration, "code_of_conduct") => config::code_of_conduct,
        (Phase::Play, "start_configuration") => config::start_configuration,
        (Phase::Play, "login") => login,
        (Phase::Play, "respawn") => respawn,
        (Phase::Play, "set_default_spawn_position") => spawn_position,
        (Phase::Play, "player_position") => player_position,
        (Phase::Play, "player_rotation") => player_rotation,
        (Phase::Play, "set_time") => set_time,
        (Phase::Play, "level_chunk_with_light") => chunk::level_chunk,
        (Phase::Play, "light_update") => chunk::light_update,
        (Phase::Play, "chunks_biomes") => chunk::chunks_biomes,
        (Phase::Play, "block_update") => chunk::block_update,
        (Phase::Play, "section_blocks_update") => chunk::section_blocks_update,
        (Phase::Play, "block_entity_data") => chunk::block_entity_data,
        (Phase::Play, "block_event") => chunk::block_event,
        (Phase::Play, "level_event") => chunk::level_event,
        (Phase::Play, "add_entity") => entity::add_entity,
        (Phase::Play, "remove_entities") => entity::remove_entities,
        (Phase::Play, "set_entity_data") => entity::set_entity_data,
        (Phase::Play, "set_entity_motion") => entity::set_entity_motion,
        (Phase::Play, "move_entity_pos") => entity::move_entity_pos,
        (Phase::Play, "move_entity_pos_rot") => entity::move_entity_pos_rot,
        (Phase::Play, "move_entity_rot") => entity::move_entity_rot,
        (Phase::Play, "entity_position_sync") => entity::entity_position_sync,
        (Phase::Play, "teleport_entity") => entity::teleport_entity,
        (Phase::Play, "animate") => entity::animate,
        (Phase::Play, "swing_animation") => entity::swing_animation,
        (Phase::Play, "update_attributes") => entity::update_attributes,
        (Phase::Play, "update_mob_effect" | "remove_mob_effect") => entity::update_mob_effect,
        (Phase::Play, "damage_event") => entity::damage_event,
        (Phase::Play, "container_set_content") => item::container_set_content,
        (Phase::Play, "container_set_slot") => item::container_set_slot,
        (Phase::Play, "set_cursor_item") => item::single_stack,
        (Phase::Play, "set_player_inventory") => item::set_player_inventory,
        (Phase::Play, "set_equipment") => item::set_equipment,
        (Phase::Play, "update_advancements") => item::update_advancements,
        (Phase::Play, "merchant_offers") => item::merchant_offers,
        (Phase::Play, "container_close" | "container_set_data" | "mount_screen_open") => {
            item::window_first
        }
        (Phase::Play, "update_recipes") => item::update_recipes,
        (Phase::Play, "recipe_book_add") => item::recipe_book_add,
        (Phase::Play, "place_ghost_recipe") => item::place_ghost_recipe,
        (Phase::Play, "commands") => commands,
        (Phase::Play, "sound") => sound,
        (Phase::Play, "sound_entity") => sound,
        (Phase::Play, "stop_sound") => stop_sound,
        (Phase::Play, "level_particles") => level_particles,
        (Phase::Play, "explode") => explode,
        (Phase::Play, "player_info_update") => player_info_update,
        (Phase::Play, "player_info_remove") => player_info_remove,
        (Phase::Play, "set_player_team") => set_player_team,
        (Phase::Play, "open_screen") => open_screen,
        (Phase::Play, "cooldown") => cooldown,
        (Phase::Play, "award_stats") => award_stats,
        (Phase::Play, "map_item_data") => map_item_data,
        (Phase::Play, "player_chat") => player_chat,
        (Phase::Play, "disguised_chat") => disguised_chat,
        (Phase::Play, "open_sign_editor") => open_sign_editor,
        (Phase::Play, "set_held_slot") => set_held_slot,
        (Phase::Play, "change_difficulty") => change_difficulty,
        (Phase::Play, "show_dialog") => show_dialog,
        // Text with click and hover events (layout changed in 1.21.5).
        (_, "disconnect")
        | (Phase::Play, "set_title_text" | "set_subtitle_text" | "set_action_bar_text") => one_text,
        (Phase::Play, "system_chat") => one_text,
        (Phase::Play, "tab_list") => tab_list,
        (Phase::Play, "boss_event") => boss_event,
        (Phase::Play, "player_combat_kill") => player_combat_kill,
        (Phase::Play, "server_data") => one_text,
        _ => return None,
    })
}

// ---------------------------------------------------------------- screens, stats, maps, chat

fn open_screen(ctx: &mut Ctx<'_>, mut r: &[u8]) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(r.len());
    copy_var_int(&mut r, &mut out)?;
    out.put_var_int(ctx.t.registry("menu")?.get(r.get_var_int()?)?);
    nbt::text(ctx.client(), &mut r, &mut out)?;
    Some(out)
}

// ---------------------------------------------------------------- text

/// Packets that start with one text component; the rest is copied
/// (`system_chat` overlay flag, `server_data` icon).
fn one_text(ctx: &mut Ctx<'_>, mut r: &[u8]) -> Option<Vec<u8>> {
    if ctx.client() >= V1_21_5 {
        return Some(r.to_vec());
    }
    let mut out = Vec::with_capacity(r.len());
    nbt::text(ctx.client(), &mut r, &mut out)?;
    out.put_slice(r);
    Some(out)
}

fn tab_list(ctx: &mut Ctx<'_>, mut r: &[u8]) -> Option<Vec<u8>> {
    if ctx.client() >= V1_21_5 {
        return Some(r.to_vec());
    }
    let mut out = Vec::with_capacity(r.len());
    nbt::text(ctx.client(), &mut r, &mut out)?;
    nbt::text(ctx.client(), &mut r, &mut out)?;
    Some(out)
}

/// `boss_event`: the title of `add` (0) and `update_name` (3).
fn boss_event(ctx: &mut Ctx<'_>, mut r: &[u8]) -> Option<Vec<u8>> {
    if ctx.client() >= V1_21_5 {
        return Some(r.to_vec());
    }
    let mut out = Vec::with_capacity(r.len());
    copy(&mut r, 16, &mut out)?;
    let action = copy_var_int(&mut r, &mut out)?;
    if action == 0 || action == 3 {
        nbt::text(ctx.client(), &mut r, &mut out)?;
    }
    out.put_slice(r);
    Some(out)
}

fn player_combat_kill(ctx: &mut Ctx<'_>, mut r: &[u8]) -> Option<Vec<u8>> {
    if ctx.client() >= V1_21_5 {
        return Some(r.to_vec());
    }
    let mut out = Vec::with_capacity(r.len());
    copy_var_int(&mut r, &mut out)?;
    nbt::text(ctx.client(), &mut r, &mut out)?;
    Some(out)
}

/// `cooldown`: a cooldown group since 1.21.2, an item before (groups named
/// after an item only).
fn cooldown(ctx: &mut Ctx<'_>, mut r: &[u8]) -> Option<Vec<u8>> {
    if ctx.client() >= V1_21_2 {
        return Some(r.to_vec());
    }
    let group = r.get_str()?;
    let short = group.strip_prefix("minecraft:").unwrap_or(group);
    let item = ctx
        .t
        .server
        .registry("item")
        .iter()
        .position(|n| n == short)?;
    let mut out = Vec::with_capacity(8);
    out.put_var_int(ctx.t.items.get(i32::try_from(item).ok()?)?);
    copy_var_int(&mut r, &mut out)?;
    Some(out)
}

fn award_stats(ctx: &mut Ctx<'_>, mut r: &[u8]) -> Option<Vec<u8>> {
    let t = ctx.t;
    let types = t.registry("stat_type")?;
    let n = r.get_len()?;
    let mut body = Vec::new();
    let mut kept = 0;
    for _ in 0..n {
        let (kind, stat, value) = (r.get_var_int()?, r.get_var_int()?, r.get_var_int()?);
        let kind_name = t
            .server
            .registry("stat_type")
            .get(usize::try_from(kind).ok()?)?;
        let stat = match kind_name.as_str() {
            "mined" => t.blocks.get(stat),
            "crafted" | "used" | "broken" | "picked_up" | "dropped" => t.items.get(stat),
            "killed" | "killed_by" => t.entity_types.get(stat),
            "custom" => t.registry("custom_stat").and_then(|m| m.get(stat)),
            _ => None,
        };
        let (Some(kind), Some(stat)) = (types.get(kind), stat) else {
            continue;
        };
        body.put_var_int(kind);
        body.put_var_int(stat);
        body.put_var_int(value);
        kept += 1;
    }
    let mut out = Vec::with_capacity(body.len() + 2);
    out.put_len(kept);
    out.put_slice(&body);
    Some(out)
}

fn map_item_data(ctx: &mut Ctx<'_>, mut r: &[u8]) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(r.len());
    copy_var_int(&mut r, &mut out)?;
    copy(&mut r, 2, &mut out)?;
    if copy_bool(&mut r, &mut out)? {
        let types = ctx.t.registry("map_decoration_type")?;
        let n = r.get_len()?;
        let mut body = Vec::new();
        let mut kept = 0;
        for _ in 0..n {
            let kind = r.get_var_int()?;
            let start = r;
            r.bytes(3)?;
            if r.get_bool()? {
                nbt::split(&mut r)?;
            }
            let Some(kind) = types.get(kind) else {
                continue;
            };
            body.put_var_int(kind);
            body.put_slice(start.get(..start.len() - r.len())?);
            kept += 1;
        }
        out.put_len(kept);
        out.put_slice(&body);
    }
    out.put_slice(r);
    Some(out)
}

/// A chat type holder: registry IDs as the client's.
fn chat_type(ctx: &mut Ctx<'_>, r: &mut &[u8], out: &mut Vec<u8>) -> Option<()> {
    let holder = r.get_var_int()?;
    if holder == 0 {
        out.put_var_int(0);
        for _ in 0..2 {
            copy_str(r, out)?;
            let n = r.get_len()?;
            out.put_len(n);
            for _ in 0..n {
                copy_var_int(r, out)?;
            }
            nbt::copy(r, out)?;
        }
        return Some(());
    }
    let id = holder - 1;
    out.put_var_int(ctx.dynamic("chat_type").map_or(id, |m| m.or(id, 0)) + 1);
    Some(())
}

fn player_chat(ctx: &mut Ctx<'_>, mut r: &[u8]) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(r.len());
    let global = r.get_var_int()?;
    if ctx.client() >= V1_21_5 {
        out.put_var_int(global);
    }
    copy(&mut r, 16, &mut out)?;
    copy_var_int(&mut r, &mut out)?;
    if copy_bool(&mut r, &mut out)? {
        copy(&mut r, 256, &mut out)?;
    }
    copy_str(&mut r, &mut out)?;
    copy(&mut r, 16, &mut out)?;
    let previous = r.get_len()?;
    out.put_len(previous);
    for _ in 0..previous {
        if copy_var_int(&mut r, &mut out)? == 0 {
            copy(&mut r, 256, &mut out)?;
        }
    }
    nbt::opt_text(ctx.client(), &mut r, &mut out)?;
    if copy_var_int(&mut r, &mut out)? == 2 {
        let longs = r.get_len()?;
        out.put_len(longs);
        copy(&mut r, longs.checked_mul(8)?, &mut out)?;
    }
    chat_type(ctx, &mut r, &mut out)?;
    nbt::text(ctx.client(), &mut r, &mut out)?;
    nbt::opt_text(ctx.client(), &mut r, &mut out)?;
    Some(out)
}

fn disguised_chat(ctx: &mut Ctx<'_>, mut r: &[u8]) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(r.len());
    nbt::text(ctx.client(), &mut r, &mut out)?;
    chat_type(ctx, &mut r, &mut out)?;
    nbt::text(ctx.client(), &mut r, &mut out)?;
    nbt::opt_text(ctx.client(), &mut r, &mut out)?;
    Some(out)
}

/// `open_sign_editor`: 26.3 names the side as a text slot ID (0 back, 1 front)
/// instead of a front flag.
fn open_sign_editor(ctx: &mut Ctx<'_>, mut r: &[u8]) -> Option<Vec<u8>> {
    if ctx.client() >= V26_3 {
        return Some(r.to_vec());
    }
    let mut out = Vec::with_capacity(9);
    copy(&mut r, 8, &mut out)?;
    out.put_bool(r.get_var_int()? == 1);
    Some(out)
}

/// `set_held_slot`: a byte before 1.21.4.
fn set_held_slot(ctx: &mut Ctx<'_>, mut r: &[u8]) -> Option<Vec<u8>> {
    if ctx.client() >= V1_21_4 {
        return Some(r.to_vec());
    }
    Some(vec![r.get_var_int()? as u8])
}

/// `change_difficulty`: a byte before 1.21.6.
fn change_difficulty(ctx: &mut Ctx<'_>, mut r: &[u8]) -> Option<Vec<u8>> {
    if ctx.client() >= V1_21_6 {
        return Some(r.to_vec());
    }
    let mut out = vec![r.get_var_int()? as u8];
    out.put_slice(r);
    Some(out)
}

/// `show_dialog` (play): a dialog holder; registry IDs as the client's.
fn show_dialog(ctx: &mut Ctx<'_>, mut r: &[u8]) -> Option<Vec<u8>> {
    let holder = r.get_var_int()?;
    let mut out = Vec::with_capacity(r.len() + 2);
    if holder == 0 {
        out.put_var_int(0);
        out.put_slice(r);
        return Some(out);
    }
    let id = holder - 1;
    out.put_var_int(ctx.dynamic("dialog").map_or(Some(id), |m| m.get(id))? + 1);
    Some(out)
}
