//! Item stacks and the packets that carry them. Components the client lacks
//! are dropped; components whose layout is not known here make the stack
//! unreadable, and a packet with an unreadable stack is dropped.

use crate::play::sound_holder;
use crate::version::{V26_1, V26_3, eras};
use crate::wire::{Get, Put, copy, copy_bool, copy_var_int};
use crate::{Ctx, nbt};

mod component;
mod packets;

use component::{component, component_name};
pub(crate) use packets::{
    container_set_content, container_set_slot, merchant_offers, place_ghost_recipe,
    recipe_book_add, set_equipment, set_player_inventory, single_stack, update_advancements,
    update_recipes, window_first,
};

eras! {
    /// Stacks inside components and slot displays.
    enum NestedFormat {
        /// `ItemStack`: count, ID, patch; empty container slots as count 0.
        Stack = V1_21,
        /// `ItemStackTemplate`: ID, count, patch; containers with a present flag.
        Template = V26_1,
    }
}

eras! {
    /// Components with a `show_in_tooltip` flag (replaced by `tooltip_display` in 1.21.5).
    enum TooltipFlags {
        Inline = V1_21,
        Display = V1_21_5,
    }
}

/// A holder set: a tag, or registry IDs.
enum Set<'a> {
    Tag(&'a str),
    Ids(Vec<i32>),
}

fn read_set<'a>(r: &mut &'a [u8]) -> Option<Set<'a>> {
    let n = r.get_var_int()?;
    if n == 0 {
        return Some(Set::Tag(r.get_str()?));
    }
    let mut ids = Vec::new();
    for _ in 1..n {
        ids.push(r.get_var_int()?);
    }
    Some(Set::Ids(ids))
}

/// Writes a set with its IDs mapped; IDs the client lacks are left out.
fn put_set(set: &Set<'_>, out: &mut Vec<u8>, map: &mut dyn FnMut(i32) -> Option<i32>) {
    match set {
        Set::Tag(tag) => {
            out.put_var_int(0);
            out.put_str(tag);
        }
        Set::Ids(ids) => {
            let mapped: Vec<i32> = ids.iter().filter_map(|id| map(*id)).collect();
            out.put_len(mapped.len() + 1);
            mapped.iter().for_each(|id| out.put_var_int(*id));
        }
    }
}

/// A holder set of a synced registry: IDs by entry name since 26.1; before,
/// only a tag (as an identifier) can be written. `false`: not representable.
fn synced_set(ctx: &mut Ctx<'_>, registry: &str, set: &Set<'_>, out: &mut Vec<u8>) -> bool {
    match set {
        _ if ctx.client() >= V26_1 => {
            put_set(set, out, &mut |id| dynamic_id(ctx, registry, id));
            true
        }
        Set::Tag(tag) => {
            out.put_str(tag);
            true
        }
        Set::Ids(_) => false,
    }
}

/// A synced registry entry as the client's (unchanged when the server's
/// entries are unknown).
fn dynamic_id(ctx: &mut Ctx<'_>, registry: &str, id: i32) -> Option<i32> {
    ctx.dynamic(registry).map_or(Some(id), |m| m.get(id))
}

fn opt(
    r: &mut &[u8],
    out: &mut Vec<u8>,
    f: impl FnOnce(&mut &[u8], &mut Vec<u8>) -> Option<()>,
) -> Option<()> {
    if copy_bool(r, out)? {
        f(r, out)
    } else {
        Some(())
    }
}

fn opt_sound(ctx: &Ctx<'_>, r: &mut &[u8], out: &mut Vec<u8>) -> Option<()> {
    opt(r, out, |r, o| sound_holder(ctx, r, o))
}

fn effect_details(r: &mut &[u8], out: &mut Vec<u8>, depth: usize) -> Option<()> {
    if depth > 16 {
        return None;
    }
    copy_var_int(r, out)?;
    copy_var_int(r, out)?;
    copy(r, 3, out)?;
    if copy_bool(r, out)? {
        effect_details(r, out, depth + 1)?;
    }
    Some(())
}

fn copy_list<F>(r: &mut &[u8], out: &mut Vec<u8>, mut each: F) -> Option<()>
where
    F: FnMut(&mut &[u8], &mut Vec<u8>) -> Option<()>,
{
    let n = r.get_len()?;
    out.put_len(n);
    for _ in 0..n {
        each(r, out)?;
    }
    Some(())
}

/// Mob effects with their details; effects the client lacks are left out.
fn mob_effects(ctx: &Ctx<'_>, r: &mut &[u8], out: &mut Vec<u8>) -> Option<()> {
    let map = ctx.t.registry("mob_effect")?;
    let n = r.get_len()?;
    let mut body = Vec::new();
    let mut kept = 0;
    for _ in 0..n {
        let id = r.get_var_int()?;
        let mut details = Vec::new();
        effect_details(r, &mut details, 0)?;
        let Some(id) = map.get(id) else { continue };
        body.put_var_int(id);
        body.put_slice(&details);
        kept += 1;
    }
    out.put_len(kept);
    out.put_slice(&body);
    Some(())
}

