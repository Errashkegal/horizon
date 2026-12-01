//! What a region used to come home for and now does itself (regions.rs, `wants_land`): each test checks that the
//! region wants nothing of the server's thread, and that the players' state, passengers and places survive.
use super::Game;
use super::regions::tests::{guest_conns, region_of_two_far_players};
use super::regions::wants_land;

/// Player `conn`'s experience level in `game`.
fn level_of(game: &Game<'_>, conn: u32) -> i32 {
    game.lan
        .as_ref()
        .and_then(|h| h.hub.guest(conn))
        .map_or(-1, |g| g.xp_level)
}

/// The packet step of a region's own tick (`tick_region_phases`), where its players' queued work runs.
fn region_packet_step(game: &mut Game<'_>) {
    game.level_pass = super::levels::Pass {
        first: false,
        last: false,
        running: Some(true),
        packets_drained: false,
    };
    game.tick_lan_packets();
}

/// Quiet command lines past a tick's budget and a command left queued at the end of a region's tick are its own
/// next ticks' work: the region does not come home for them.
#[test]
#[ignore = "daily"]
fn commands_and_quiet_lines_left_at_a_regions_tick_end_run_in_its_next_ticks_with_no_landing() {
    crate::game::region_teleport_tests::on_server_stack(|| {
        region_of_two_far_players(|a, spare, _shared, spares| {
            spares.give(spare);
            a.lan
                .as_mut()
                .unwrap()
                .hub
                .update_guest(12, |g| g.permission = 4)
                .unwrap();
            let place = a.lan.as_ref().unwrap().hub.guest(12).unwrap().position;
            let before = level_of(a, 12);
            // 100 lines: more than one tick's 64.
            let lines: Vec<String> = (0..100).map(|_| "xp add @s 1 levels".to_owned()).collect();
            for payload in horizon_protocol::quiet::encode("test", &lines) {
                a.guest_quiet_commands(12, &payload);
            }
            region_packet_step(a);
            assert_eq!(level_of(a, 12), before + 64, "one tick's lines ran");
            // A command still queued at the end of the tick.
            a.lan
                .as_mut()
                .unwrap()
                .commands
                .push(super::lan_actions::GuestCommand {
                    conn: 12,
                    command: "xp add @s 5 levels".to_owned(),
                    permission: 4,
                    integrated: true,
                    quiet: false,
                });
            assert!(!wants_land(a), "the rest is the region's next tick's");
            region_packet_step(a);
            assert!(!wants_land(a));
            assert_eq!(level_of(a, 12), before + 105);
            assert!(a.lan.as_ref().unwrap().commands.is_empty());
            region_packet_step(a);
            assert!(a.lan.as_ref().unwrap().quiet.is_empty());
            assert_eq!(guest_conns(a), [12, 13]);
            assert_eq!(a.lan.as_ref().unwrap().hub.guest(12).unwrap().position, place);
        });
    });
}
