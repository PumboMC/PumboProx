//! The packets that carry item stacks: containers, equipment, advancements, trades and recipes.

use super::{
    Set, component, copy_list, nested, opt, put_set, read_set, skip_str, stack, synced_holder,
    tail_stack,
};
use crate::version::{V1_21_2, V1_21_5, V26_3};
use crate::wire::{Get, Put, copy, copy_bool, copy_str, copy_var_int};
use crate::{Ctx, nbt};

// ---------------------------------------------------------------- packets

/// A container ID: a byte before 1.21.2, a VarInt since.
pub(crate) fn window_id(ctx: &Ctx<'_>, r: &mut &[u8], out: &mut Vec<u8>) -> Option<()> {
    let id = r.get_var_int()?;
    if ctx.client() >= V1_21_2 {
        out.put_var_int(id);
    } else {
        out.put_u8(id as u8);
    }
    Some(())
}

/// Packets that start with a container ID and need nothing else changed.
pub(crate) fn window_first(ctx: &mut Ctx<'_>, mut r: &[u8]) -> Option<Vec<u8>> {
    if ctx.client() >= V1_21_2 {
        return Some(r.to_vec());
    }
    let mut out = Vec::with_capacity(r.len());
    window_id(ctx, &mut r, &mut out)?;
    out.put_slice(r);
    Some(out)
}

/// `container_set_content`: a slot that does not read ends the input there
/// (see `patch`); the slots after it and the carried stack go out empty.
pub(crate) fn container_set_content(ctx: &mut Ctx<'_>, mut r: &[u8]) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(r.len() + 16);
    window_id(ctx, &mut r, &mut out)?;
    copy_var_int(&mut r, &mut out)?;
    let n = r.get_len()?;
    // Every slot takes at least one byte, and missing slots are padded below.
    if n > r.len() {
        return None;
    }
    out.put_len(n);
    for _ in 0..=n {
        if r.is_empty() {
            out.put_var_int(0);
        } else {
            tail_stack(ctx, &mut r, &mut out)?;
        }
    }
    Some(out)
}

pub(crate) fn container_set_slot(ctx: &mut Ctx<'_>, mut r: &[u8]) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(r.len() + 8);
    window_id(ctx, &mut r, &mut out)?;
    copy_var_int(&mut r, &mut out)?;
    copy(&mut r, 2, &mut out)?;
    tail_stack(ctx, &mut r, &mut out)?;
    Some(out)
}

/// Before 1.21.2 the cursor and inventory slots are set with
/// `container_set_slot` on the pseudo containers -1 (cursor) and -2 (by inventory slot).
fn legacy_set_slot(ctx: &mut Ctx<'_>, window: u8, slot: i16, r: &mut &[u8]) -> Option<Vec<u8>> {
    let mut out = vec![window];
    out.put_var_int(0);
    out.put_i16(slot);
    tail_stack(ctx, r, &mut out)?;
    ctx.send_client("container_set_slot", out);
    None
}

/// `set_cursor_item`: one stack.
pub(crate) fn single_stack(ctx: &mut Ctx<'_>, mut r: &[u8]) -> Option<Vec<u8>> {
    if ctx.client() < V1_21_2 {
        return legacy_set_slot(ctx, 0xFF, -1, &mut r);
    }
    let mut out = Vec::with_capacity(r.len() + 8);
    tail_stack(ctx, &mut r, &mut out)?;
    Some(out)
}

pub(crate) fn set_player_inventory(ctx: &mut Ctx<'_>, mut r: &[u8]) -> Option<Vec<u8>> {
    let slot = r.get_var_int()?;
    if ctx.client() < V1_21_2 {
        return legacy_set_slot(ctx, 0xFE, i16::try_from(slot).ok()?, &mut r);
    }
    let mut out = Vec::with_capacity(r.len() + 8);
    out.put_var_int(slot);
    tail_stack(ctx, &mut r, &mut out)?;
    Some(out)
}

/// Equipment slot added in 1.21.5.
const SADDLE: u8 = 7;

