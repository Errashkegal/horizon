//! Resolve a mod set's passive Java jars before a launcher-managed launch.
mod launch;
use crate::i18n::{tr, trf};
use horizon_platform::mod_package::manifest::{JarRef, JarRequirement, MissingJar};
use horizon_port_pack::{fetch, modrinth};
pub use launch::{prepare_launch, LaunchError};
use std::{
    collections::BTreeMap,
    fmt, fs, io,
    path::{Path, PathBuf},
};

/// Download consent for this mod set, never a permission to execute Java code.
#[non_exhaustive]
pub enum Permission<'a> {
    Refuse,
    Allow,
    Ask(&'a dyn Fn(&[&JarRef]) -> bool),
}

impl Permission<'static> {
    /// Headless managed launches never ask: downloading needs an explicit per-call opt-in.
    pub fn headless(allow_downloads: bool) -> Self {
        if allow_downloads {
            Self::Allow
        } else {
            Self::Refuse
        }
    }
}

/// Preparation failures retain their kind; callers never inspect error text.
#[derive(Debug)]
#[non_exhaustive]
pub enum PrepareError {
    Refused {
        missing: Vec<MissingJar>,
    },
    /// One metadata request failed for this complete missing set.
    Lookup {
        missing: Vec<MissingJar>,
        reason: String,
    },
    Download {
        jar: Box<JarRef>,
        path: PathBuf,
        reason: String,
    },
    HashMismatch {
        path: PathBuf,
        expected: String,
        actual: String,
    },
    Io {
        path: PathBuf,
        source: io::Error,
    },
}

impl fmt::Display for PrepareError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Refused { missing } => {
                f.write_str(tr("Jar downloads were not allowed. Supply the original files at these exact cache paths, or pass --allow-jar-downloads:\n"))?;
                write_missing_jars(f, missing)
            }
            Self::Lookup { missing, reason } => {
                f.write_str(&trf(
                    "Jar metadata lookup failed: {reason}. Put the original files at these exact cache paths, then retry:\n",
                    &[("reason", reason)],
                ))?;
                write_missing_jars(f, missing)
            }
            Self::Download { jar, path, reason } => f.write_str(&trf(
                "Jar {id} {version}: {reason}. Put the original file with this exact SHA-512 at {path}, then retry.",
                &[("id", jar.id()), ("version", jar.version()), ("reason", reason), ("path", &path.display().to_string())],
            )),
            Self::HashMismatch { path, expected, actual } => f.write_str(&trf(
                "SHA-512 mismatch at {path}: expected {expected}, got {actual}. Replace this cache entry with the exact original file, or remove it and retry with --allow-jar-downloads.",
                &[("path", &path.display().to_string()), ("expected", expected), ("actual", actual)],
            )),
            Self::Io { path, source } => f.write_str(&trf(
                "Cannot read or write jar cache {path}: {error}. Check the file and its permissions before retrying.",
                &[("path", &path.display().to_string()), ("error", &source.to_string())],
            )),
        }
    }
}
fn write_missing_jars(f: &mut fmt::Formatter<'_>, missing: &[MissingJar]) -> fmt::Result {
    for entry in missing {
        writeln!(f, "{entry}")?;
    }
    Ok(())
}

impl std::error::Error for PrepareError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Io { source, .. } => Some(source),
            _ => None,
        }
    }
}

/// Cache hits work offline. Missing jars are resolved by exact SHA-512 and
/// downloaded only after one consent decision for the complete mod set.
pub fn prepare(
    home: &Path,
    jars: &[JarRequirement],
    permission: Permission<'_>,
) -> Result<(), PrepareError> {
    prepare_with(
        home,
        jars,
        permission,
        modrinth::jar_urls,
        fetch::download_jar,
    )
}

