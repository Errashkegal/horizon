//! Far terrain for a server's Horizon clients (`horizon_client::lod_net`): each
//! `horizon:lod` request is checked on its connection's network thread, and each
//! finished tile leaves from the thread that sampled it. All the tick does is
//! tell each player's seat where the player is: its position, its level and
//! that level's far terrain, unless the player's view of the terrain is
//! protected, at the end of every tick. A player about to be told of another
//! level (`Guest::send` of a `Respawn` or `Login`) is unsettled first, and
//! settled again here.
use super::{Dim, Game};

impl Game<'_> {
    /// Where each Horizon player is, for the requests and tiles of its seat.
    pub(super) fn settle_far_terrain(&mut self) {
        let Some(host) = self.lan.as_ref() else {
            return;
        };
        if host.far.is_none() {
            return;
        }
        let hub = &host.hub;
        let players: Vec<_> = hub
            .guests
            .iter()
            .filter_map(|g| {
                let seat = g.sender.far_seat()?;
                let protected = hub.terrain_protected(g.conn, &g.dimension);
                Some((seat, g.position, Dim::from_id(&g.dimension), protected))
            })
            .collect();
        for (seat, position, dim, protected) in players {
            let source = if protected {
                None
            } else {
                self.lod_source_in(dim)
            };
            seat.settle(position, dim.id(), source);
        }
    }
}