/// Consume effects of `consumable` and `death_protection` (1.21.2+).
/// 26.3→26.2 (ported, see NOTICE): `teleport_randomly` lost its
/// directional particles flag.
fn consume_effects(ctx: &Ctx<'_>, r: &mut &[u8], out: &mut Vec<u8>) -> Option<()> {
    let t = ctx.t;
    let types = t.registry("consume_effect_type")?;
    let n = r.get_len()?;
    let mut body = Vec::new();
    let mut kept = 0;
    for _ in 0..n {
        let kind = r.get_var_int()?;
        let name = t
            .server
            .registry("consume_effect_type")
            .get(usize::try_from(kind).ok()?)?;
        let mut v = Vec::new();
        match name.strip_prefix("minecraft:").unwrap_or(name) {
            "apply_effects" => {
                mob_effects(ctx, r, &mut v)?;
                copy(r, 4, &mut v)?;
            }
            "remove_effects" => {
                let effects = t.registry("mob_effect")?;
                put_set(&read_set(r)?, &mut v, &mut |id| effects.get(id));
            }
            "clear_all_effects" => {}
            "teleport_randomly" => {
                copy(r, 4, &mut v)?;
                let directional = r.get_bool()?;
                if ctx.client() >= V26_3 {
                    v.put_bool(directional);
                }
            }
            "play_sound" => sound_holder(ctx, r, &mut v)?,
            _ => return None,
        }
        let Some(kind) = types.get(kind) else {
            continue;
        };
        body.put_var_int(kind);
        body.put_slice(&v);
        kept += 1;
    }
    out.put_len(kept);
    out.put_slice(&body);
    Some(())
}

/// A registry holder of a synced registry: the entry, or 0 and the value
/// inline (`direct`, skipped: inline values are not translated).
/// `Some(None)`: inline or unknown to the client.
fn synced_holder(
    ctx: &mut Ctx<'_>,
    registry: &str,
    r: &mut &[u8],
    direct: impl FnOnce(&mut &[u8]) -> Option<()>,
) -> Option<Option<i32>> {
    let holder = r.get_var_int()?;
    if holder == 0 {
        direct(r)?;
        return Some(None);
    }
    Some(dynamic_id(ctx, registry, holder - 1))
}

fn skip_str(r: &mut &[u8]) -> Option<()> {
    r.get_str().map(|_| ())
}

fn skip_opt(r: &mut &[u8], f: impl FnOnce(&mut &[u8]) -> Option<()>) -> Option<()> {
    if r.get_bool()? { f(r) } else { Some(()) }
}

/// A sound holder: a registry entry, or 0, a name and an optional range.
fn skip_sound(r: &mut &[u8]) -> Option<()> {
    if r.get_var_int()? == 0 {
        skip_str(r)?;
        skip_opt(r, |r| r.bytes(4).map(|_| ()))?;
    }
    Some(())
}

/// `ResolvableInt` and `ResolvableFloat` (26.3): a number or a string.
fn skip_resolvable(r: &mut &[u8], width: usize) -> Option<()> {
    if r.get_bool()? {
        r.bytes(width).map(|_| ())
    } else {
        skip_str(r)
    }
}

/// `can_place_on` / `can_break` (1.21.11+ layout): read to the end; the
/// predicates hold block and component IDs and are not translated.
fn skip_adventure_predicate(ctx: &mut Ctx<'_>, r: &mut &[u8]) -> Option<()> {
    for _ in 0..r.get_len()? {
        skip_opt(r, |r| read_set(r).map(|_| ()))?;
        skip_opt(r, |r| {
            for _ in 0..r.get_len()? {
                skip_str(r)?;
                if r.get_bool()? {
                    skip_str(r)?;
                } else {
                    skip_opt(r, skip_str)?;
                    skip_opt(r, skip_str)?;
                }
            }
            Some(())
        })?;
        skip_opt(r, |r| nbt::split(r).map(|_| ()))?;
        // Exact components, then partial predicates.
        for _ in 0..r.get_len()? {
            let kind = r.get_var_int()?;
            let name = component_name(ctx.t, kind)?;
            component(ctx, &name, r, &mut Vec::new())?;
        }
        for _ in 0..r.get_len()? {
            r.get_bool()?;
            r.get_var_int()?;
            nbt::split(r)?;
        }
    }
    Some(())
}