pub(crate) fn set_equipment(ctx: &mut Ctx<'_>, mut r: &[u8]) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(r.len() + 8);
    copy_var_int(&mut r, &mut out)?;
    let mut entries = Vec::new();
    loop {
        let slot = r.get_u8()?;
        let mut value = Vec::new();
        tail_stack(ctx, &mut r, &mut value)?;
        if !(slot & 0x7F == SADDLE && ctx.client() < V1_21_5) {
            entries.push((slot & 0x7F, value));
        }
        // An entry that ended the input (see `patch`) is the last one.
        if slot & 0x80 == 0 || r.is_empty() {
            break;
        }
    }
    let last = entries.len().checked_sub(1)?;
    for (i, (slot, value)) in entries.into_iter().enumerate() {
        out.put_u8(if i < last { slot | 0x80 } else { slot });
        out.put_slice(&value);
    }
    Some(out)
}

pub(crate) fn update_advancements(ctx: &mut Ctx<'_>, mut r: &[u8]) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(r.len() + 64);
    copy(&mut r, 1, &mut out)?;
    let n = r.get_len()?;
    out.put_len(n);
    for _ in 0..n {
        copy_str(&mut r, &mut out)?;
        if copy_bool(&mut r, &mut out)? {
            copy_str(&mut r, &mut out)?;
        }
        if copy_bool(&mut r, &mut out)? {
            nbt::copy(&mut r, &mut out)?;
            nbt::copy(&mut r, &mut out)?;
            stack(ctx, &mut r, &mut out)?;
            copy_var_int(&mut r, &mut out)?;
            let flags = r.get_i32()?;
            out.put_i32(flags);
            if flags & 1 != 0 {
                copy_str(&mut r, &mut out)?;
            }
            copy(&mut r, 8, &mut out)?;
        }
        copy_list(&mut r, &mut out, |r, o| copy_list(r, o, copy_str))?;
        copy(&mut r, 1, &mut out)?;
    }
    copy_list(&mut r, &mut out, copy_str)?;
    copy_list(&mut r, &mut out, |r, o| {
        copy_str(r, o)?;
        copy_list(r, o, |r, o| {
            copy_str(r, o)?;
            if copy_bool(r, o)? {
                copy(r, 8, o)?;
            }
            Some(())
        })
    })?;
    let show = r.get_bool()?;
    if ctx.client() >= V1_21_5 {
        out.put_bool(show);
    }
    Some(out)
}

/// An `ItemCost` of a trade: item, count and exact components.
fn item_cost(ctx: &mut Ctx<'_>, r: &mut &[u8], out: &mut Vec<u8>) -> Option<()> {
    out.put_var_int(ctx.t.items.or(r.get_var_int()?, 0));
    copy_var_int(r, out)?;
    let t = ctx.t;
    let types = t.registry("data_component_type")?;
    let n = r.get_len()?;
    let mut body = Vec::new();
    let mut kept = 0;
    for _ in 0..n {
        let kind = r.get_var_int()?;
        let name = t
            .server
            .registry("data_component_type")
            .get(usize::try_from(kind).ok()?)?;
        let mut value = Vec::new();
        let written = component(
            ctx,
            name.strip_prefix("minecraft:").unwrap_or(name),
            r,
            &mut value,
        )?;
        let (true, Some(kind)) = (written, types.get(kind)) else {
            continue;
        };
        body.put_var_int(kind);
        body.put_slice(&value);
        kept += 1;
    }
    out.put_len(kept);
    out.put_slice(&body);
    Some(())
}

pub(crate) fn merchant_offers(ctx: &mut Ctx<'_>, mut r: &[u8]) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(r.len() + 32);
    window_id(ctx, &mut r, &mut out)?;
    let n = r.get_len()?;
    out.put_len(n);
    for _ in 0..n {
        item_cost(ctx, &mut r, &mut out)?;
        stack(ctx, &mut r, &mut out)?;
        if copy_bool(&mut r, &mut out)? {
            item_cost(ctx, &mut r, &mut out)?;
        }
        copy(&mut r, 1 + 4 * 4 + 4 + 4, &mut out)?;
    }
    out.put_slice(r);
    Some(out)
}

