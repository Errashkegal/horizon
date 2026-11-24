//! `LevelEventHandler.levelEvent` arms a vanilla server reaches only through
//! `ClientboundLevelEventPacket`: dispensers, droppers and crafters, the ghast,
//! blaze, wither, bat and dragon, a brewing stand and mob conversions (#20892).
use crate::game::*;
use horizon_client::particles::ParticleType;

fn with_game(test: impl FnOnce(&mut Game<'_>)) {
    let mut resources = None;
    let mut g = crate::game::game_tests::tests::server_game(&mut resources);
    g.options.dedicated = Some(Vec::new());
    g.world = World::new(g.res.facts().air, 1);
    // A hosting `Game` captures what it plays for its guests.
    g.audio.capture = Some(Vec::new());
    g.particles.requested = Some(Vec::new());
    test(&mut g);
}

/// Each id plays its `playLocalSound`, the smoke events shoot ten particles
/// out of the front and 2008 draws one explosion. A host keeps these sounds out of its capture:
/// its guests get the level event and play it themselves.
#[test]
#[ignore = "daily"]
fn level_events_from_a_server_play_their_sounds_and_particles() {
    with_game(|g| {
        // `playLocalSound` in `LevelEventHandler.levelEvent`, one per id.
        let sounds = [
            (1000, "minecraft:block.dispenser.dispense"),
            (1001, "minecraft:block.dispenser.fail"),
            (1002, "minecraft:block.dispenser.launch"),
            (1004, "minecraft:entity.firework_rocket.shoot"),
            (1015, "minecraft:entity.ghast.warn"),
            (1016, "minecraft:entity.ghast.shoot"),
            (1017, "minecraft:entity.ender_dragon.shoot"),
            (1018, "minecraft:entity.blaze.shoot"),
            (1022, "minecraft:entity.wither.break_block"),
            (1024, "minecraft:entity.wither.shoot"),
            (1025, "minecraft:entity.bat.takeoff"),
            (1035, "minecraft:block.brewing_stand.brew"),
            (1040, "minecraft:entity.zombie.converted_to_drowned"),
            (1041, "minecraft:entity.husk.converted_to_zombie"),
            (1048, "minecraft:entity.skeleton.converted_to_stray"),
            (1049, "minecraft:block.crafter.craft"),
            (1050, "minecraft:block.crafter.fail"),
            (1051, "minecraft:entity.wind_charge.throw"),
            (3001, "minecraft:entity.ender_dragon.growl"),
        ];
        for (id, sound) in sounds {
            g.level_event_at(id, [3, 64, -2], 0);
            assert_eq!(
                g.audio.heard.get(sound),
                Some(&1),
                "level event {id} plays {sound} once: {:?}",
                g.audio.heard
            );
        }
        let shared: Vec<_> = g
            .audio
            .capture
            .as_ref()
            .unwrap()
            .iter()
            .map(|s| &s.event)
            .collect();
        assert!(
            shared.is_empty(),
            "the guests hear these from the level event, not a sound packet: {shared:?}"
        );
        assert_eq!(
            g.lan_events.len(),
            sounds.len(),
            "each one reaches the guests as its level event"
        );
        // Facing up (data 1): ten smoke particles, then ten white smoke.
        g.level_event_at(2000, [3, 64, -2], 1);
        g.level_event_at(2010, [3, 64, -2], 1);
        g.level_event_at(2008, [3, 64, -2], 0);
        let drawn: Vec<_> = g
            .particles
            .requested
            .take()
            .unwrap()
            .into_iter()
            .map(|(options, at, _)| (options.ty, at))
            .collect();
        assert_eq!(drawn.len(), 21, "{drawn:?}");
        assert!(drawn[..10].iter().all(|(ty, _)| *ty == ParticleType::Smoke));
        assert!(
            drawn[10..20]
                .iter()
                .all(|(ty, _)| *ty == ParticleType::WhiteSmoke)
        );
        // Shot out of the top face: 0.61 above the centre.
        assert!(
            drawn[..20]
                .iter()
                .all(|(_, at)| (at[1] - 65.11).abs() < 0.26),
            "{drawn:?}"
        );
        assert_eq!(drawn[20], (ParticleType::Explosion, [3.5, 64.5, -1.5]));
    });
}