/// A component patch: added components the client has, then the removed ones.
/// `tail`: the patch ends the packet, so a component that does not read (a
/// malformed value: Pumpkin 0.2.0 writes `trim`, `profile` and
/// `pot_decorations` unlike vanilla 26.3) ends the patch there instead of
/// losing the packet; it and the rest of the input are left out.
fn patch(ctx: &mut Ctx<'_>, r: &mut &[u8], out: &mut Vec<u8>, tail: bool) -> Option<()> {
    let t = ctx.t;
    let types = t.registry("data_component_type")?;
    let server_types = t.server.registry("data_component_type");
    let added = r.get_len()?;
    let removed = r.get_len()?;
    let mut body = Vec::new();
    let mut kept = 0usize;
    let mut extra_hide = false;
    for _ in 0..added {
        let kind = r.get_var_int()?;
        let name = server_types.get(usize::try_from(kind).ok()?)?;
        let name = name.strip_prefix("minecraft:").unwrap_or(name);
        if name == "tooltip_display" && TooltipFlags::of(ctx.client()) == TooltipFlags::Inline {
            // Before 1.21.5 a hidden tooltip is its own component.
            extra_hide = r.get_bool()?;
            let n = r.get_len()?;
            for _ in 0..n {
                r.get_var_int()?;
            }
            continue;
        }
        let mut value = Vec::new();
        let Some(written) = component(ctx, name, r, &mut value) else {
            if !tail {
                return None;
            }
            *r = &[];
            break;
        };
        let (true, Some(client_kind)) = (written, types.get(kind)) else {
            continue;
        };
        body.put_var_int(client_kind);
        body.put_slice(&value);
        kept += 1;
    }
    if extra_hide
        && let Some(id) = t
            .client
            .registry("data_component_type")
            .iter()
            .position(|n| n == "hide_tooltip")
    {
        body.put_var_int(i32::try_from(id).ok()?);
        kept += 1;
    }
    let mut gone = Vec::new();
    for _ in 0..removed {
        if r.is_empty() && tail {
            break;
        }
        if let Some(id) = types.get(r.get_var_int()?) {
            gone.push(id);
        }
    }
    out.put_len(kept);
    out.put_len(gone.len());
    out.put_slice(&body);
    gone.iter().for_each(|id| out.put_var_int(*id));
    Some(())
}

/// A server item stack (`ItemStack`: count, ID, patch) for the client.
pub(crate) fn stack(ctx: &mut Ctx<'_>, r: &mut &[u8], out: &mut Vec<u8>) -> Option<()> {
    stack_in(ctx, r, out, false)
}

/// A stack that ends the packet: see `patch`.
fn tail_stack(ctx: &mut Ctx<'_>, r: &mut &[u8], out: &mut Vec<u8>) -> Option<()> {
    stack_in(ctx, r, out, true)
}

fn stack_in(ctx: &mut Ctx<'_>, r: &mut &[u8], out: &mut Vec<u8>, tail: bool) -> Option<()> {
    let count = r.get_var_int()?;
    if count <= 0 {
        out.put_var_int(0);
        return Some(());
    }
    let id = r.get_var_int()?;
    out.put_var_int(count);
    out.put_var_int(ctx.t.items.or(id, 0));
    patch(ctx, r, out, tail)
}

/// A non-empty stack inside a component or slot display: a template
/// (ID, count, patch) since 26.1, a full stack before. `Some(false)`: the
/// stack is empty (air or count 0) or its item has no client equivalent, and
/// nothing is written. 26.1+ clients reject an empty template ("Item must be
/// non-empty"), older ones an empty stack in these lists ("Empty ItemStack
/// not allowed"). Pumpkin 0.2.0 writes the projectiles of a loaded crossbow,
/// `use_remainder` and `sulfur_cube_content` as `0 0 0 0` (an air template).
fn nested(ctx: &mut Ctx<'_>, r: &mut &[u8], out: &mut Vec<u8>) -> Option<bool> {
    let id = r.get_var_int()?;
    let count = r.get_var_int()?;
    let mut components = Vec::new();
    patch(ctx, r, &mut components, false)?;
    let Some(id) = ctx.t.items.get(id).filter(|id| *id != 0 && count > 0) else {
        return Some(false);
    };
    if NestedFormat::of(ctx.client()) == NestedFormat::Template {
        out.put_var_int(id);
        out.put_var_int(count);
    } else {
        out.put_var_int(count);
        out.put_var_int(id);
    }
    out.put_slice(&components);
    Some(true)
}

#[cfg(test)]
mod tests {
    #[test]
    fn eras() {
        use super::{NestedFormat, TooltipFlags};
        assert_eq!(NestedFormat::of(774), NestedFormat::Stack);
        assert_eq!(NestedFormat::of(775), NestedFormat::Template);
        assert_eq!(TooltipFlags::of(769), TooltipFlags::Inline);
        assert_eq!(TooltipFlags::of(770), TooltipFlags::Display);
    }
}
