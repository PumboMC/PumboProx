//! Sounds, particles and explosions.

use crate::version::{V1_21_4, V1_21_6, V26_3, eras};
use crate::wire::{Get, Put, copy, copy_bool, copy_str, copy_var_int};
use crate::{Ctx, item};

// ---------------------------------------------------------------- sounds and particles

const UI_SOURCE: i32 = 10;

/// A sound holder: registry IDs the client lacks become inline sounds by name.
pub(crate) fn sound_holder(ctx: &Ctx<'_>, r: &mut &[u8], out: &mut Vec<u8>) -> Option<()> {
    let holder = r.get_var_int()?;
    if holder == 0 {
        out.put_var_int(0);
        copy_str(r, out)?;
        if copy_bool(r, out)? {
            copy(r, 4, out)?;
        }
        return Some(());
    }
    match ctx.t.registry("sound_event")?.get(holder - 1) {
        Some(id) => out.put_var_int(id + 1),
        None => {
            let name = ctx
                .t
                .server
                .registry("sound_event")
                .get(usize::try_from(holder - 1).ok()?)?;
            out.put_var_int(0);
            out.put_str(&full(name));
            out.put_bool(false);
        }
    }
    Some(())
}

fn full(name: &str) -> String {
    if name.contains(':') {
        name.to_string()
    } else {
        format!("minecraft:{name}")
    }
}

fn sound_source(ctx: &Ctx<'_>, r: &mut &[u8], out: &mut Vec<u8>) -> Option<()> {
    let source = r.get_var_int()?;
    out.put_var_int(if source == UI_SOURCE && ctx.client() < V1_21_6 {
        0
    } else {
        source
    });
    Some(())
}

/// `sound` and `sound_entity`: holder and source, the rest unchanged.
pub(super) fn sound(ctx: &mut Ctx<'_>, mut r: &[u8]) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(r.len() + 32);
    sound_holder(ctx, &mut r, &mut out)?;
    sound_source(ctx, &mut r, &mut out)?;
    out.put_slice(r);
    Some(out)
}

pub(super) fn stop_sound(ctx: &mut Ctx<'_>, mut r: &[u8]) -> Option<Vec<u8>> {
    let flags = r.get_u8()?;
    let mut out = vec![flags];
    if flags & 1 != 0 {
        sound_source(ctx, &mut r, &mut out)?;
    }
    out.put_slice(r);
    Some(out)
}

eras! {
    enum ParticleFormat {
        V1_21 = V1_21,
        /// Dust colors are packed RGB ints.
        V1_21_2 = V1_21_2,
        /// Effect, instant effect, dragon breath and flash gained options.
        V1_21_9 = V1_21_9,
    }
}

fn rgb_floats(color: i32, out: &mut Vec<u8>) {
    for shift in [16, 8, 0] {
        out.put_f32(((color >> shift) & 0xFF) as f32 / 255.0);
    }
}

