//! The scoreboard: objectives, teams and the display slot.

use pumbo_nbt::Tag;

use super::super::{Ctx, Packet, Text};
use crate::PacketKind;
use crate::types::{DecodeError, EncodeError, MAX_STRING, Reader, WriteExt};

/// How scores of an objective are shown.
#[derive(Debug, Clone, PartialEq)]
pub enum NumberFormat {
    Blank,
    /// Style compound (text component styling fields).
    Styled(Tag),
    Fixed(Text),
}

/// Display part of `set_objective` (create and update).
#[derive(Debug, Clone, PartialEq)]
pub struct ObjectiveDisplay {
    pub title: Text,
    /// 0 integer, 1 hearts.
    pub render_type: i32,
    pub number_format: Option<NumberFormat>,
}

/// `set_objective`.
#[derive(Debug, Clone, PartialEq)]
pub struct SetObjective {
    pub name: String,
    /// 0 create, 1 remove, 2 update.
    pub method: i8,
    pub display: Option<ObjectiveDisplay>,
}

impl Packet for SetObjective {
    const KIND: PacketKind = PacketKind::SetObjective;
    fn decode(r: &mut Reader<'_>, ctx: &Ctx<'_>) -> Result<Self, DecodeError> {
        let name = r.string(MAX_STRING)?;
        let method = r.i8()?;
        let display = match method {
            0 | 2 => Some(ObjectiveDisplay {
                title: r.nbt_required(ctx.nbt)?,
                render_type: r.varint()?,
                number_format: r.option(|r| {
                    Ok(match r.varint()? {
                        0 => NumberFormat::Blank,
                        1 => NumberFormat::Styled(r.nbt_required(ctx.nbt)?),
                        2 => NumberFormat::Fixed(r.nbt_required(ctx.nbt)?),
                        _ => return Err(DecodeError::Invalid("number format")),
                    })
                })?,
            }),
            1 => None,
            _ => return Err(DecodeError::Invalid("objective method")),
        };
        Ok(Self {
            name,
            method,
            display,
        })
    }
    fn encode(&self, out: &mut Vec<u8>, _: &Ctx<'_>) -> Result<(), EncodeError> {
        out.put_string(&self.name, MAX_STRING)?;
        out.put_i8(self.method);
        match (self.method, &self.display) {
            (0 | 2, Some(d)) => {
                out.put_nbt(Some(&d.title))?;
                out.put_varint(d.render_type);
                out.put_bool(d.number_format.is_some());
                match &d.number_format {
                    None => {}
                    Some(NumberFormat::Blank) => out.put_varint(0),
                    Some(NumberFormat::Styled(s)) => {
                        out.put_varint(1);
                        out.put_nbt(Some(s))?;
                    }
                    Some(NumberFormat::Fixed(t)) => {
                        out.put_varint(2);
                        out.put_nbt(Some(t))?;
                    }
                }
            }
            (1, None) => {}
            _ => return Err(EncodeError::Invalid("objective method and display")),
        }
        Ok(())
    }
}

/// Name-tag visibility or collision rule: a string before 770, an enum after.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TeamRule {
    Name(String),
    Id(i32),
}

/// Team parameters (create and update).
#[derive(Debug, Clone, PartialEq)]
pub struct TeamParameters {
    pub display_name: Text,
    pub friendly_flags: u8,
    pub name_tag_visibility: TeamRule,
    pub collision_rule: TeamRule,
    /// Formatting color ID; `None` only from 776 (before, 21 means reset).
    pub color: Option<i32>,
    pub prefix: Text,
    pub suffix: Text,
}

/// `set_player_team`.
#[derive(Debug, Clone, PartialEq)]
pub struct SetPlayerTeam {
    pub name: String,
    /// 0 create, 1 remove, 2 update, 3 add entities, 4 remove entities.
    pub method: i8,
    pub parameters: Option<TeamParameters>,
    pub entities: Vec<String>,
}

fn read_rule(r: &mut Reader<'_>, ctx: &Ctx<'_>) -> Result<TeamRule, DecodeError> {
    Ok(if ctx.features.team_rules_varint {
        TeamRule::Id(r.varint()?)
    } else {
        TeamRule::Name(r.string(40)?)
    })
}

fn read_color(r: &mut Reader<'_>, ctx: &Ctx<'_>) -> Result<Option<i32>, DecodeError> {
    if ctx.features.team_color_optional {
        r.option(Reader::varint)
    } else {
        Ok(Some(r.varint()?))
    }
}

fn write_color(out: &mut Vec<u8>, color: Option<i32>, ctx: &Ctx<'_>) {
    if ctx.features.team_color_optional {
        out.put_bool(color.is_some());
        if let Some(c) = color {
            out.put_varint(c);
        }
    } else {
        out.put_varint(color.unwrap_or(21));
    }
}

