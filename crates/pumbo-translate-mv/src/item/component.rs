//! Component values of an item stack, and the profile and firework explosion they hold.

use super::{
    NestedFormat, TooltipFlags, consume_effects, copy_list, dynamic_id, mob_effects, nested, opt,
    opt_sound, patch, put_set, read_set, skip_adventure_predicate, skip_opt, skip_resolvable,
    skip_sound, skip_str, synced_holder, synced_set,
};
use crate::play::sound_holder;
use crate::version::{V1_21_2, V1_21_4, V1_21_5, V1_21_6, V1_21_9, V1_21_11, V26_1, V26_3};
use crate::wire::{Get, Put, copy, copy_bool, copy_str, copy_var_int};
use crate::{Ctx, nbt};

pub(super) fn component_name(t: &crate::Tables, kind: i32) -> Option<String> {
    let name = t
        .server
        .registry("data_component_type")
        .get(usize::try_from(kind).ok()?)?;
    Some(name.strip_prefix("minecraft:").unwrap_or(name).to_string())
}

/// A `ResolvableProfile` (1.21.9+); older clients get a `GameProfile`
/// (ported, see NOTICE): name, ID and properties,
/// without the skin patch.
fn profile(ctx: &Ctx<'_>, r: &mut &[u8], out: &mut Vec<u8>) -> Option<()> {
    let start = *r;
    let mut old = Vec::new();
    if r.get_bool()? {
        let id = r.bytes(16)?;
        let name = r.get_str()?;
        old.put_bool(true);
        old.put_str(name);
        old.put_bool(true);
        old.put_slice(id);
    } else {
        opt(r, &mut old, copy_str)?;
        opt(r, &mut old, |r, o| copy(r, 16, o))?;
    }
    copy_list(r, &mut old, |r, o| {
        copy_str(r, o)?;
        copy_str(r, o)?;
        opt(r, o, copy_str)
    })?;
    for _ in 0..3 {
        skip_opt(r, skip_str)?;
    }
    skip_opt(r, |r| r.get_bool().map(|_| ()))?;
    if ctx.client() >= V1_21_9 {
        out.put_slice(start.get(..start.len() - r.len())?);
    } else {
        out.put_slice(&old);
    }
    Some(())
}