/// A slot display (1.21.2+; ported, see NOTICE). Types the
/// client lacks become `empty`; 26.3 made `tag` a holder set of items (IDs
/// become a `composite` of items before), 1.21.5 made the trim pattern of
/// `smithing_trim` a pattern holder (an `empty` display before).
fn slot_display(ctx: &mut Ctx<'_>, r: &mut &[u8], out: &mut Vec<u8>, depth: usize) -> Option<()> {
    if depth > 16 {
        return None;
    }
    let t = ctx.t;
    let client = ctx.client();
    let kind = r.get_var_int()?;
    let name = t
        .server
        .registry("slot_display")
        .get(usize::try_from(kind).ok()?)?;
    let mut name = name.strip_prefix("minecraft:").unwrap_or(name);
    let display_id = |n: &str| {
        t.client
            .registry("slot_display")
            .iter()
            .position(|c| c == n)
            .and_then(|i| i32::try_from(i).ok())
    };
    let mut v = Vec::new();
    match name {
        "empty" | "any_fuel" => {}
        "with_any_potion" => slot_display(ctx, r, &mut v, depth + 1)?,
        "only_with_component" => {
            slot_display(ctx, r, &mut v, depth + 1)?;
            let component = r.get_var_int()?;
            v.put_var_int(t.registry("data_component_type")?.or(component, 0));
        }
        "item" => v.put_var_int(t.items.or(r.get_var_int()?, 0)),
        "item_stack" => {
            if !nested(ctx, r, &mut v)? {
                name = "empty";
            }
        }
        "tag" => match read_set(r)? {
            set if client >= V26_3 => put_set(&set, &mut v, &mut |id| t.items.get(id)),
            Set::Tag(tag) => v.put_str(tag),
            Set::Ids(ids) => {
                name = "composite";
                let item = display_id("item")?;
                v.put_len(ids.len());
                for id in ids {
                    v.put_var_int(item);
                    v.put_var_int(t.items.or(id, 0));
                }
            }
        },
        "dyed" | "with_remainder" => {
            slot_display(ctx, r, &mut v, depth + 1)?;
            slot_display(ctx, r, &mut v, depth + 1)?;
        }
        "smithing_trim" => {
            slot_display(ctx, r, &mut v, depth + 1)?;
            slot_display(ctx, r, &mut v, depth + 1)?;
            let pattern = synced_holder(ctx, "trim_pattern", r, |r| {
                skip_str(r)?;
                nbt::split(r)?;
                r.get_bool().map(|_| ())
            })?;
            if client >= V1_21_5 {
                // An inline pattern becomes the first one.
                v.put_var_int(pattern.unwrap_or(0) + 1);
            } else {
                v.put_var_int(display_id("empty")?);
            }
        }
        "composite" => {
            let n = r.get_len()?;
            v.put_len(n);
            for _ in 0..n {
                slot_display(ctx, r, &mut v, depth + 1)?;
            }
        }
        _ => return None,
    }
    match display_id(name) {
        Some(id) => {
            out.put_var_int(id);
            out.put_slice(&v);
        }
        None => out.put_var_int(display_id("empty")?),
    }
    Some(())
}

fn slot_displays(ctx: &mut Ctx<'_>, r: &mut &[u8], out: &mut Vec<u8>, n: usize) -> Option<()> {
    (0..n).try_for_each(|_| slot_display(ctx, r, out, 0))
}

/// A recipe display: its type as the client's, then its slot displays.
fn recipe_display(ctx: &mut Ctx<'_>, r: &mut &[u8], out: &mut Vec<u8>) -> Option<()> {
    let t = ctx.t;
    let kind = r.get_var_int()?;
    let name = t
        .server
        .registry("recipe_display")
        .get(usize::try_from(kind).ok()?)?;
    out.put_var_int(t.registry("recipe_display")?.get(kind)?);
    match name.strip_prefix("minecraft:").unwrap_or(name) {
        "crafting_shapeless" => {
            let n = copy_len(r, out)?;
            slot_displays(ctx, r, out, n + 2)
        }
        "crafting_shaped" => {
            copy_var_int(r, out)?;
            copy_var_int(r, out)?;
            let n = copy_len(r, out)?;
            slot_displays(ctx, r, out, n + 2)
        }
        "furnace" => {
            slot_displays(ctx, r, out, 4)?;
            copy_var_int(r, out)?;
            copy(r, 4, out)
        }
        "stonecutter" => slot_displays(ctx, r, out, 3),
        "smithing" => slot_displays(ctx, r, out, 5),
        _ => None,
    }
}

