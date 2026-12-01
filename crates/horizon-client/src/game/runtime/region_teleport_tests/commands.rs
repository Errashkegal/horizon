//! Commands that work on blocks, on what only the server keeps, and through functions, with players in separate
//! regions of two levels: each runs in the game that owns what it works on, and no region comes home for any.
use super::*;

/// The block at `(x, y, z)` of the game that holds the player `name` (their region's).
fn block_near(game: &mut Game<'_>, name: &str, at: [i32; 3]) -> Option<String> {
    in_region(game, name, |w| {
        w.world
            .chunks
            .contains_key(&(at[0] >> 4, at[2] >> 4))
            .then(|| {
                w.res
                    .facts()
                    .get(w.world.block(at[0], at[1], at[2]))
                    .name
                    .to_string()
            })
    })
    .flatten()
}

/// The block at `at` in the level `dim` of the server thread's game (the levels no region holds).
fn block_on_server(game: &mut Game<'_>, dim: Dim, at: [i32; 3]) -> Option<String> {
    let back = game.enter_command_level(dim);
    let block = game
        .world
        .chunks
        .contains_key(&(at[0] >> 4, at[2] >> 4))
        .then(|| {
            game.res
                .facts()
                .get(game.world.block(at[0], at[1], at[2]))
                .name
                .to_string()
        });
    if let Some(back) = back {
        game.enter_command_level(back);
    }
    block
}

/// The world's datapack with the functions the test runs.
fn write_pack(world: &std::path::Path) {
    let pack = world.join("datapacks/regions");
    std::fs::create_dir_all(pack.join("data/regions/function")).unwrap();
    std::fs::write(
        pack.join("pack.mcmeta"),
        r#"{"pack":{"description":"regions","pack_format":121}}"#,
    )
    .unwrap();
    // A trip to a player in another region, a block on that region's ground and a score, from one function.
    std::fs::write(
        pack.join("data/regions/function/trip.mcfunction"),
        "tp @s Bravo\nsetblock 4803 ~ 5 minecraft:emerald_block\nscoreboard players add @s pts 1\n",
    )
    .unwrap();
}

/// A tick function that, once `#go` is 1, places a block on Bravo's ground at the height `y`.
fn write_tick(world: &std::path::Path, y: i32) {
    let pack = world.join("datapacks/regions");
    std::fs::create_dir_all(pack.join("data/minecraft/tags/function")).unwrap();
    std::fs::write(
        pack.join("data/minecraft/tags/function/tick.json"),
        r#"{"values":["regions:tick"]}"#,
    )
    .unwrap();
    std::fs::write(
        pack.join("data/regions/function/tick.mcfunction"),
        format!(
            "execute if score #go pts matches 1 run setblock 4805 {y} 5 minecraft:redstone_block\n\
             execute if score #go pts matches 1 run scoreboard players set #go pts 0\n"
        ),
    )
    .unwrap();
}