/// Reads one server particle (type and options) and writes the client's.
pub(crate) fn particle(ctx: &mut Ctx<'_>, r: &mut &[u8], out: &mut Vec<u8>) -> Option<()> {
    let format = ParticleFormat::of(ctx.client());
    let id = r.get_var_int()?;
    let name = ctx
        .t
        .server
        .registry("particle_type")
        .get(usize::try_from(id).ok()?)?
        .clone();
    let client_id = ctx.t.registry("particle_type")?.get(id)?;
    let short = |n: &str| n.strip_prefix("minecraft:").unwrap_or(n).to_string();
    let stand_in = short(
        ctx.t
            .client
            .registry("particle_type")
            .get(usize::try_from(client_id).ok()?)?,
    );
    let name = short(&name);
    // A stand-in (from the mappings, see NOTICE) keeps the options when their layout is
    // the same and drops them when it has none; otherwise it is not sent.
    let same_options = options(&stand_in) == options(&name);
    if !same_options && !options(&stand_in).is_empty() {
        return None;
    }
    out.put_var_int(client_id);
    let options_start = out.len();
    match name.as_str() {
        "block" | "block_marker" | "falling_dust" | "dust_pillar" | "block_crumble" => {
            out.put_var_int(ctx.t.block_state(r.get_var_int()?));
        }
        "dust" => {
            let color = r.get_i32()?;
            if format >= ParticleFormat::V1_21_2 {
                out.put_i32(color);
            } else {
                rgb_floats(color, out);
            }
            copy(r, 4, out)?;
        }
        "dust_color_transition" => {
            let (from, to) = (r.get_i32()?, r.get_i32()?);
            if format >= ParticleFormat::V1_21_2 {
                out.put_i32(from);
                out.put_i32(to);
            } else {
                rgb_floats(from, out);
                rgb_floats(to, out);
            }
            copy(r, 4, out)?;
        }
        "entity_effect" | "tinted_leaves" => copy(r, 4, out)?,
        "effect" | "instant_effect" => {
            let options = r.bytes(8)?;
            if format >= ParticleFormat::V1_21_9 {
                out.put_slice(options);
            }
        }
        "dragon_breath" | "flash" => {
            let options = r.bytes(4)?;
            if format >= ParticleFormat::V1_21_9 {
                out.put_slice(options);
            }
        }
        "sculk_charge" => copy(r, 4, out)?,
        "shriek" => {
            copy_var_int(r, out)?;
        }
        "item" => item::stack(ctx, r, out)?,
        "vibration" => {
            match copy_var_int(r, out)? {
                0 => copy(r, 8, out)?,
                _ => {
                    copy_var_int(r, out)?;
                    copy(r, 4, out)?;
                }
            }
            copy_var_int(r, out)?;
        }
        "trail" => {
            copy(r, 28, out)?;
            copy_var_int(r, out)?;
        }
        "geyser" | "geyser_plume" => copy(r, 4, out)?,
        "geyser_base" | "geyser_poof" => copy(r, 8, out)?,
        // Particles without options, or new ones whose options are unknown (a new
        // particle with options needs a branch here and in `options`).
        _ => {}
    }
    if !same_options {
        out.truncate(options_start);
    }
    Some(())
}

/// Particles sharing an option layout (ported, see NOTICE);
/// empty for those without options.
fn options(particle: &str) -> &str {
    match particle {
        "block" | "block_marker" | "falling_dust" | "dust_pillar" | "block_crumble" => "block",
        "entity_effect" | "tinted_leaves" => "color",
        "dust"
        | "dust_color_transition"
        | "effect"
        | "instant_effect"
        | "dragon_breath"
        | "flash"
        | "sculk_charge"
        | "shriek"
        | "item"
        | "vibration"
        | "trail"
        | "geyser"
        | "geyser_plume"
        | "geyser_base"
        | "geyser_poof" => particle,
        _ => "",
    }
}

/// `level_particles`: 26.3 moved the particle to the front, split the speed per
/// axis, made the count a VarInt and added a randomization type.
pub(super) fn level_particles(ctx: &mut Ctx<'_>, payload: &[u8]) -> Option<Vec<u8>> {
    if ctx.client() >= V26_3 {
        return Some(payload.to_vec());
    }
    // The same repair as for 26.3 clients in the proxy.
    let id = { payload }.get_var_int()?;
    let trail = ctx
        .t
        .server
        .registry("particle_type")
        .get(usize::try_from(id).ok()?)
        .is_some_and(|n| n.strip_prefix("minecraft:").unwrap_or(n) == "trail");
    let fixed = trail
        .then(|| pumbo_protocol::packets::particles::add_trail_options(payload, id, true))
        .flatten();
    let mut r = fixed.as_deref().unwrap_or(payload);
    let mut particle_out = Vec::new();
    particle(ctx, &mut r, &mut particle_out)?;
    let (limiter, always) = (r.get_bool()?, r.get_bool()?);
    let pos = r.bytes(24)?;
    let offset = [r.get_f32()?, r.get_f32()?, r.get_f32()?];
    let speed = [r.get_f32()?, r.get_f32()?, r.get_f32()?];
    let count = r.get_var_int()?;
    let (offset, max_speed) = if speed[0] == speed[1] && speed[1] == speed[2] {
        (offset, speed[0])
    } else if count <= 0 {
        // A count of 0 uses offset * speed as the velocity.
        (
            [
                offset[0] * speed[0],
                offset[1] * speed[1],
                offset[2] * speed[2],
            ],
            1.0,
        )
    } else {
        // Per-axis speeds need one packet per particle; the X speed stands for all.
        (offset, speed[0])
    };
    let mut out = Vec::with_capacity(64);
    out.put_bool(limiter);
    if ctx.client() >= V1_21_4 {
        out.put_bool(always);
    }
    out.put_slice(pos);
    offset.iter().for_each(|v| out.put_f32(*v));
    out.put_f32(max_speed);
    out.put_i32(count);
    out.put_slice(&particle_out);
    Some(out)
}