fn prepare_with(
    home: &Path,
    jars: &[JarRequirement],
    permission: Permission<'_>,
    mut lookup: impl FnMut(&[&JarRef]) -> Result<BTreeMap<String, String>, String>,
    mut download: impl FnMut(&str, &JarRef, &Path) -> Result<(), String>,
) -> Result<(), PrepareError> {
    let cache = home.join("jars");
    let mut hashes = Hashes::load(&cache);
    let mut missing = Vec::new();
    for requirement in jars {
        let jar = &requirement.jar;
        let path = jar.cache_path(&cache);
        match fs::File::open(&path) {
            Ok(file) => {
                let stamp = Stamp::of(&file);
                let actual = match hashes.known(&path, stamp) {
                    Some(known) => known.to_owned(),
                    None => {
                        let hash = fetch::hash_reader::<sha2::Sha512>(file, io::sink()).map_err(
                            |source| PrepareError::Io {
                                path: path.clone(),
                                source,
                            },
                        )?;
                        let actual = format!("{hash:x}");
                        hashes.remember(&path, stamp, &actual);
                        actual
                    }
                };
                if actual != jar.sha512() {
                    hashes.save(&cache);
                    return Err(PrepareError::HashMismatch {
                        path,
                        expected: jar.sha512().into(),
                        actual,
                    });
                }
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => missing.push(requirement),
            Err(source) => return Err(PrepareError::Io { path, source }),
        }
    }
    if missing.is_empty() {
        hashes.save(&cache);
        return Ok(());
    }
    let missing_entries = || {
        missing
            .iter()
            .map(|requirement| MissingJar {
                owners: requirement.owners.clone(),
                jar: requirement.jar.clone(),
                path: requirement.jar.cache_path(&cache),
            })
            .collect()
    };
    if matches!(permission, Permission::Refuse) {
        return Err(PrepareError::Refused {
            missing: missing_entries(),
        });
    }
    let missing_refs: Vec<_> = missing.iter().map(|requirement| &requirement.jar).collect();
    if let Permission::Ask(ask) = permission {
        if !ask(&missing_refs) {
            return Err(PrepareError::Refused {
                missing: missing_entries(),
            });
        }
    }
    let urls = lookup(&missing_refs).map_err(|reason| PrepareError::Lookup {
        missing: missing_entries(),
        reason,
    })?;
    let urls: Vec<_> = missing_refs
        .iter()
        .map(|jar| {
            urls.get(jar.sha512())
                .ok_or_else(|| PrepareError::Download {
                    jar: Box::new((*jar).clone()),
                    path: jar.cache_path(&cache),
                    reason: tr("no exact file on Modrinth").into(),
                })
        })
        .collect::<Result<_, _>>()?;
    fs::create_dir_all(&cache).map_err(|source| PrepareError::Io {
        path: cache.clone(),
        source,
    })?;
    for (jar, url) in missing_refs.into_iter().zip(urls) {
        let path = jar.cache_path(&cache);
        let downloaded = download(url, jar, &path).map_err(|reason| PrepareError::Download {
            jar: Box::new(jar.clone()),
            path: path.clone(),
            reason,
        });
        if let Err(error) = downloaded {
            hashes.save(&cache);
            return Err(error);
        }
        // The download checked its SHA-512 as it wrote it.
        if let Ok(file) = fs::File::open(&path) {
            hashes.remember(&path, Stamp::of(&file), jar.sha512());
        }
    }
    hashes.save(&cache);
    Ok(())
}

/// What the cache remembers of a jar it hashed: its size and modification time then. The same
/// size and time are taken to mean the same bytes, as build tools take them; any change is
/// hashed again.
#[derive(Clone, Copy, PartialEq, serde::Serialize, serde::Deserialize)]
struct Stamp {
    size: u64,
    /// Nanoseconds since the Unix epoch.
    modified: u128,
}

impl Stamp {
    fn of(file: &fs::File) -> Option<Self> {
        let meta = file.metadata().ok()?;
        let modified = meta.modified().ok()?;
        let modified = modified.duration_since(std::time::UNIX_EPOCH).ok()?;
        Some(Self {
            size: meta.len(),
            modified: modified.as_nanos(),
        })
    }
}

/// The SHA-512 of each cached jar, by file name, with the [`Stamp`] it had when hashed: Play
/// hashes a jar once, not on every start (hundreds of megabytes on a modded instance).
/// `jars/.hashes.json`, beside the jars; a missing or unreadable list only means hashing again.
#[derive(Default, serde::Serialize, serde::Deserialize)]
struct Hashes {
    jars: BTreeMap<String, (Stamp, String)>,
    #[serde(skip)]
    changed: bool,
}

/// The list's name in the jar cache: Storage doesn't count it as an unused jar.
pub(crate) const HASHES: &str = ".hashes.json";

impl Hashes {
    fn load(cache: &Path) -> Self {
        fs::read(cache.join(HASHES))
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default()
    }

    fn name(path: &Path) -> Option<String> {
        path.file_name()?.to_str().map(str::to_owned)
    }

    /// The SHA-512 remembered for `path`, if it still has the `stamp` it was hashed with.
    fn known(&self, path: &Path, stamp: Option<Stamp>) -> Option<&str> {
        let (kept, hash) = self.jars.get(&Self::name(path)?)?;
        (Some(*kept) == stamp).then_some(hash.as_str())
    }

    fn remember(&mut self, path: &Path, stamp: Option<Stamp>, sha512: &str) {
        if let (Some(name), Some(stamp)) = (Self::name(path), stamp) {
            self.jars.insert(name, (stamp, sha512.to_owned()));
            self.changed = true;
        }
    }

    /// Writes the list when it changed: a new file renamed over the old one.
    fn save(&self, cache: &Path) {
        if !self.changed || fs::create_dir_all(cache).is_err() {
            return;
        }
        let Ok(text) = serde_json::to_vec(self) else {
            return;
        };
        let part = cache.join(format!("{HASHES}.{}.part", std::process::id()));
        if fs::write(&part, text)
            .and_then(|()| fs::rename(&part, cache.join(HASHES)))
            .is_err()
        {
            let _ = fs::remove_file(&part);
        }
    }
}

#[cfg(test)]
#[path = "jars_tests.rs"]
mod tests;
