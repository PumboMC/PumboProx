//! Login and respawn, the spawn position, the player's position and rotation, and the time.

use crate::Ctx;
use crate::version::{V1_21_2, V1_21_9, V26_1, V26_2, V26_3};
use crate::wire::{Get, Put, copy, copy_bool, copy_str, copy_var_int};

// ---------------------------------------------------------------- spawn info

/// The spawn info shared by `login` and `respawn`, up to the sea level.
fn spawn_info(ctx: &mut Ctx<'_>, r: &mut &[u8], out: &mut Vec<u8>) -> Option<()> {
    let client = ctx.client();
    let dimension = r.get_var_int()?;
    out.put_var_int(
        ctx.dynamic("dimension_type")
            .map_or(dimension, |m| m.or(dimension, 0)),
    );
    copy_str(r, out)?;
    copy(r, 8, out)?;
    // Game modes: VarInt since 26.3 (previous as ID + 1, 0 = none); byte and signed byte before.
    let game_mode = r.get_var_int()?;
    let previous = r.get_var_int()?;
    if client >= V26_3 {
        out.put_var_int(game_mode);
        out.put_var_int(previous);
    } else {
        out.put_u8(game_mode as u8);
        out.put_i8((previous - 1) as i8);
    }
    copy(r, 2, out)?;
    if copy_bool(r, out)? {
        copy_str(r, out)?;
        copy(r, 8, out)?;
    }
    copy_var_int(r, out)?;
    let sea_level = r.get_var_int()?;
    if client >= V1_21_2 {
        out.put_var_int(sea_level);
    }
    Some(())
}

pub(super) fn login(ctx: &mut Ctx<'_>, mut r: &[u8]) -> Option<Vec<u8>> {
    let client = ctx.client();
    ctx.s.loaded_sent = false;
    // A new play session: the client's player list starts empty.
    ctx.s.players.clear();
    let mut out = Vec::with_capacity(r.len());
    let id = r.get_i32()?;
    out.put_i32(id);
    if let Some(player) = ctx
        .t
        .server
        .registry("entity_type")
        .iter()
        .position(|n| n == "player")
    {
        ctx.s.entities.insert(id, i32::try_from(player).ok()?);
    }
    copy(&mut r, 1, &mut out)?;
    let n = r.get_len()?;
    out.put_len(n);
    for _ in 0..n {
        copy_str(&mut r, &mut out)?;
    }
    for _ in 0..3 {
        copy_var_int(&mut r, &mut out)?;
    }
    copy(&mut r, 3, &mut out)?;
    spawn_info(ctx, &mut r, &mut out)?;
    let online_mode = r.get_bool()?;
    if client >= V26_2 {
        out.put_bool(online_mode);
    }
    copy(&mut r, 1, &mut out)?;
    Some(out)
}

pub(super) fn respawn(ctx: &mut Ctx<'_>, mut r: &[u8]) -> Option<Vec<u8>> {
    ctx.s.loaded_sent = false;
    let mut out = Vec::with_capacity(r.len());
    spawn_info(ctx, &mut r, &mut out)?;
    copy(&mut r, 1, &mut out)?;
    Some(out)
}

/// `set_default_spawn_position`: dimension and pitch since 1.21.9.
pub(super) fn spawn_position(ctx: &mut Ctx<'_>, mut r: &[u8]) -> Option<Vec<u8>> {
    if ctx.client() >= V1_21_9 {
        return Some(r.to_vec());
    }
    r.get_str()?;
    let mut out = Vec::with_capacity(12);
    copy(&mut r, 12, &mut out)?;
    Some(out)
}