fn write_rule(out: &mut Vec<u8>, rule: &TeamRule, ctx: &Ctx<'_>) -> Result<(), EncodeError> {
    match (rule, ctx.features.team_rules_varint) {
        (TeamRule::Id(id), true) => out.put_varint(*id),
        (TeamRule::Name(s), false) => out.put_string(s, 40)?,
        _ => return Err(EncodeError::Invalid("team rule form for this version")),
    }
    Ok(())
}

impl TeamParameters {
    fn decode(r: &mut Reader<'_>, ctx: &Ctx<'_>) -> Result<Self, DecodeError> {
        let display_name = r.nbt_required(ctx.nbt)?;
        if ctx.features.team_prefix_first {
            let prefix = r.nbt_required(ctx.nbt)?;
            let suffix = r.nbt_required(ctx.nbt)?;
            let name_tag_visibility = read_rule(r, ctx)?;
            let collision_rule = read_rule(r, ctx)?;
            let color = read_color(r, ctx)?;
            let friendly_flags = r.u8()?;
            Ok(Self {
                display_name,
                friendly_flags,
                name_tag_visibility,
                collision_rule,
                color,
                prefix,
                suffix,
            })
        } else {
            let friendly_flags = r.u8()?;
            let name_tag_visibility = read_rule(r, ctx)?;
            let collision_rule = read_rule(r, ctx)?;
            let color = read_color(r, ctx)?;
            let prefix = r.nbt_required(ctx.nbt)?;
            let suffix = r.nbt_required(ctx.nbt)?;
            Ok(Self {
                display_name,
                friendly_flags,
                name_tag_visibility,
                collision_rule,
                color,
                prefix,
                suffix,
            })
        }
    }

    fn encode(&self, out: &mut Vec<u8>, ctx: &Ctx<'_>) -> Result<(), EncodeError> {
        out.put_nbt(Some(&self.display_name))?;
        if ctx.features.team_prefix_first {
            out.put_nbt(Some(&self.prefix))?;
            out.put_nbt(Some(&self.suffix))?;
            write_rule(out, &self.name_tag_visibility, ctx)?;
            write_rule(out, &self.collision_rule, ctx)?;
            write_color(out, self.color, ctx);
            out.put_u8(self.friendly_flags);
        } else {
            out.put_u8(self.friendly_flags);
            write_rule(out, &self.name_tag_visibility, ctx)?;
            write_rule(out, &self.collision_rule, ctx)?;
            write_color(out, self.color, ctx);
            out.put_nbt(Some(&self.prefix))?;
            out.put_nbt(Some(&self.suffix))?;
        }
        Ok(())
    }
}

impl Packet for SetPlayerTeam {
    const KIND: PacketKind = PacketKind::SetPlayerTeam;
    fn decode(r: &mut Reader<'_>, ctx: &Ctx<'_>) -> Result<Self, DecodeError> {
        let name = r.string(MAX_STRING)?;
        let method = r.i8()?;
        if !(0..=4).contains(&method) {
            return Err(DecodeError::Invalid("team method"));
        }
        let parameters = if method == 0 || method == 2 {
            Some(TeamParameters::decode(r, ctx)?)
        } else {
            None
        };
        let entities = if method == 0 || method == 3 || method == 4 {
            let n = r.count(1 << 16, 1, "team entities")?;
            (0..n)
                .map(|_| r.string(MAX_STRING))
                .collect::<Result<_, _>>()?
        } else {
            Vec::new()
        };
        Ok(Self {
            name,
            method,
            parameters,
            entities,
        })
    }
    fn encode(&self, out: &mut Vec<u8>, ctx: &Ctx<'_>) -> Result<(), EncodeError> {
        out.put_string(&self.name, MAX_STRING)?;
        out.put_i8(self.method);
        match (self.method, &self.parameters) {
            (0 | 2, Some(p)) => p.encode(out, ctx)?,
            (1 | 3 | 4, None) => {}
            _ => return Err(EncodeError::Invalid("team method and parameters")),
        }
        if matches!(self.method, 0 | 3 | 4) {
            out.put_len(self.entities.len(), 1 << 16, "team entities")?;
            for e in &self.entities {
                out.put_string(e, MAX_STRING)?;
            }
        }
        Ok(())
    }
}

/// `set_display_objective`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SetDisplayObjective {
    pub slot: i32,
    pub name: String,
}

impl Packet for SetDisplayObjective {
    const KIND: PacketKind = PacketKind::SetDisplayObjective;
    fn decode(r: &mut Reader<'_>, _: &Ctx<'_>) -> Result<Self, DecodeError> {
        Ok(Self {
            slot: r.varint()?,
            name: r.string(MAX_STRING)?,
        })
    }
    fn encode(&self, out: &mut Vec<u8>, _: &Ctx<'_>) -> Result<(), EncodeError> {
        out.put_varint(self.slot);
        out.put_string(&self.name, MAX_STRING)
    }
}
