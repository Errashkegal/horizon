use super::*;

pub(super) fn native_permission(trust: bool) -> Result<(), String> {
    if trust {
        backend::Settings::load().allow_native_mods()?;
    }
    native_mods::require_consent().map_err(String::from)
}

pub(super) fn github_native(
    home: &Path,
    java: bool,
    found: &github_mods::Resolved,
    only: Option<&str>,
    all: bool,
    trust: bool,
) -> Result<(), String> {
    if java {
        return Err("Native mods from GitHub are for Horizon instances.".into());
    }
    println!("{}", found.label());
    println!("Source, to read: {}", found.source_url());
    eprintln!("{}", github_mods::WARNING);
    // Each GitHub source is code nobody reviewed: allowing native mods once (for the registry, or
    // another link) is not a yes to this one.
    if !trust {
        return Err(
            "Nothing was downloaded: read the source above, then run again with --trust-native-code."
                .into(),
        );
    }
    native_permission(true)?;
    let mods = github_mods::fetch(found)?;
    let chosen = github_mods::choose(&mods, only, all);
    let done = chosen.and_then(|chosen| {
        chosen
            .into_iter()
            .map(|p| github_mods::install(home, found, p))
            .collect::<Result<Vec<_>, _>>()
    });
    github_mods::discard(found);
    let done = done?;
    for o in done {
        println!(
            "Installed {} {} from GitHub ({}), sha256 {}.",
            o.id,
            o.version,
            o.label(),
            o.sha256
        );
    }
    println!("Build it next: horizon-launcher native-build --trust-native-code");
    Ok(())
}

pub(super) fn registry_consent(inventory: &native_mods::RegistryInventory) -> bool {
    eprintln!("{}\n{}", inventory.label(), inventory.detail());
    // The headless native route has already required explicit native-code permission.
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_github_install_needs_its_own_trust() {
        // Native mods may already be allowed on this machine: the link is still refused without
        // --trust-native-code, before anything is fetched.
        let home = Path::new("/nonexistent-horizon-home");
        let found = github_mods::Resolved {
            owner: "someone".into(),
            repo: "mod".into(),
            tag: Some("v1".into()),
            commit: "0123456789abcdef0123456789abcdef01234567".into(),
            asset: None,
        };
        let refused = github_native(home, false, &found, None, false, false).unwrap_err();
        assert!(refused.contains("--trust-native-code"), "{refused}");
        assert!(!home.exists());
    }
}
