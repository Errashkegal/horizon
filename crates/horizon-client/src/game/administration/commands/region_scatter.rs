//! Commands across regions (docs/hosting.md, "Commands across regions").
//!
//! With regions on, a region holds only its part of its level and its own players, so a name, `@a` or `@e` finds
//! only what is in the game that runs the command. A command that works through such targets is not run on one
//! game alone, and no region comes home for it:
//!
//! - it runs where it was typed (the sender's region, the server thread's game for the console and a tick
//!   function), on what that game holds;
//! - and, when a selector may find targets elsewhere, the same command (already parsed) is sent as a task to the
//!   regions that may hold them: the one region that holds a named player, or every region and the server
//!   thread's game for `@a` and `@e`. Each runs it at its next tick **as the same sender** (name, permission,
//!   position), so the effect happens in the region that holds the target;
//! - each region answers with whether it did anything and what it would have told the sender; the sender is told
//!   the lines of the regions where it did something, or the sender's own region's failure where it did nothing
//!   anywhere ([`merged_lines`](super::super::region_tasks::merged_lines)).
//!
//! What is not forwarded: `@s`, `@p`, `@r`, `@n`, `limit=`, `sort=` and any selector with `distance=`, a position
//! or `dx`/`dy`/`dz`, which look near the sender (their own region's part) alone; a command that is not an effect
//! on targets (`/fill`, `/scoreboard`, a function by itself); an `execute` whose first `if`/`unless` comes before
//! its first `as` or `at`. A region that runs a forwarded command never forwards it on.
use super::{Arg, Context, Dim, Game, R, Selector, Sort};
use crate::game::region_tasks::{Outcome, SERVER};
use horizon_client::text::Text;
use std::sync::Arc;
use std::sync::mpsc::Sender;

/// Who typed a command that runs in another region: the name and permission it runs with, and where it was typed.
#[derive(Clone, Debug)]
pub(in crate::game) struct RemoteSource {
    /// The display name of the source (`/msg` is from them), None for the server.
    pub name: Option<String>,
    /// The connection of the player in the sender's hub: the operators' copy of the feedback skips them.
    pub conn: Option<u32>,
    pub permission: u8,
    pub pos: [f64; 3],
    pub rot: [f32; 2],
    /// The level `execute in` named (a teleport goes there).
    pub level: Option<Dim>,
    pub silent: bool,
}

/// A command, parsed, on its way to the regions.
pub(in crate::game) struct Part {
    id: u64,
    root: Context,
    ctx: Context,
    src: RemoteSource,
}

/// Where a command with selectors that may find targets elsewhere goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::game) enum Plan {
    /// To the region that holds this player (they are not in this game).
    Entity(u128),
    /// To every other region and the server thread's game.
    All,
}

/// The commands whose effects are on the entities their selectors find, and nothing else: they may be sent to
/// the regions that hold the targets. (`function` is here for `execute as @a run function`: its lines run in each
/// region for its own entities.)
fn effect_on_targets(id: &str) -> bool {
    matches!(
        id,
        "give"
            | "kill"
            | "enchant"
            | "tellraw"
            | "title"
            | "experience"
            | "advancement"
            | "gamemode"
            | "clear"
            | "damage"
            | "msg"
            | "kick"
            | "rotate"
            | "swing"
            | "playsound"
            | "stopsound"
            | "function"
            | "item"
            | "item.modify"
            | "teleport.targets.location"
    ) || ["effect.", "data.", "tag.", "attribute.", "recipe."]
        .iter()
        .any(|p| id.starts_with(p))
}

/// Joins what each selector of a command asks for: every region as soon as one asks, else the one region.
fn combine(plans: impl IntoIterator<Item = Plan>) -> Option<Plan> {
    let mut one = None;
    for p in plans {
        match (p, one) {
            (Plan::All, _) => return Some(Plan::All),
            (Plan::Entity(u), None) => one = Some(u),
            (Plan::Entity(u), Some(v)) if u != v => return Some(Plan::All),
            _ => {}
        }
    }
    one.map(Plan::Entity)
}

fn selectors(c: &Context) -> impl Iterator<Item = &Selector> {
    c.args.iter().filter_map(|a| match &a.value {
        Arg::Entity(s) => Some(s),
        _ => None,
    })
}