/// One server component value. `Some(true)`: written for the client;
/// `Some(false)`: read, but the client cannot have it (left out of the
/// stack). `None` only for a malformed value: every 26.3 component is read
/// (layouts ported, see NOTICE).
pub(super) fn component(
    ctx: &mut Ctx<'_>,
    name: &str,
    r: &mut &[u8],
    out: &mut Vec<u8>,
) -> Option<bool> {
    let client = ctx.client();
    let flag = TooltipFlags::of(client) == TooltipFlags::Inline;
    match name {
        "custom_name" | "item_name" => nbt::text(client, r, out)?,
        "custom_data"
        | "debug_stick_state"
        | "recipes"
        | "container_loot"
        | "map_decorations"
        | "intangible_projectile"
        | "bucket_entity_data"
        | "lock" => {
            nbt::copy(r, out)?;
        }
        "max_stack_size"
        | "max_damage"
        | "damage"
        | "repair_cost"
        | "rarity"
        | "map_id"
        | "map_post_processing"
        | "ominous_bottle_amplifier"
        | "base_color"
        | "enchantable"
        | "dye"
        | "additional_trade_cost"
        | "wolf/collar"
        | "fox/variant"
        | "salmon/size"
        | "parrot/variant"
        | "tropical_fish/pattern"
        | "tropical_fish/base_color"
        | "tropical_fish/pattern_color"
        | "mooshroom/variant"
        | "rabbit/variant"
        | "horse/variant"
        | "llama/variant"
        | "axolotl/variant"
        | "cat/collar"
        | "sheep/color"
        | "shulker/color"
        // New in 26.3; the client never has them.
        | "block_transformer"
        | "villager_food"
        | "provides_pottery_pattern"
        | "cushion/color" => {
            copy_var_int(r, out)?;
        }
        "unbreakable" => {
            if flag {
                out.put_bool(true);
            }
        }
        "glider" | "creative_slot_lock" | "waxed" => {}
        "enchantment_glint_override" => {
            copy(r, 1, out)?;
        }
        "potion_duration_scale" | "minimum_attack_charge" => copy(r, 4, out)?,
        "use_effects" => copy(r, 6, out)?,
        "attack_range" => copy(r, 24, out)?,
        "item_model" | "tooltip_style" | "note_block_sound" => copy_str(r, out)?,
        "lore" => copy_list(r, out, |r, o| nbt::text(client, r, o))?,
        "tooltip_display" => {
            // 1.21.5+ (older clients get `hide_tooltip` from `patch`).
            let types = ctx.t.registry("data_component_type")?;
            copy(r, 1, out)?;
            let n = r.get_len()?;
            let mut hidden = Vec::new();
            for _ in 0..n {
                if let Some(id) = types.get(r.get_var_int()?) {
                    hidden.push(id);
                }
            }
            out.put_len(hidden.len());
            hidden.iter().for_each(|id| out.put_var_int(*id));
        }
        "enchantments" | "stored_enchantments" => {
            let n = r.get_len()?;
            let mut body = Vec::new();
            let mut kept = 0;
            for _ in 0..n {
                let id = r.get_var_int()?;
                let level = r.get_var_int()?;
                let Some(id) = dynamic_id(ctx, "enchantment", id) else {
                    continue;
                };
                body.put_var_int(id);
                body.put_var_int(level);
                kept += 1;
            }
            out.put_len(kept);
            out.put_slice(&body);
            if flag {
                out.put_bool(true);
            }
        }
        "dyed_color" => {
            copy(r, 4, out)?;
            if flag {
                out.put_bool(true);
            }
        }
        "custom_model_data" => {
            let floats = r.get_len()?;
            let mut first = None;
            let mut body = Vec::new();
            body.put_len(floats);
            for _ in 0..floats {
                let f = r.get_f32()?;
                first.get_or_insert(f);
                body.put_f32(f);
            }
            copy_list(r, &mut body, |r, o| copy(r, 1, o))?;
            copy_list(r, &mut body, copy_str)?;
            copy_list(r, &mut body, |r, o| copy(r, 4, o))?;
            if client >= V1_21_4 {
                out.put_slice(&body);
            } else {
                let Some(first) = first else {
                    return Some(false);
                };
                out.put_var_int(first as i32);
            }
        }
        "potion_contents" => {
            if r.get_bool()? {
                let id = r.get_var_int()?;
                match ctx.t.registry("potion")?.get(id) {
                    Some(id) => {
                        out.put_bool(true);
                        out.put_var_int(id);
                    }
                    None => out.put_bool(false),
                }
            } else {
                out.put_bool(false);
            }
            if copy_bool(r, out)? {
                copy(r, 4, out)?;
            }
            mob_effects(ctx, r, out)?;
            let has_name = r.get_bool()?;
            let custom = if has_name { Some(r.get_str()?) } else { None };
            if client >= V1_21_2 {
                out.put_bool(has_name);
                if let Some(s) = custom {
                    out.put_str(s);
                }
            }
        }
        "suspicious_stew_effects" => {
            let n = r.get_len()?;
            let mut body = Vec::new();
            let mut kept = 0;
            for _ in 0..n {
                let (id, duration) = (r.get_var_int()?, r.get_var_int()?);
                let Some(id) = ctx.t.registry("mob_effect")?.get(id) else {
                    continue;
                };
                body.put_var_int(id);
                body.put_var_int(duration);
                kept += 1;
            }
            out.put_len(kept);
            out.put_slice(&body);
        }
        "pot_decorations" => {
            // 26.3→26.2 (ported, see NOTICE): four optional
            // item templates (back, left, right, front) became a list of items.
            let start = *r;
            let mut sides = [None; 4];
            for side in &mut sides {
                if r.get_bool()? {
                    *side = Some(r.get_var_int()?);
                    r.get_var_int()?;
                    patch(ctx, r, &mut Vec::new(), false)?;
                }
            }
            if client >= V26_3 {
                out.put_slice(start.get(..start.len() - r.len())?);
            } else {
                let t = ctx.t;
                let brick = t.server.registry("item").iter().position(|n| n == "brick");
                let brick = t.items.or(i32::try_from(brick?).ok()?, 0);
                out.put_len(sides.len());
                for side in sides {
                    out.put_var_int(side.map_or(brick, |id| t.items.or(id, brick)));
                }
            }
        }
        "block_state" => copy_list(r, out, |r, o| {
            copy_str(r, o)?;
            copy_str(r, o)
        })?,
        "entity_data" | "block_entity_data" => {
            let kind = r.get_var_int()?;
            let data = nbt::split(r)?;
            if client < V1_21_9 {
                return Some(false);
            }
            let registry = if name == "entity_data" {
                &ctx.t.entity_types
            } else {
                ctx.t.registry("block_entity_type")?
            };
            let Some(kind) = registry.get(kind) else {
                return Some(false);
            };
            out.put_var_int(kind);
            out.put_slice(data);
        }
        "food" => {
            copy_var_int(r, out)?;
            copy(r, 5, out)?;
            if client < V1_21_2 {
                out.put_f32(1.6);
                out.put_var_int(0);
                out.put_var_int(0);
            }
        }
        "consumable" => {
            // 1.21.2+. The `spear` animation (11) is new in 1.21.11; before, 5 is the spear/trident one.
            copy(r, 4, out)?;
            let animation = r.get_var_int()?;
            out.put_var_int(if animation == 11 && client < V1_21_11 {
                5
            } else {
                animation
            });
            sound_holder(ctx, r, out)?;
            copy(r, 1, out)?;
            consume_effects(ctx, r, out)?;
        }
        "death_protection" => consume_effects(ctx, r, out)?,
        "use_cooldown" => {
            copy(r, 4, out)?;
            opt(r, out, copy_str)?;
        }
        "damage_resistant" => {
            // 26.1→1.21.11 (ported, see NOTICE): a damage type tag before 26.1.
            let set = read_set(r)?;
            if !synced_set(ctx, "damage_type", &set, out) {
                return Some(false);
            }
        }
        "damage_type" => {
            // 26.1→1.21.11: `Either<id, name>` before 26.1.
            let Some(id) = dynamic_id(ctx, "damage_type", r.get_var_int()?) else {
                return Some(false);
            };
            if client < V26_1 {
                out.put_bool(true);
            }
            out.put_var_int(id);
        }
        "tool" => {
            // 1.21.5 added `can_destroy_blocks_in_creative` (ported, see NOTICE).
            let blocks = &ctx.t.blocks;
            copy_list(r, out, |r, o| {
                put_set(&read_set(r)?, o, &mut |id| blocks.get(id));
                opt(r, o, |r, o| copy(r, 4, o))?;
                opt(r, o, |r, o| copy(r, 1, o))
            })?;
            copy(r, 4, out)?;
            copy_var_int(r, out)?;
            let creative = r.get_bool()?;
            if client >= V1_21_5 {
                out.put_bool(creative);
            }
        }
        "weapon" => {
            copy_var_int(r, out)?;
            copy(r, 4, out)?;
        }
        "equippable" => {
            // `equip_on_interact` since 1.21.5, shearing since 1.21.6 (ported, see NOTICE).
            let slot = copy_var_int(r, out)?;
            sound_holder(ctx, r, out)?;
            opt(r, out, copy_str)?;
            opt(r, out, copy_str)?;
            let types = &ctx.t.entity_types;
            opt(r, out, |r, o| {
                put_set(&read_set(r)?, o, &mut |id| types.get(id));
                Some(())
            })?;
            copy(r, 3, out)?;
            let interact = r.get_bool()?;
            let shearable = r.get_bool()?;
            let mut shear_sound = Vec::new();
            sound_holder(ctx, r, &mut shear_sound)?;
            if client >= V1_21_5 {
                out.put_bool(interact);
            }
            if client >= V1_21_6 {
                out.put_bool(shearable);
                out.put_slice(&shear_sound);
            }
            // The saddle slot is new in 1.21.5.
            if slot > 6 && client < V1_21_5 {
                return Some(false);
            }
        }
        "repairable" => {
            let items = &ctx.t.items;
            put_set(&read_set(r)?, out, &mut |id| items.get(id));
        }
        "blocks_attacks" => {
            // 26.1→1.21.11 (ported, see NOTICE): `bypassed_by` was a tag.
            copy(r, 8, out)?;
            let n = r.get_len()?;
            out.put_len(n);
            for _ in 0..n {
                copy(r, 4, out)?;
                if r.get_bool()? {
                    let set = read_set(r)?;
                    out.put_bool(true);
                    put_set(&set, out, &mut |id| dynamic_id(ctx, "damage_type", id));
                } else {
                    out.put_bool(false);
                }
                copy(r, 8, out)?;
            }
            copy(r, 12, out)?;
            if r.get_bool()? {
                let set = read_set(r)?;
                let mut v = Vec::new();
                if synced_set(ctx, "damage_type", &set, &mut v) {
                    out.put_bool(true);
                    out.put_slice(&v);
                } else {
                    out.put_bool(false);
                }
            } else {
                out.put_bool(false);
            }
            opt_sound(ctx, r, out)?;
            opt_sound(ctx, r, out)?;
        }
        "piercing_weapon" => {
            copy(r, 2, out)?;
            opt_sound(ctx, r, out)?;
            opt_sound(ctx, r, out)?;
        }
        "kinetic_weapon" => {
            copy_var_int(r, out)?;
            copy_var_int(r, out)?;
            for _ in 0..3 {
                opt(r, out, |r, o| {
                    copy_var_int(r, o)?;
                    copy(r, 8, o)
                })?;
            }
            copy(r, 8, out)?;
            opt_sound(ctx, r, out)?;
            opt_sound(ctx, r, out)?;
        }
        // 26.3 split `swing_animation`; older clients keep their default.
        "attack_animation" | "interact_animation" => {
            copy_var_int(r, out)?;
            copy_var_int(r, out)?;
            return Some(client >= V26_3);
        }
        "compostable" => skip_resolvable(r, 4)?,
        "cooking_fuel" | "brewing_fuel" => {
            skip_resolvable(r, 4)?;
            skip_resolvable(r, 4)?;
        }
        "mob_visibility" => {
            read_set(r)?;
            r.bytes(4)?;
        }
        "sign_text_front" | "sign_text_back" => {
            for _ in 0..4 {
                nbt::split(r)?;
            }
            skip_opt(r, |r| (0..4).try_for_each(|_| nbt::split(r).map(|_| ())))?;
            r.get_var_int()?;
            r.get_bool()?;
        }
        "can_place_on" | "can_break" => {
            skip_adventure_predicate(ctx, r)?;
            return Some(false);
        }
        "charged_projectiles" | "bundle_contents" => {
            // Lists of non-empty stacks: empty ones are left out.
            let n = r.get_len()?;
            let mut body = Vec::new();
            let mut kept = 0;
            for _ in 0..n {
                if nested(ctx, r, &mut body)? {
                    kept += 1;
                }
            }
            out.put_len(kept);
            out.put_slice(&body);
        }
        "use_remainder" | "sulfur_cube_content" => {
            if !nested(ctx, r, out)? {
                return Some(false);
            }
        }
        "container" => {
            // Slots by index: an empty one stays as an empty slot.
            let n = r.get_len()?;
            out.put_len(n);
            for _ in 0..n {
                let mut v = Vec::new();
                let present = r.get_bool()? && nested(ctx, r, &mut v)?;
                match NestedFormat::of(client) {
                    NestedFormat::Template => {
                        out.put_bool(present);
                        out.put_slice(&v);
                    }
                    NestedFormat::Stack if present => out.put_slice(&v),
                    NestedFormat::Stack => out.put_var_int(0),
                }
            }
        }
        "banner_patterns" => {
            let n = r.get_len()?;
            out.put_len(n);
            for _ in 0..n {
                let holder = r.get_var_int()?;
                if holder == 0 {
                    out.put_var_int(0);
                    copy_str(r, out)?;
                    copy_str(r, out)?;
                } else {
                    let id = holder - 1;
                    let id = ctx.dynamic("banner_pattern").map_or(id, |m| m.or(id, 0));
                    out.put_var_int(id + 1);
                }
                copy_var_int(r, out)?;
            }
        }
        "trim" => {
            // Inline materials and patterns are left out (26.3 changed the material's).
            let material = synced_holder(ctx, "trim_material", r, |r| {
                skip_str(r)?;
                nbt::split(r).map(|_| ())
            })?;
            let pattern = synced_holder(ctx, "trim_pattern", r, |r| {
                skip_str(r)?;
                nbt::split(r)?;
                r.get_bool().map(|_| ())
            })?;
            let (Some(material), Some(pattern)) = (material, pattern) else {
                return Some(false);
            };
            out.put_var_int(material + 1);
            out.put_var_int(pattern + 1);
            if flag {
                out.put_bool(true);
            }
        }
        "instrument" => {
            // 26.3 added the inline instrument's durability damage; 1.21.5-1.21.11 wrap
            // the holder in an `Either` (ported, see NOTICE).
            let Some(id) = synced_holder(ctx, "instrument", r, |r| {
                skip_sound(r)?;
                r.bytes(8)?;
                r.get_var_int()?;
                nbt::split(r).map(|_| ())
            })?
            else {
                return Some(false);
            };
            if (V1_21_5..V26_1).contains(&client) {
                out.put_bool(true);
            }
            out.put_var_int(id + 1);
        }
        "provides_trim_material" => {
            let Some(id) = synced_holder(ctx, "trim_material", r, |r| {
                skip_str(r)?;
                nbt::split(r).map(|_| ())
            })?
            else {
                return Some(false);
            };
            if client < V26_1 {
                out.put_bool(true);
            }
            out.put_var_int(id + 1);
        }
        "jukebox_playable" => {
            // 26.1→1.21.11: an `Either` holder, with a tooltip flag before 1.21.5.
            let Some(id) = synced_holder(ctx, "jukebox_song", r, |r| {
                skip_sound(r)?;
                nbt::split(r)?;
                r.bytes(4)?;
                r.get_var_int().map(|_| ())
            })?
            else {
                return Some(false);
            };
            if client < V26_1 {
                out.put_bool(true);
            }
            out.put_var_int(id + 1);
            if flag {
                out.put_bool(true);
            }
        }
        "provides_banner_patterns" => {
            // 26.1→1.21.11: a tag before 26.1.
            let set = read_set(r)?;
            if !synced_set(ctx, "banner_pattern", &set, out) {
                return Some(false);
            }
        }
        "writable_book_content" => copy_list(r, out, |r, o| {
            copy_str(r, o)?;
            opt(r, o, copy_str)
        })?,
        "written_book_content" => {
            copy_str(r, out)?;
            opt(r, out, copy_str)?;
            copy_str(r, out)?;
            copy_var_int(r, out)?;
            copy_list(r, out, |r, o| {
                nbt::text(client, r, o)?;
                opt(r, o, |r, o| nbt::text(client, r, o))
            })?;
            copy(r, 1, out)?;
        }
        "firework_explosion" => firework_explosion(r, out)?,
        "fireworks" => {
            copy_var_int(r, out)?;
            copy_list(r, out, firework_explosion)?;
        }
        "lodestone_tracker" => {
            opt(r, out, |r, o| {
                copy_str(r, o)?;
                copy(r, 8, o)
            })?;
            copy(r, 1, out)?;
        }
        "profile" => profile(ctx, r, out)?,
        "bees" => {
            // 1.21.9 added the entity type (ported, see NOTICE).
            let n = r.get_len()?;
            out.put_len(n);
            for _ in 0..n {
                let kind = r.get_var_int()?;
                if client >= V1_21_9 {
                    out.put_var_int(ctx.t.entity_types.or(kind, 0));
                }
                nbt::copy(r, out)?;
                copy_var_int(r, out)?;
                copy_var_int(r, out)?;
            }
        }
        "attribute_modifiers" => {
            let attributes = ctx.t.registry("attribute")?;
            let n = r.get_len()?;
            let mut body = Vec::new();
            let mut kept = 0;
            for _ in 0..n {
                let id = r.get_var_int()?;
                let mut m = Vec::new();
                copy_str(r, &mut m)?;
                copy(r, 8, &mut m)?;
                copy_var_int(r, &mut m)?;
                copy_var_int(r, &mut m)?;
                let display = r.get_var_int()?;
                let text = if display == 2 {
                    Some(nbt::split(r)?)
                } else {
                    None
                };
                if client >= V1_21_6 {
                    m.put_var_int(display);
                    if let Some(text) = text {
                        m.put_slice(text);
                    }
                }
                let Some(id) = attributes.get(id) else {
                    continue;
                };
                body.put_var_int(id);
                body.put_slice(&m);
                kept += 1;
            }
            out.put_len(kept);
            out.put_slice(&body);
            if flag {
                out.put_bool(true);
            }
        }
        "break_sound" => sound_holder(ctx, r, out)?,
        "villager/variant" => {
            let id = r.get_var_int()?;
            out.put_var_int(ctx.t.registry("villager_type")?.or(id, 0));
        }
        "painting/variant" => {
            let Some(id) = synced_holder(ctx, "painting_variant", r, |r| {
                r.get_var_int()?;
                r.get_var_int()?;
                skip_str(r)?;
                skip_opt(r, |r| nbt::split(r).map(|_| ()))?;
                skip_opt(r, |r| nbt::split(r).map(|_| ()))
            })?
            else {
                return Some(false);
            };
            out.put_var_int(id + 1);
        }
        "chicken/variant" | "zombie_nautilus/variant" => {
            // 26.1→1.21.11: `Either<id, name>` before 26.1.
            let registry = name.replace('/', "_");
            let Some(id) = dynamic_id(ctx, &registry, r.get_var_int()?) else {
                return Some(false);
            };
            if client < V26_1 {
                out.put_bool(true);
            }
            out.put_var_int(id);
        }
        // Entity variants of synced registries (1.21.5+).
        n if n.contains('/') => {
            let registry = n.replace('/', "_");
            let Some(id) = dynamic_id(ctx, &registry, r.get_var_int()?) else {
                return Some(false);
            };
            out.put_var_int(id);
        }
        _ => return None,
    }
    Some(true)
}

fn firework_explosion(r: &mut &[u8], out: &mut Vec<u8>) -> Option<()> {
    copy_var_int(r, out)?;
    copy_list(r, out, |r, o| copy(r, 4, o))?;
    copy_list(r, out, |r, o| copy(r, 4, o))?;
    copy(r, 2, out)
}
