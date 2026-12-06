use crate::game::{Audio, Game, Options, Progress, Settings, load_resources};
use horizon_client::{
    chunk::Chunk,
    motion::PlayerMotion,
};
use horizon_core::{geometry::Vec3, position::ChunkPos, random::RandomSource};
use std::sync::Arc;
fn with_game(test: impl FnOnce(&mut Game<'_>)) {
    let root = std::path::PathBuf::from(std::env::var_os("HORIZON_TEST_RESOURCES").unwrap());
    let settings = Settings::default();
    let loaded = load_resources(
        horizon_assets::resource_source::ResourceRoot::directory(root.clone()),
        Vec::new(),
        None,
        &root,
        &settings,
        std::time::Instant::now(),
        false,
        crate::game::execution_role::ExecutionRole::IntegratedServer,
        &Progress::new(),
        &mut |_, _| unreachable!(),
    )
    .unwrap();
    let mut options = Options::parse(std::iter::empty()).unwrap().unwrap();
    options.resources = root.clone();
    options.game_dir = Some(
        std::path::PathBuf::from(std::env::var_os("HORIZON_HOME").unwrap())
            .join(format!("h114-{:?}", std::thread::current().id())),
    );
    options.execution_role = crate::game::execution_role::ExecutionRole::IntegratedServer;
    let mut game = Game::new(
        &loaded.resources,
        loaded.pack,
        loaded.gui.unwrap(),
        options,
        settings,
        Audio::silent(&horizon_assets::resource_source::ResourceSource::directory(
            root.clone(),
        )),
        None,
    )
    .unwrap();
    game.build_registries();
    game.set_allow_commands(true);

    game.world
        .chunks
        .insert((0, 0), Arc::new(Chunk::empty(0, 0)));
    game.block_ticks
        .add_empty_chunk(ChunkPos::new(0, 0))
        .unwrap();
    assert!(game.run_command("difficulty normal"));
    assert!(game.run_command("forceload add 0 0"));
    for (x, z) in [(0, 1), (1, 0), (1, 1)] {
        game.world
            .chunks
            .insert((x, z), Arc::new(Chunk::empty(x, z)));
        game.block_ticks
            .add_empty_chunk(ChunkPos::new(x, z))
            .unwrap();
    }
    game.player = Some(PlayerMotion::new(game.motion, Vec3::new(2.5, 200.0, 2.5)).unwrap());
    game.creative = true;
    assert!(game.run_command("fill 0 199 0 31 199 31 stone"));
    assert!(
        game.run_command("summon pig 13.5 200 2.5 {UUID:[I;114,0,0,99],NoAI:1b,NoGravity:1b}")
    );
    game.world.random.set_seed(114);
    test(&mut game);
}
fn start_events() {
    crate::game::sculk::TEST_POSTED_EVENTS.with(|v| *v.borrow_mut() = Some(Vec::new()));
}
fn stop_events() {
    crate::game::sculk::TEST_POSTED_EVENTS.with(|v| *v.borrow_mut() = None);
}
/// #14440: an orb's move adds its drop to the fall outside water; landing
/// after a fall posts HIT_GROUND and forgets the fall (`Entity.checkFallDamage`);
/// in water the drop adds nothing, so a landing posts nothing.
#[test]
#[ignore = "daily"]
fn a_landing_orb_posts_hit_ground_after_a_fall() {
    use horizon_client::entities::OrbMove;
    with_game(|game| {
        assert!(
            game.run_command("summon experience_orb 6.5 200 10.5 {Value:1,fall_distance:2d}")
        );
        let i = game.orbs.len() - 1;
        let from = Vec3::new(6.5, 200.5, 10.5);
        let down = Vec3::new(0.0, -0.5, 0.0);
        start_events();
        // In the air: the drop adds to the fall.
        game.orbs[i].on_ground = false;
        game.orb_moved(
            i,
            OrbMove {
                from,
                moved: down,
                in_water: false,
            },
        );
        assert_eq!(game.orbs[i].fall_distance, 2.5);
        // On the ground: HIT_GROUND, then the fall is gone.
        game.orbs[i].on_ground = true;
        game.orb_moved(
            i,
            OrbMove {
                from,
                moved: down,
                in_water: false,
            },
        );
        assert_eq!(game.orbs[i].fall_distance, 0.0);
        // In water with no fall: no drop, so no landing event.
        game.orb_moved(
            i,
            OrbMove {
                from,
                moved: down,
                in_water: true,
            },
        );
        let events: Vec<_> = crate::game::sculk::TEST_POSTED_EVENTS.with(|v| {
            std::mem::take(v.borrow_mut().as_mut().unwrap())
                .into_iter()
                .filter(|e| e.0 == "minecraft:hit_ground")
                .collect()
        });
        stop_events();
        assert_eq!(events.len(), 1);
        assert_eq!(game.orbs[i].fall_distance, 0.0);
    });
}
/// #14318: an angled rocket falling onto stone builds up its fall and posts
/// HIT_GROUND when it lands (`Entity.checkFallDamage`); one falling into water
/// splashes once (`Entity.doWaterSplashEffect`: the sound and SPLASH) and lands
/// with no fall.
#[test]
#[ignore = "daily"]
fn a_falling_rocket_hits_the_ground_and_one_in_water_splashes() {
    with_game(|game| {
        assert!(game.run_command("setblock 20 200 10 water"));
        for x in [6, 20] {
            assert!(game.run_command(&format!(
            "summon firework_rocket {x}.5 202 10.5 {{LifeTime:100,HasBeenShot:1b,ShotAtAngle:1b,Motion:[0d,-0.5d,0d]}}"
        )));
        }
        game.audio.heard.clear();
        start_events();
        let mut falls = Vec::new();
        for _ in 0..6 {
            game.tick_rockets();
            falls.push(game.rockets[0].fall_distance);
        }
        let events: Vec<_> = crate::game::sculk::TEST_POSTED_EVENTS.with(|v| {
            std::mem::take(v.borrow_mut().as_mut().unwrap())
                .into_iter()
                .map(|e| (e.0, e.1[0].floor() as i32))
                .filter(|e| matches!(e.0, "minecraft:hit_ground" | "minecraft:splash"))
                .collect()
        });
        stop_events();
        // The fourth move ends on the stone without a collision; the fifth lands.
        assert_eq!(falls, [0.5, 1.0, 1.5, 2.0, 0.0, 0.0]);
        assert_eq!(game.rockets[1].fall_distance, 0.0);
        assert_eq!(
            events,
            [("minecraft:splash", 20), ("minecraft:hit_ground", 6)]
        );
        assert_eq!(
            game.audio.heard.get("minecraft:entity.generic.splash"),
            Some(&1)
        );
    });
}

