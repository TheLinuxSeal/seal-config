//! Finds the configs in a folder, to learn which of them import a file.

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// Searching stops after this many files and folders, in case somebody opens a whole
/// disk.
const MAX_ENTRIES: usize = 50_000;

/// Larger configs are left out.
const MAX_SIZE: u64 = 1 << 20;

/// Without an opened folder, how many folders around a file to look in.
const MAX_PARENTS: usize = 4;

/// The configs that import something, from the last search.
#[derive(Default)]
pub struct Configs {
    last: RefCell<Option<Search>>,
}

struct Search {
    folder: PathBuf,
    found: Vec<Importer>,
    finished: Instant,
    duration: Duration,
}

/// A config with the paths in its imports.
#[derive(Clone)]
pub struct Importer {
    pub path: PathBuf,
    pub imports: Vec<String>,
}

impl Importer {
    /// Whether this imports a file, which must be a real path.
    pub fn leads_to(&self, file: &Path) -> bool {
        let folder = self.path.parent().unwrap_or(Path::new(""));
        let mut targets = self.imports.iter().map(|import| folder.join(import));
        targets.any(|target| sealconf::real_path(&target).is_ok_and(|real| real == file))
    }
}

impl Configs {
    /// The configs that could import `file`: those in the opened folder, or in the
    /// folders around the file if it is outside of that.
    pub fn around(&self, file: &Path, opened: Option<&Path>) -> Vec<Importer> {
        let opened = opened.and_then(|folder| sealconf::real_path(folder).ok());
        let Some(folder) = opened.filter(|folder| file.starts_with(folder)) else {
            let mut found = Vec::new();
            for folder in file.ancestors().skip(1).take(MAX_PARENTS) {
                search(folder, false, &mut found);
            }
            return found;
        };
        let mut last = self.last.borrow_mut();
        // Not every editor says when files change. Searching again takes at most a small
        // part of the time.
        let fresh = last.as_ref().filter(|last| {
            let wait = Duration::from_secs(1).max(last.duration * 20);
            last.folder == folder && last.finished.elapsed() < wait
        });
        if let Some(last) = fresh {
            return last.found.clone();
        }
        let start = Instant::now();
        let mut found = Vec::new();
        search(&folder, true, &mut found);
        *last = Some(Search {
            folder,
            found: found.clone(),
            finished: Instant::now(),
            duration: start.elapsed(),
        });
        found
    }

    /// Searches again next time.
    pub fn forget(&self) {
        *self.last.borrow_mut() = None;
    }
}

fn search(folder: &Path, recursive: bool, found: &mut Vec<Importer>) {
    let mut folders = vec![folder.to_path_buf()];
    let mut entries = 0;
    while let Some(folder) = folders.pop() {
        for entry in std::fs::read_dir(folder).into_iter().flatten().flatten() {
            entries += 1;
            if entries > MAX_ENTRIES {
                return;
            }
            // This does not follow links, so it cannot go around in circles.
            let Ok(kind) = entry.file_type() else {
                continue;
            };
            let (path, name) = (entry.path(), entry.file_name());
            let name = name.to_string_lossy();
            if kind.is_dir() {
                let skip = name.starts_with('.') || name == "node_modules" || name == "target";
                if recursive && !skip {
                    folders.push(path);
                }
            } else if name.ends_with(".slcf") {
                found.extend(read(&path));
            }
        }
    }
}

fn read(path: &Path) -> Option<Importer> {
    let path = sealconf::real_path(path).ok()?;
    let data = path.metadata().ok()?;
    if !data.is_file() || data.len() > MAX_SIZE {
        return None;
    }
    let imports = imports(&std::fs::read_to_string(&path).ok()?);
    (!imports.is_empty()).then_some(Importer { path, imports })
}

pub fn imports(text: &str) -> Vec<String> {
    let found = sealconf::import_paths(text).into_iter();
    found.map(|import| import.path).collect()
}