/// `player_position`: before 1.21.2 the flags are a byte, the teleport ID comes
/// last and there is no velocity. The target is kept for the 26.3 confirmation.
pub(super) fn player_position(ctx: &mut Ctx<'_>, mut r: &[u8]) -> Option<Vec<u8>> {
    let teleport = r.get_var_int()?;
    let pos = [r.get_f64()?, r.get_f64()?, r.get_f64()?];
    let velocity = r.bytes(24)?;
    let rot = [r.get_f32()?, r.get_f32()?];
    let flags = r.get_i32()?;
    // Bits 0..2 relative position, 3..4 relative rotation.
    let mut abs_pos = pos;
    for (i, p) in abs_pos.iter_mut().enumerate() {
        if flags & (1 << i) != 0 {
            *p += ctx.s.position.get(i).copied().unwrap_or(0.0);
        }
    }
    let mut abs_rot = rot;
    for (i, a) in abs_rot.iter_mut().enumerate() {
        if flags & (1 << (3 + i)) != 0 {
            *a += ctx.s.rotation.get(i).copied().unwrap_or(0.0);
        }
    }
    if ctx.s.teleports.len() >= 16 {
        ctx.s.teleports.remove(0);
    }
    ctx.s.teleports.push((teleport, abs_pos, abs_rot));
    let mut out = Vec::with_capacity(64);
    if ctx.client() >= V1_21_2 {
        out.put_var_int(teleport);
        pos.iter().for_each(|c| out.put_f64(*c));
        out.put_slice(velocity);
        rot.iter().for_each(|c| out.put_f32(*c));
        out.put_i32(flags);
    } else {
        pos.iter().for_each(|c| out.put_f64(*c));
        rot.iter().for_each(|c| out.put_f32(*c));
        out.put_u8((flags & 0x1F) as u8);
        out.put_var_int(teleport);
    }
    Some(out)
}

/// `player_rotation` (1.21.2+): relative flags since 1.21.9; older clients get
/// absolute angles from the last known rotation.
pub(super) fn player_rotation(ctx: &mut Ctx<'_>, mut r: &[u8]) -> Option<Vec<u8>> {
    if ctx.client() >= V1_21_9 {
        return Some(r.to_vec());
    }
    let (yaw, rel_yaw, pitch, rel_pitch) =
        (r.get_f32()?, r.get_bool()?, r.get_f32()?, r.get_bool()?);
    let [base_yaw, base_pitch] = ctx.s.rotation;
    let yaw = if rel_yaw { yaw + base_yaw } else { yaw };
    let pitch = if rel_pitch { pitch + base_pitch } else { pitch };
    let mut out = Vec::with_capacity(8);
    out.put_f32(yaw);
    out.put_f32(pitch);
    Some(out)
}

/// `set_time`: since 26.1 world clocks; older clients get the overworld clock
/// as the time of day (negative before 1.21.2 when it does not advance).
pub(super) fn set_time(ctx: &mut Ctx<'_>, mut r: &[u8]) -> Option<Vec<u8>> {
    let client = ctx.client();
    let age = r.get_i64()?;
    let n = r.get_len()?;
    let mut clocks = Vec::with_capacity(n.min(8));
    for _ in 0..n {
        clocks.push((
            r.get_var_int()?,
            r.get_var_long()?,
            r.get_f32()?,
            r.get_f32()?,
        ));
    }
    let mut out = Vec::with_capacity(32);
    out.put_i64(age);
    if client >= V26_1 {
        let mut kept = Vec::new();
        for (id, ticks, partial, rate) in clocks {
            let Some(id) = ctx.dynamic("world_clock").map_or(Some(id), |m| m.get(id)) else {
                continue;
            };
            kept.push((id, ticks, partial, rate));
        }
        out.put_len(kept.len());
        for (id, ticks, partial, rate) in kept {
            out.put_var_int(id);
            out.put_var_long(ticks);
            out.put_f32(partial);
            out.put_f32(rate);
        }
        return Some(out);
    }
    let overworld = ctx
        .s
        .server_registries
        .get("world_clock")
        .and_then(|e| e.iter().position(|n| n == "minecraft:overworld"))
        .and_then(|i| i32::try_from(i).ok())
        .unwrap_or(0);
    let clock = clocks.iter().find(|c| c.0 == overworld).or(clocks.first());
    let (ticks, advancing) = match clock {
        Some(&(_, ticks, _, rate)) => {
            ctx.s.day_time = Some((ticks, rate > 0.0));
            (ticks, rate > 0.0)
        }
        None => ctx.s.day_time.unwrap_or((age, true)),
    };
    if client >= V1_21_2 {
        out.put_i64(ticks);
        out.put_bool(advancing);
    } else {
        out.put_i64(if advancing { ticks } else { -ticks.max(1) });
    }
    Some(out)
}
