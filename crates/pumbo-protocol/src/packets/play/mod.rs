//! Play phase: the packets forwarding needs (§2.3).

mod chat;
mod hud;
mod login;
mod scoreboard;

pub use chat::*;
pub use hud::*;
pub use login::*;
pub(crate) use login::{put_game_modes, read_game_modes};
pub use scoreboard::*;

#[cfg(test)]
mod tests {
    use super::super::test_support::round_trip;
    use super::*;
    use pumbo_nbt::{Compound, Tag};
    use uuid::Uuid;

    use super::super::Text;
    use crate::types::Position;

    fn text(s: &str) -> Text {
        Tag::String(s.into())
    }

    #[test]
    fn login_in_every_layout() {
        for protocol in [767, 768, 775, 776, 777] {
            round_trip(
                &Login {
                    entity_id: 42,
                    hardcore: false,
                    dimensions: vec!["minecraft:overworld".into(), "minecraft:the_end".into()],
                    max_players: 20,
                    view_distance: 10,
                    simulation_distance: 8,
                    reduced_debug_info: false,
                    respawn_screen: true,
                    limited_crafting: false,
                    dimension_type: 0,
                    dimension: "minecraft:overworld".into(),
                    hashed_seed: -77,
                    game_mode: 1,
                    previous_game_mode: if protocol == 768 { None } else { Some(0) },
                    debug: false,
                    flat: true,
                    death_location: Some(DeathLocation {
                        dimension: "minecraft:overworld".into(),
                        position: Position { x: 1, y: -64, z: 3 },
                    }),
                    portal_cooldown: 0,
                    sea_level: if protocol >= 768 { 63 } else { 0 },
                    online_mode: protocol >= 776,
                    enforces_secure_chat: protocol == 777,
                },
                protocol,
            );
        }
    }

    #[test]
    fn round_trips() {
        round_trip(&StartConfiguration, 767);
        round_trip(&ConfigurationAcknowledged, 767);
        round_trip(&BundleDelimiter, 767);
        round_trip(
            &CommandSuggestions {
                id: 1,
                start: 5,
                length: 2,
                matches: vec![
                    Suggestion {
                        text: "lobby".into(),
                        tooltip: Some(text("Lobby")),
                    },
                    Suggestion {
                        text: "survival".into(),
                        tooltip: None,
                    },
                ],
            },
            777,
        );
        round_trip(
            &SystemChat {
                content: text("hi"),
                overlay: true,
            },
            777,
        );
        round_trip(&SetTitleText { text: text("t") }, 777);
        round_trip(&SetSubtitleText { text: text("s") }, 777);
        round_trip(&SetActionBarText { text: text("a") }, 777);
        round_trip(
            &SetTitlesAnimation {
                fade_in: 10,
                stay: 70,
                fade_out: 20,
            },
            777,
        );
        round_trip(&ClearTitles { reset: true }, 777);
        for action in [
            BossAction::Add {
                title: text("boss"),
                progress: 0.5,
                color: 2,
                overlay: 0,
                flags: 1,
            },
            BossAction::Remove,
            BossAction::UpdateProgress(1.0),
            BossAction::UpdateTitle(text("x")),
            BossAction::UpdateStyle {
                color: 1,
                overlay: 4,
            },
            BossAction::UpdateFlags(6),
        ] {
            round_trip(
                &BossEvent {
                    id: Uuid::from_u128(3),
                    action,
                },
                777,
            );
        }
        round_trip(
            &TabList {
                header: text("h"),
                footer: text("f"),
            },
            777,
        );
        for number_format in [
            None,
            Some(NumberFormat::Blank),
            Some(NumberFormat::Styled(Tag::Compound(Compound(vec![(
                "color".into(),
                Tag::String("red".into()),
            )])))),
            Some(NumberFormat::Fixed(text("-"))),
        ] {
            round_trip(
                &SetObjective {
                    name: "kills".into(),
                    method: 0,
                    display: Some(ObjectiveDisplay {
                        title: text("Kills"),
                        render_type: 0,
                        number_format,
                    }),
                },
                777,
            );
        }
        round_trip(
            &SetObjective {
                name: "kills".into(),
                method: 1,
                display: None,
            },
            777,
        );
        for protocol in [767, 770, 776, 777] {
            let rule = |s: &str, id| {
                if protocol >= 770 {
                    TeamRule::Id(id)
                } else {
                    TeamRule::Name(s.into())
                }
            };
            round_trip(
                &SetPlayerTeam {
                    name: "red".into(),
                    method: 0,
                    parameters: Some(TeamParameters {
                        display_name: text("Red"),
                        friendly_flags: 3,
                        name_tag_visibility: rule("always", 0),
                        collision_rule: rule("never", 1),
                        color: Some(12),
                        prefix: text("[R] "),
                        suffix: text(""),
                    }),
                    entities: vec!["Notch".into()],
                },
                protocol,
            );
            round_trip(
                &SetPlayerTeam {
                    name: "red".into(),
                    method: 4,
                    parameters: None,
                    entities: vec!["Notch".into()],
                },
                protocol,
            );
        }
        round_trip(
            &SetDisplayObjective {
                slot: 1,
                name: "kills".into(),
            },
            777,
        );
        round_trip(
            &ShowDialog {
                dialog: DialogRef::Registry(3),
            },
            771,
        );
        round_trip(
            &ShowDialog {
                dialog: DialogRef::Inline(Tag::Compound(Compound::new())),
            },
            771,
        );
        round_trip(
            &ChatCommand {
                command: "server lobby".into(),
            },
            777,
        );
        for protocol in [767, 770] {
            let last_seen = LastSeen {
                offset: 2,
                acknowledged: [1, 0, 0x0F],
                checksum: if protocol >= 770 { 9 } else { 0 },
            };
            round_trip(
                &ChatCommandSigned {
                    command: "msg Notch hi".into(),
                    timestamp: 1,
                    salt: 2,
                    arguments: vec![ArgumentSignature {
                        name: "message".into(),
                        signature: Box::new([5u8; 256]),
                    }],
                    last_seen: last_seen.clone(),
                },
                protocol,
            );
            round_trip(
                &Chat {
                    message: "hello".into(),
                    timestamp: 1,
                    salt: 2,
                    signature: None,
                    last_seen,
                },
                protocol,
            );
        }
        round_trip(&ChatAck { offset: 3 }, 777);
        round_trip(
            &ChatSessionUpdate {
                session_id: Uuid::from_u128(1),
                expires_at: 99,
                public_key: vec![1; 294],
                key_signature: vec![2; 512],
            },
            777,
        );
        round_trip(
            &CommandSuggestion {
                id: 4,
                text: "/server l".into(),
            },
            777,
        );
    }
}