eras! {
    enum ExplosionFormat {
        /// Radius, affected blocks, motion floats, small and large particles.
        V1_21 = V1_21,
        /// Optional knockback (floats), one particle.
        V1_21_2 = V1_21_2,
        /// Knockback as doubles.
        V1_21_4 = V1_21_4,
        /// Radius, block count, block particles.
        V1_21_9 = V1_21_9,
        /// Play sound flag.
        V26_3 = V26_3,
    }
}

pub(super) fn explode(ctx: &mut Ctx<'_>, mut r: &[u8]) -> Option<Vec<u8>> {
    let format = ExplosionFormat::of(ctx.client());
    if format == ExplosionFormat::V26_3 {
        return Some(r.to_vec());
    }
    let center = r.bytes(24)?;
    let radius = r.get_f32()?;
    let blocks = r.get_i32()?;
    let knockback = if r.get_bool()? {
        Some([r.get_f64()?, r.get_f64()?, r.get_f64()?])
    } else {
        None
    };
    let mut particle_out = Vec::new();
    particle(ctx, &mut r, &mut particle_out)?;
    let mut sound_out = Vec::new();
    sound_holder(ctx, &mut r, &mut sound_out)?;
    let n = r.get_len()?;
    let mut block_particles = Vec::new();
    for _ in 0..n {
        particle(ctx, &mut r, &mut block_particles)?;
        copy(&mut r, 8, &mut block_particles)?;
        copy_var_int(&mut r, &mut block_particles)?;
    }
    if !r.get_bool()? {
        sound_out.clear();
        sound_out.put_var_int(0);
        sound_out.put_str("minecraft:intentionally_empty");
        sound_out.put_bool(false);
    }
    let mut out = Vec::with_capacity(64);
    out.put_slice(center);
    match format {
        ExplosionFormat::V1_21 => {
            out.put_f32(radius);
            out.put_var_int(0);
            knockback
                .unwrap_or_default()
                .iter()
                .for_each(|v| out.put_f32(*v as f32));
            out.put_var_int(0);
            out.put_slice(&particle_out);
            out.put_slice(&particle_out);
        }
        ExplosionFormat::V1_21_2 | ExplosionFormat::V1_21_4 => {
            out.put_bool(knockback.is_some());
            for v in knockback.unwrap_or_default() {
                if format == ExplosionFormat::V1_21_2 {
                    out.put_f32(v as f32);
                } else {
                    out.put_f64(v);
                }
            }
            out.put_slice(&particle_out);
        }
        ExplosionFormat::V1_21_9 | ExplosionFormat::V26_3 => {
            out.put_f32(radius);
            out.put_i32(blocks);
            out.put_bool(knockback.is_some());
            knockback
                .unwrap_or_default()
                .iter()
                .for_each(|v| out.put_f64(*v));
            out.put_slice(&particle_out);
        }
    }
    out.put_slice(&sound_out);
    if format >= ExplosionFormat::V1_21_9 {
        out.put_len(n);
        out.put_slice(&block_particles);
    }
    Some(out)
}