/// Players in three regions of the Overworld and one in the End type commands on blocks in each other's regions
/// (`/setblock`, `/fill`, `/clone`, `execute in`), on what only the server's game keeps (the scoreboard,
/// storage), and run a function that teleports them to a player in another region, places a block there and adds
/// a score. Each runs in the game that owns its blocks, an area across two games is refused, the console's
/// commands go the same way, the scoreboard and storage commands change the region's copy of the global tick's; `@p` and `limit=`/`sort=` pick among every region's players, `execute store` adds up
/// every region's result, `execute if`/`unless` tests run where they read, and a tick function and a command
/// block reach another region's ground. No region comes home for any of them.
#[test]
#[ignore = "daily"]
fn commands_on_blocks_scores_and_functions_run_where_they_belong_with_no_landing() {
    crate::game::region_teleport_tests::on_server_stack(|| {
        let mut resources = None;
        let (mut game, port) = serve_by_regions(&mut resources, "region-block-commands", 2);
        game.fight.loaded = true;
        game.fight.killed = true;
        game.fight.previously_killed = true;
        write_pack(&game.world_root.clone());
        game.console_run_line("reload");
        assert!(
            game.fns.store.functions.contains_key("regions:trip"),
            "the test's function was loaded"
        );
        let bots: Vec<Bot> = ["Alpha", "Bravo", "Charlie", "Delta"]
            .into_iter()
            .map(|n| join_bot(&mut game, port, n))
            .collect();
        let [alpha, _bravo, charlie, delta] = &bots[..] else {
            unreachable!()
        };
        until(&mut game, "the bots in the world", 120, |g| {
            bots.iter()
                .all(|b| find(g, b.name).is_some() && b.position().is_some())
        });
        let y = find(&mut game, "Alpha").unwrap().position[1];
        let yi = y.floor() as i32;
        let hub = &mut game.lan.as_mut().unwrap().hub;
        for b in &bots {
            hub.ops.insert(offline_uuid(b.name), 4);
        }
        hub.refresh_permissions();
        let (bravo_at, charlie_at) = ([4800.5, y, 5.5], [-4800.5, y, 4800.5]);
        for (name, at) in [("Bravo", bravo_at), ("Charlie", charlie_at)] {
            let conn = guest_conn(&game, name);
            game.teleport_to(Target::Guest(conn), at, None, true);
        }
        let delta_end = [100.5, 70.0, 100.5];
        delta.command("execute in minecraft:the_end run tp @s 100.5 70 100.5");
        // Delta alone in the End stays on the server thread's game, which holds that level.
        until(
            &mut game,
            "three regions of the Overworld, Delta in the End",
            300,
            |g| {
                regions_of(g, Dim::Overworld) == 3
                    && bots[..3]
                        .iter()
                        .all(|b| find(g, b.name).is_some_and(|h| h.region.is_some()))
                    && find(g, "Delta").is_some_and(|d| {
                        d.dimension == Dim::End.id() && is(Some(d.position), delta_end)
                    })
            },
        );
        // Each region has the ground its player stands on.
        until(
            &mut game,
            "Bravo's and Charlie's ground in their regions",
            180,
            |g| {
                block_near(g, "Bravo", [4800, yi, 5]).is_some()
                    && block_near(g, "Charlie", [-4801, yi, 4800]).is_some()
            },
        );
        let base = connection_landings(&game);

        // A block on Bravo's ground, typed by Alpha at the spawn: Bravo's region places it.
        alpha.command(&format!("setblock 4801 {yi} 5 minecraft:gold_block"));
        until(&mut game, "the gold block in Bravo's region", 180, |g| {
            block_near(g, "Bravo", [4801, yi, 5]).as_deref() == Some("minecraft:gold_block")
                && told(alpha, "commands.setblock.success") >= 1
        });
        // An area in the chunk Charlie stands in: Charlie's region fills it, and Alpha is told how many blocks.
        alpha.command(&format!(
            "fill -4806 {yi} 4801 -4804 {yi} 4803 minecraft:stone"
        ));
        until(&mut game, "the stone in Charlie's region", 180, |g| {
            [[-4806, yi, 4801], [-4804, yi, 4803]]
                .iter()
                .all(|&at| block_near(g, "Charlie", at).as_deref() == Some("minecraft:stone"))
                && told(alpha, "commands.fill.success") >= 1
        });
        // A clone within Bravo's ground.
        alpha.command(&format!("clone 4801 {yi} 5 4801 {yi} 5 4801 {} 5", yi + 1));
        until(&mut game, "the gold block cloned", 180, |g| {
            block_near(g, "Bravo", [4801, yi + 1, 5]).as_deref() == Some("minecraft:gold_block")
        });
        // An area that Bravo's region and the ground beyond it share is refused: no one game holds all of it.
        let unloaded = told(alpha, "argument.pos.unloaded");
        alpha.command(&format!("fill 4802 {yi} 5 5400 {yi} 5 minecraft:stone"));
        until(&mut game, "the fill across two games refused", 180, |_| {
            told(alpha, "argument.pos.unloaded") > unloaded
        });
        assert_eq!(
            block_near(&mut game, "Bravo", [4802, yi, 5]).as_deref(),
            Some("minecraft:air"),
            "nothing of the refused fill was placed"
        );
        // In another level: `execute in` puts the block on Delta's ground in the End, which the server's game holds.
        alpha.command("execute in minecraft:the_end run setblock 101 71 101 minecraft:obsidian");
        until(&mut game, "the obsidian in the End", 180, |g| {
            block_on_server(g, Dim::End, [101, 71, 101]).as_deref() == Some("minecraft:obsidian")
        });
        // The console's block on Bravo's ground goes to Bravo's region too.
        game.console_run_line(&format!("setblock 4802 {yi} 6 minecraft:diamond_block"));
        until(
            &mut game,
            "the console's block in Bravo's region",
            180,
            |g| block_near(g, "Bravo", [4802, yi, 6]).as_deref() == Some("minecraft:diamond_block"),
        );

        // The scoreboard and storage are the global tick's: a region's player changes the region's copy, and the
        // change reaches the server's.
        alpha.command("scoreboard objectives add pts dummy");
        alpha.command("scoreboard players set Bravo pts 7");
        alpha.command("data modify storage regions:test v set value 3");
        until(
            &mut game,
            "the score and the storage on the server",
            180,
            |g| {
                g.score.board.score("Bravo", "pts").map(|s| s.value) == Some(7)
                    && g.run_command_quietly("execute if data storage regions:test {v:3}")
            },
        );

        // Picks among every region's players: `@p` from a place on Bravo's ground finds Bravo, the two furthest from
        // Alpha are Charlie and Bravo (Delta in the End is near the spawn's x and z).
        alpha.command("execute positioned 4800 ~ 5 run give @p minecraft:diamond 1");
        alpha.command("give @a[limit=2,sort=furthest] minecraft:apple 1");
        until(&mut game, "the picked players' items", 180, |g| {
            carried(g, "Bravo", "minecraft:diamond") == 1
                && carried(g, "Bravo", "minecraft:apple") == 1
                && carried(g, "Charlie", "minecraft:apple") == 1
        });
        for (name, item) in [
            ("Alpha", "minecraft:diamond"),
            ("Alpha", "minecraft:apple"),
            ("Charlie", "minecraft:diamond"),
        ] {
            assert_eq!(
                carried(&mut game, name, item),
                0,
                "{name} was not picked for {item}"
            );
        }
        // `execute store` adds up what every region did: four players, in three regions and the server's End.
        alpha.command("execute store result score #given pts run give @a minecraft:stick 1");
        until(&mut game, "the total stored on the server", 180, |g| {
            g.score.board.score("#given", "pts").map(|s| s.value) == Some(4)
        });
        // A test on another region's block, and one on the server's scores, run where they read; the command after
        // them goes on to the ground it names.
        alpha.command(&format!(
            "execute if block 4801 {yi} 5 minecraft:gold_block run setblock 4801 {} 5 minecraft:lapis_block",
            yi + 2
        ));
        alpha.command(&format!(
            "execute if score Bravo pts matches 7 run setblock 4804 {yi} 5 minecraft:iron_block"
        ));
        alpha.command(&format!(
            "execute unless score Bravo pts matches 7 run setblock 4804 {yi} 6 minecraft:iron_block"
        ));
        until(&mut game, "the tested blocks in Bravo's region", 180, |g| {
            block_near(g, "Bravo", [4801, yi + 2, 5]).as_deref() == Some("minecraft:lapis_block")
                && block_near(g, "Bravo", [4804, yi, 5]).as_deref() == Some("minecraft:iron_block")
        });
        assert_eq!(
            block_near(&mut game, "Bravo", [4804, yi, 6]).as_deref(),
            Some("minecraft:air"),
            "the failed test ran nothing"
        );
        // A tick function (the server thread's) and a command block on Alpha's ground place blocks on Bravo's.
        write_tick(&game.world_root.clone(), yi);
        game.console_run_line("reload");
        alpha.command("scoreboard players set #go pts 1");
        game.console_run_line(&format!(
            "setblock 2 {yi} 2 minecraft:command_block{{auto:1b,Command:\"setblock 4806 {yi} 5 minecraft:copper_block\"}}"
        ));
        until(
            &mut game,
            "the tick function's and the command block's blocks",
            180,
            |g| {
                block_near(g, "Bravo", [4805, yi, 5]).as_deref() == Some("minecraft:redstone_block")
                    && block_near(g, "Bravo", [4806, yi, 5]).as_deref()
                        == Some("minecraft:copper_block")
            },
        );

        // A function typed in Alpha's region: its teleport finds Bravo in another region, its block goes to Bravo's
        // ground and its score to the server's scoreboard.
        alpha.command("function regions:trip");
        until(
            &mut game,
            "the function's trip, block and score",
            240,
            |g| {
                let (a, b) = (find(g, "Alpha"), find(g, "Bravo"));
                a.zip(b)
                    .is_some_and(|(a, b)| is(Some(a.position), bravo_at) && a.region == b.region)
                    && block_near(g, "Bravo", [4803, yi, 5]).as_deref()
                        == Some("minecraft:emerald_block")
                    && g.score.board.score("Alpha", "pts").map(|s| s.value) == Some(1)
            },
        );

        // `@a` as a score holder counts the players of every region and level.
        alpha.command("scoreboard players add @a pts 5");
        until(&mut game, "every player's score", 180, |g| {
            [("Alpha", 6), ("Bravo", 12), ("Charlie", 5), ("Delta", 5)]
                .iter()
                .all(|&(n, v)| g.score.board.score(n, "pts").map(|s| s.value) == Some(v))
        });

        // `/kick` of a player in another region.
        alpha.command("kick Charlie");
        until(&mut game, "Charlie kicked", 180, |_| {
            charlie.seen.lock().unwrap().left.is_some()
        });

        assert_eq!(
            connection_landings(&game),
            base,
            "no landing for the commands on blocks, scores, storage, the function or the kick"
        );
    });
}
