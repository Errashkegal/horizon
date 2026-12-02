//! The `player_edit_book` hook: declarations the mod API generator reads (see `hooks/mod.rs`).
// catalog-order: 0285

pub trait Hooks {
    /// A server player's book edit or signing packet is about to be applied. `pages` is its page
    /// count; `signing` means the packet has a title. `page_texts` holds the pages as the packet
    /// sends them and `title` the title of a signing, both as typed. Set `cancel` to drop the edit.
    #[hook(
        side = "server",
        contract = "cancel",
        out = "cancel",
        neoforge = "none (NeoForge has no such event; Bukkit's PlayerEditBookEvent)",
        cancellable = true
    )]
    fn player_edit_book(
        player: u128,
        name: &str,
        pages: i32,
        signing: bool,
        page_texts: &[String],
        title: Option<&str>,
        cancel: &mut bool,
    );
}