fn copy_len(r: &mut &[u8], out: &mut Vec<u8>) -> Option<usize> {
    let n = r.get_len()?;
    out.put_len(n);
    Some(n)
}

/// An ingredient: a holder set of items.
fn ingredient(ctx: &Ctx<'_>, r: &mut &[u8], out: &mut Vec<u8>) -> Option<()> {
    let items = &ctx.t.items;
    put_set(&read_set(r)?, out, &mut |id| items.get(id));
    Some(())
}

/// Recipe packets for 1.21.2+ clients (ported, see NOTICE).
/// 1.21 has the old recipe format (full recipes in `update_recipes`) and
/// gets none: an empty recipe book, no stonecutter recipes.
// 1.21 needs whole recipes rebuilt (not ported yet, see NOTICE); port it when 1.21.0 matters.
fn recipes_known(ctx: &Ctx<'_>) -> bool {
    ctx.client() >= V1_21_2
}

/// `update_recipes`: property sets (items) and stonecutter recipes.
pub(crate) fn update_recipes(ctx: &mut Ctx<'_>, mut r: &[u8]) -> Option<Vec<u8>> {
    if !recipes_known(ctx) {
        return None;
    }
    let mut out = Vec::with_capacity(r.len() + 16);
    let n = copy_len(&mut r, &mut out)?;
    for _ in 0..n {
        copy_str(&mut r, &mut out)?;
        let items = r.get_len()?;
        let mut ids = Vec::with_capacity(items.min(4096));
        for _ in 0..items {
            if let Some(id) = ctx.t.items.get(r.get_var_int()?) {
                ids.push(id);
            }
        }
        out.put_len(ids.len());
        ids.iter().for_each(|id| out.put_var_int(*id));
    }
    let n = copy_len(&mut r, &mut out)?;
    for _ in 0..n {
        ingredient(ctx, &mut r, &mut out)?;
        slot_display(ctx, &mut r, &mut out, 0)?;
    }
    Some(out)
}

/// `recipe_book_add`: entries whose category the client lacks are left out.
pub(crate) fn recipe_book_add(ctx: &mut Ctx<'_>, mut r: &[u8]) -> Option<Vec<u8>> {
    if !recipes_known(ctx) {
        return None;
    }
    let categories = ctx.t.registry("recipe_book_category")?;
    let mut out = Vec::with_capacity(r.len() + 16);
    let n = r.get_len()?;
    let mut body = Vec::new();
    let mut kept = 0;
    for _ in 0..n {
        let mut e = Vec::new();
        copy_var_int(&mut r, &mut e)?;
        recipe_display(ctx, &mut r, &mut e)?;
        opt(&mut r, &mut e, |r, o| copy_var_int(r, o).map(|_| ()))?;
        let category = categories.get(r.get_var_int()?);
        e.put_var_int(category.unwrap_or(0));
        if copy_bool(&mut r, &mut e)? {
            let m = copy_len(&mut r, &mut e)?;
            for _ in 0..m {
                ingredient(ctx, &mut r, &mut e)?;
            }
        }
        copy(&mut r, 1, &mut e)?;
        if category.is_none() {
            continue;
        }
        body.put_slice(&e);
        kept += 1;
    }
    out.put_len(kept);
    out.put_slice(&body);
    copy(&mut r, 1, &mut out)?;
    Some(out)
}

pub(crate) fn place_ghost_recipe(ctx: &mut Ctx<'_>, mut r: &[u8]) -> Option<Vec<u8>> {
    if !recipes_known(ctx) {
        return None;
    }
    let mut out = Vec::with_capacity(r.len() + 16);
    copy_var_int(&mut r, &mut out)?;
    recipe_display(ctx, &mut r, &mut out)?;
    Some(out)
}
