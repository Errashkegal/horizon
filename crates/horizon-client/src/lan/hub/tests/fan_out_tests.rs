use super::super::fans_out;

/// The commands a region runs for its own player with none brought home: effects on the targets a name or selector
/// finds. Anything that names a block, an area, the scoreboard, storage or a function by itself still needs the
/// whole level.
#[test]
fn commands_that_work_on_targets_stay_in_the_region() {
    for line in [
        "give Bob minecraft:diamond 3",
        "/give @a minecraft:apple",
        "kill @e[type=minecraft:zombie]",
        "minecraft:kill Bob",
        "effect give @a minecraft:speed 30",
        "tp Bob",
        "teleport @s Bob",
        "tp Bob 0 100 0",
        "msg Bob hello",
        "tell @a hello",
        "gamemode creative Bob",
        "tellraw @a {\"text\":\"hi\"}",
        "data get entity Bob Health",
        "data modify entity @s Air set value 5s",
        "item replace entity @a weapon.mainhand with minecraft:stick",
        "execute as @a run give @s minecraft:stone",
        "execute as @a at @s run effect give @s minecraft:glowing 5",
        "execute in minecraft:overworld run tp Bob 100 120 100",
        "execute as @a run execute at @s run tp @s ~ ~10 ~",
    ] {
        assert!(fans_out(line), "{line} runs in the region");
    }
}

#[test]
fn commands_that_name_blocks_areas_scores_or_storage_come_home() {
    for line in [
        "",
        "fill 0 0 0 5 5 5 stone",
        "setblock 1 2 3 stone",
        "scoreboard players add @a points 1",
        "data get block 0 64 0",
        "data get storage minecraft:foo bar",
        "data modify storage minecraft:foo bar set value 1",
        "function demo:run",
        "kick Bob",
        "stop",
        "list",
        "execute run setblock 1 2 3 stone",
        // A chain that ends in an effect on targets but reads a block, a score or an area on the way.
        "execute if block 0 64 0 stone run give @a minecraft:apple",
        "execute if score @s points matches 1.. run give @s minecraft:apple",
        "execute store result score @s points run give @s minecraft:apple",
        "execute positioned 100 64 100 run give @a minecraft:apple",
        "execute unless entity @a[name=Bob] run give @a minecraft:apple",
        "execute if entity @a[name=Bob] run tellraw @a \"found\"",
        "execute as @a",
        "execute as @a run fill 0 0 0 1 1 1 stone",
        "execute as @a run function demo:run",
    ] {
        assert!(!fans_out(line), "{line:?} needs the whole level");
    }
}

/// `/locate` is answered by the region of the player who typed it: a structure or a biome from the shared
/// generator, a point of interest from the region's chunks.
#[test]
fn locate_stays_in_the_region() {
    use super::super::looks_up_the_level;
    for line in [
        "locate structure minecraft:village_plains",
        "/locate biome minecraft:plains",
        "minecraft:locate poi minecraft:bell",
    ] {
        assert!(looks_up_the_level(line), "{line} runs in the region");
    }
    for line in ["locatex", "fill 0 0 0 1 1 1 stone", ""] {
        assert!(!looks_up_the_level(line), "{line:?} is not /locate");
    }
}