impl Game<'_> {
    /// Whether another game may hold what a selector looks for: this is a region's game, or the server thread's
    /// with regions ticking on threads of their own.
    fn other_games(&self) -> bool {
        self.regions.link.is_some() || self.regions.tasks.any_live()
    }

    /// Where a selector looks beyond this game, if it does: a named player in another region, or `@a` and `@e` that
    /// no position, distance, limit or sort narrows to the sender's surroundings.
    fn far_selector(&self, s: &Selector) -> Option<Plan> {
        if s.is_self() {
            return None;
        }
        if let Some(name) = &s.player_name {
            if self.player_named(name).is_some() {
                return None;
            }
            return self.remote_player_of(s).map(|(uuid, _)| Plan::Entity(uuid));
        }
        if let Some(uuid) = s.uuid {
            if self.target_by_uuid(uuid).is_some() {
                return None;
            }
            return Some(
                self.remote_player_of(s)
                    .map_or(Plan::All, |(uuid, _)| Plan::Entity(uuid)),
            );
        }
        let unbounded = matches!(s.kind, 'a' | 'e')
            && s.limit == usize::MAX
            && matches!(s.sort, Sort::Arbitrary)
            && !s.world_limited();
        unbounded.then_some(Plan::All)
    }

    /// Where the command `root`/`ctx` is also sent, None for a command that stays in this game. For an `execute`
    /// it is its first fork on entities (`as`, `at`) that decides: every region runs the chain for the executors
    /// it holds. A chain that tests (`if`, `unless`) before it forks, or that forks on `@s`, stays here, and so
    /// does each line of a function until it reaches its own command.
    pub(in crate::game) fn scatter_plan(&self, root: &Context, ctx: &Context) -> Option<Plan> {
        if !self.other_games() || self.regions.remote_source.is_some() || self.exec.in_scatter {
            return None;
        }
        match root.literals.first().map(String::as_str) {
            Some("execute") => {
                if !effect_on_targets(root.last_child().command?) {
                    return None;
                }
                let mut c = root;
                loop {
                    let word = c
                        .literals
                        .iter()
                        .map(String::as_str)
                        .find(|w| *w != "execute")
                        .unwrap_or("");
                    match word {
                        "as" | "at" => {
                            let targets = match c.get("targets") {
                                Some(Arg::Entity(s)) => Some(s),
                                _ => None,
                            };
                            return combine(targets.and_then(|s| self.far_selector(s)));
                        }
                        "if" | "unless" => return None,
                        _ => {}
                    }
                    c = c.child.as_deref()?;
                }
            }
            Some("return") => None,
            _ => {
                if !effect_on_targets(ctx.command?) {
                    return None;
                }
                combine(selectors(ctx).filter_map(|s| self.far_selector(s)))
            }
        }
    }

    /// Sends the command to the regions `plan` names. What they answer is kept for the code that ran the
    /// command (`take_scattered`).
    pub(in crate::game) fn scatter_out(&mut self, plan: Plan, root: &Context, ctx: &Context) {
        let tasks = Arc::clone(&self.regions.tasks);
        let source = self.command_source.unwrap_or_else(|| self.player_source());
        let part = Arc::new(Part {
            id: tasks.next_scatter(),
            root: root.clone(),
            ctx: ctx.clone(),
            src: RemoteSource {
                name: self
                    .lan_acting
                    .is_some()
                    .then(|| self.source_display_name().plain()),
                conn: self.lan_acting,
                permission: self.ui.registries.permission,
                pos: source.pos,
                rot: source.rot,
                level: source.level,
                silent: source.silent,
            },
        });
        let (tx, rx) = std::sync::mpsc::channel();
        let owed = match plan {
            Plan::Entity(uuid) => {
                let (part, answer, gone) = (Arc::clone(&part), tx.clone(), tx);
                tasks.entity(
                    uuid,
                    move |owner| owner.run_scatter_part(&part, answer),
                    Some(Box::new(move |_| {
                        let _ = gone.send(Outcome::default());
                    })),
                );
                1
            }
            Plan::All => {
                let origin = self.regions.link.as_ref().map_or(SERVER, |l| l.id);
                let mut ids = tasks.live();
                ids.push(SERVER);
                ids.retain(|id| *id != origin);
                ids.sort_unstable();
                ids.dedup();
                for &id in &ids {
                    let (part, answer) = (Arc::clone(&part), tx.clone());
                    tasks.region(id, move |region| region.run_scatter_part(&part, answer));
                }
                ids.len()
            }
        };
        if owed > 0 {
            self.regions.scatter_rx.push((rx, owed));
        }
    }

    /// What the command that just ran here sent to other regions and waits for.
    pub(in crate::game) fn take_scattered(
        &mut self,
    ) -> Vec<(std::sync::mpsc::Receiver<Outcome>, usize)> {
        std::mem::take(&mut self.regions.scatter_rx)
    }

    /// Runs a command another region sent, as its sender, at the start of this game's tick, and answers what it
    /// did. The command finds targets among what this game holds, in its own level.
    pub(in crate::game) fn run_scatter_part(&mut self, part: &Part, answer: Sender<Outcome>) {
        // Merged regions hand their queued tasks to the survivor, which may have the command already.
        if self.regions.ran_scatters.contains(&part.id) {
            let _ = answer.send(Outcome::default());
            return;
        }
        self.regions.ran_scatters.push_back(part.id);
        if self.regions.ran_scatters.len() > 32 {
            self.regions.ran_scatters.pop_front();
        }
        let src = &part.src;
        let source = super::execute::Source {
            entity: None,
            pos: src.pos,
            rot: src.rot,
            eyes: false,
            silent: src.silent,
            store: None,
            dimension: self.dim,
            origin_dimension: self.dim,
            origin_player: false,
            level: src.level,
            block: None,
            cart: None,
        };
        let outer_capture = self.chat_capture.replace(Vec::new());
        let outer_source = self.regions.remote_source.replace(src.clone());
        let permission = std::mem::replace(&mut self.ui.registries.permission, src.permission);
        let result: R<i32> = self.with_command_frame(|game| {
            game.with_source(source, |game| game.run_chain(&part.root, &part.ctx))
        });
        let ok = result.is_ok();
        if let Err(e) = result {
            self.command_failure(e.message);
        }
        self.ui.registries.permission = permission;
        self.regions.remote_source = outer_source;
        let lines = std::mem::replace(&mut self.chat_capture, outer_capture).unwrap_or_default();
        if let Some(host) = self.lan.as_mut() {
            host.hub.sync_all_effects();
        }
        self.announce_guest_advancements();
        self.send_admin_feedback(src.conn);
        let _ = answer.send(Outcome { ok, lines });
    }

    /// The name a command run for another region is from, when it has no entity of its own here.
    pub(super) fn remote_source_name(&self) -> Option<Text> {
        self.regions.remote_source.as_ref().map(|s| {
            s.name
                .clone()
                .map_or_else(|| self.server_name(), Text::literal)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_selector_for_everyone_or_the_same_player_twice_is_what_it_says_and_anything_more_is_everyone()
     {
        assert_eq!(combine([]), None);
        assert_eq!(combine([Plan::Entity(7)]), Some(Plan::Entity(7)));
        assert_eq!(
            combine([Plan::Entity(7), Plan::Entity(7)]),
            Some(Plan::Entity(7))
        );
        assert_eq!(combine([Plan::Entity(7), Plan::Entity(8)]), Some(Plan::All));
        assert_eq!(combine([Plan::Entity(7), Plan::All]), Some(Plan::All));
    }

    #[test]
    fn only_commands_that_act_on_the_targets_they_find_are_forwarded() {
        for id in [
            "give",
            "kill",
            "effect.give",
            "effect.clear",
            "data.get",
            "tag.add",
            "teleport.targets.location",
            "msg",
            "function",
        ] {
            assert!(effect_on_targets(id), "{id}");
        }
        // The teleport to a player asks that player's place (it never runs in two regions); the rest name
        // blocks, a region's own state or the scoreboard.
        for id in [
            "teleport.targets.destination",
            "teleport.destination",
            "setblock",
            "fill",
            "scoreboard.players.add",
            "team.join",
            "bossbar.set",
            "stop",
        ] {
            assert!(!effect_on_targets(id), "{id}");
        }
    }
}
