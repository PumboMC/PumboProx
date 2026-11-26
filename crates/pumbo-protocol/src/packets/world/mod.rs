//! Play packets of the virtual world (plan §2.3 "PumboAPI", §5): the proxy
//! sends them itself and reads the client's movement. Layouts per version
//! follow minecraft.wiki ("Java Edition protocol/Packets") and Pumpkin's
//! `pumpkin-protocol` (GPL-3.0) for 26.3; the vanilla recordings decide
//! (golden test).

mod chunk;
mod inventory;
mod player;
mod player_info;
mod serverbound;

pub use chunk::*;
pub use inventory::*;
pub use player::*;
pub use player_info::*;
pub use serverbound::*;

#[cfg(test)]
mod tests {
    use uuid::Uuid;

    use super::super::common::GameProfile;
    use super::super::test_support::round_trip;
    use super::*;
    use crate::types::Position;

    #[test]
    fn round_trips() {
        for v in [767, 768, 770, 773, 775, 777] {
            round_trip(
                &PlayerPosition {
                    teleport_id: 7,
                    x: 0.5,
                    y: 65.0,
                    z: -0.5,
                    velocity: (0.0, 0.0, 0.0),
                    yaw: 90.0,
                    pitch: 0.0,
                    flags: 0,
                },
                v,
            );
            round_trip(
                &SetDefaultSpawnPosition {
                    dimension: if v >= 773 {
                        "pumbo:void".into()
                    } else {
                        String::new()
                    },
                    position: Position { x: 0, y: 64, z: 0 },
                    yaw: 0.0,
                    pitch: 0.0,
                },
                v,
            );
            round_trip(
                &SetTime {
                    world_age: 10,
                    time_of_day: if v < 775 { 6000 } else { 0 },
                    ticking: (768..775).contains(&v),
                    clocks: if v >= 775 {
                        vec![ClockUpdate {
                            clock: 0,
                            ticks: 6000,
                            partial_tick: 0.0,
                            rate: 0.0,
                        }]
                    } else {
                        Vec::new()
                    },
                },
                v,
            );
            round_trip(
                &LevelChunkWithLight {
                    x: 1,
                    z: -2,
                    heightmaps: if v >= 770 {
                        Heightmaps::List(vec![(4, vec![0; 37])])
                    } else {
                        Heightmaps::Nbt(pumbo_nbt::Tag::Compound(pumbo_nbt::Compound::new()))
                    },
                    sections: vec![1, 2, 3],
                    block_entities: Vec::new(),
                    light: LightData {
                        sky_mask: vec![0b110],
                        block_mask: Vec::new(),
                        empty_sky_mask: vec![1],
                        empty_block_mask: vec![0x0003_0000_0000],
                        sky: vec![vec![0xFF; 2048], vec![0; 2048]],
                        block: Vec::new(),
                    },
                },
                v,
            );
            round_trip(
                &PlayerInfoUpdate {
                    actions: PlayerInfoUpdate::ADD
                        | PlayerInfoUpdate::LISTED
                        | PlayerInfoUpdate::GAME_MODE,
                    entries: vec![InfoEntry {
                        id: Uuid::from_u128(5),
                        profile: Some(GameProfile {
                            id: Uuid::from_u128(5),
                            name: "Pumbo".into(),
                            properties: Vec::new(),
                        }),
                        game_mode: 2,
                        listed: true,
                        ..InfoEntry::default()
                    }],
                },
                v,
            );
        }
        round_trip(
            &MovePlayerPosRot(MovePlayer {
                position: Some((1.0, 2.0, 3.0)),
                rotation: Some((4.0, 5.0)),
                flags: MOVE_ON_GROUND,
            }),
            777,
        );
        round_trip(
            &MapItemData {
                map_id: 3,
                scale: 0,
                locked: true,
                icons: None,
                patch: Some(MapPatch {
                    columns: 128,
                    rows: 128,
                    x: 0,
                    z: 0,
                    colors: vec![34; 128 * 128],
                }),
            },
            767,
        );
    }
}
