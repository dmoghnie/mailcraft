//! Reading the files of a folder granted, for the index: nothing outside it. The checks are
//! those saving makes before it writes (`saving/disk.rs`): the folder is still the one granted
//! (there, a folder, not a link, resolving to itself), every subfolder on the way is a folder
//! and not a link, the place resolves inside the folder and outside MailCraft's own data, and a
//! file is a file, never a link. All of it is checked again right before a file is read, and
//! the file opened is the one that was checked (the same file to the system, where it says).
//! A path is names inside the folder, `/` between them: never a full path, never `..`.
//! Hidden names (a leading `.`) and names that aren't text are passed over.

use std::io::{self, Read};
use std::path::{Path, PathBuf};

use super::book::{DEPTH_MOST, PATH_CHARS_MOST, path_ok};

/// A file seen in a folder: its path inside it, its size, and when it was last changed (Unix
/// seconds; 0 where the system doesn't say).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Seen {
    pub path: String,
    pub size: u64,
    pub modified: i64,
}

/// What a subfolder holds: its files, its subfolders (their paths inside the folder granted),
/// and what was passed over.
#[derive(Debug, Default, PartialEq, Eq)]
pub(super) struct Listed {
    pub files: Vec<Seen>,
    pub dirs: Vec<String>,
    /// Links, never followed.
    pub links: usize,
    /// Names that can't be kept (not text, too long, too deep) and what couldn't be looked at.
    pub unreadable: usize,
    /// It held more entries than were looked at.
    pub more: bool,
}

/// What became of a file looked at again.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Looked {
    /// It's there, a file: as it is now.
    Is(Seen),
    /// It isn't there, or isn't a file any more, or is a link now.
    Gone,
}

/// A file read whole.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Read1 {
    Is {
        seen: Seen,
        data: Vec<u8>,
    },
    /// Bigger than the most read: its size.
    TooBig(Seen),
    Gone,
}

fn modified_of(m: &std::fs::Metadata) -> i64 {
    m.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).and_then(|d| i64::try_from(d.as_secs()).ok()).unwrap_or(0)
}

/// Why `root`, the folder granted, can't be read now: gone, no longer a folder, or a link (it
/// was kept with its links resolved, so it is still itself only if it resolves to itself).
fn root_refused(root: &Path) -> Option<String> {
    let still = std::fs::symlink_metadata(root).ok().filter(|m| m.is_dir() && !m.file_type().is_symlink()).is_some()
        && std::fs::canonicalize(root).ok().as_deref() == Some(root);
    (!still).then(|| "the folder granted isn't there as it was granted (moved, removed or now a link)".to_string())
}

/// The names of `path` (one inside the folder): why not, when it isn't one.
fn parts_of(path: &str) -> Result<Vec<&str>, String> {
    if path.is_empty() {
        return Ok(Vec::new());
    }
    if !path_ok(path) {
        return Err("not a path inside the folder".into());
    }
    Ok(path.split('/').collect())
}

/// The subfolder of `root` that `dirs` name, checked as it is now: each name a folder and not a
/// link, the whole resolving inside `root` and outside MailCraft's own data (`own`). `None`
/// where it isn't there (or isn't a folder, or is a link): nothing is read through it.
fn subfolder(root: &Path, dirs: &[&str], own: &[PathBuf]) -> Result<Option<PathBuf>, String> {
    if let Some(why) = root_refused(root) {
        return Err(why);
    }
    let mut at = root.to_path_buf();
    for d in dirs {
        at.push(d);
        match std::fs::symlink_metadata(&at) {
            Ok(m) if m.is_dir() && !m.file_type().is_symlink() => {}
            Ok(_) => return Ok(None),
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(format!("a subfolder can't be reached ({})", e.kind())),
        }
    }
    let real = std::fs::canonicalize(&at).map_err(|e| format!("a subfolder can't be reached ({})", e.kind()))?;
    if !real.starts_with(root) {
        return Err("a path leads outside the folder granted".into());
    }
    if own.iter().any(|o| real.starts_with(o)) {
        return Err("that path is in MailCraft's own data: nothing of it is read".into());
    }
    Ok(Some(at))
}

/// What the subfolder `dir` of `root` holds (`""`: the folder granted itself), at most `most`
/// entries looked at: its files and subfolders by their paths inside `root`. Links are counted,
/// never followed; hidden names are passed over.
pub(super) fn list(root: &Path, dir: &str, own: &[PathBuf], most: usize) -> Result<Listed, String> {
    let parts = parts_of(dir)?;
    let mut listed = Listed::default();
    let Some(at) = subfolder(root, &parts, own)? else { return Ok(listed) };
    let entries = std::fs::read_dir(&at).map_err(|e| format!("a folder can't be listed ({})", e.kind()))?;
    for (n, entry) in entries.enumerate() {
        if n >= most {
            listed.more = true;
            break;
        }
        let Ok(entry) = entry else {
            listed.unreadable = listed.unreadable.saturating_add(1);
            continue;
        };
        let name = entry.file_name();
        let Some(name) = name.to_str() else {
            listed.unreadable = listed.unreadable.saturating_add(1);
            continue;
        };
        if name.starts_with('.') {
            continue;
        }
        let path = if dir.is_empty() { name.to_string() } else { format!("{dir}/{name}") };
        // As it is itself, a link not followed.
        let Ok(m) = std::fs::symlink_metadata(entry.path()) else {
            listed.unreadable = listed.unreadable.saturating_add(1);
            continue;
        };
        if m.file_type().is_symlink() {
            listed.links = listed.links.saturating_add(1);
        } else if !path_ok(&path) {
            listed.unreadable = listed.unreadable.saturating_add(1);
        } else if m.is_dir() {
            // One more name must fit under it.
            if parts.len().saturating_add(1) < DEPTH_MOST && path.chars().count() < PATH_CHARS_MOST {
                listed.dirs.push(path);
            } else {
                listed.unreadable = listed.unreadable.saturating_add(1);
            }
        } else if m.is_file() {
            listed.files.push(Seen { path, size: m.len(), modified: modified_of(&m) });
        }
    }
    listed.files.sort_by(|a, b| a.path.cmp(&b.path));
    listed.dirs.sort();
    Ok(listed)
}

/// The file at `path` in `root` and where it is, checked as it is now: none where it's gone, no
/// file, or a link.
fn file_at(root: &Path, path: &str, own: &[PathBuf]) -> Result<Option<(PathBuf, std::fs::Metadata)>, String> {
    let parts = parts_of(path)?;
    let Some((name, dirs)) = parts.split_last() else { return Err("not a file's path".into()) };
    let Some(dir) = subfolder(root, dirs, own)? else { return Ok(None) };
    let at = dir.join(name);
    match std::fs::symlink_metadata(&at) {
        Ok(m) if m.is_file() && !m.file_type().is_symlink() => Ok(Some((at, m))),
        Ok(_) => Ok(None),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(format!("a file can't be reached ({})", e.kind())),
    }
}

/// The file at `path` in `root`, looked at again: as it is now, or gone.
pub(super) fn look(root: &Path, path: &str, own: &[PathBuf]) -> Result<Looked, String> {
    Ok(match file_at(root, path, own)? {
        Some((_, m)) => Looked::Is(Seen { path: path.to_string(), size: m.len(), modified: modified_of(&m) }),
        None => Looked::Gone,
    })
}

/// Whether `opened` is the file `checked` was of: the same one to the system, where it says
/// (Unix: its device and number), else one of the same size that is a file.
fn same_file(checked: &std::fs::Metadata, opened: &std::fs::Metadata) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        opened.is_file() && checked.dev() == opened.dev() && checked.ino() == opened.ino()
    }
    #[cfg(not(unix))]
    {
        opened.is_file() && checked.len() == opened.len()
    }
}

/// The file at `path` in `root` read whole, when it's at most `most` bytes: every check made
/// again right before, and the file opened the one that was checked, so a link put in its place
/// meanwhile is refused rather than read through.
pub(super) fn read(root: &Path, path: &str, own: &[PathBuf], most: u64) -> Result<Read1, String> {
    let Some((at, m)) = file_at(root, path, own)? else { return Ok(Read1::Gone) };
    let seen = Seen { path: path.to_string(), size: m.len(), modified: modified_of(&m) };
    if m.len() > most {
        return Ok(Read1::TooBig(seen));
    }
    let file = match std::fs::File::open(&at) {
        Ok(f) => f,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Read1::Gone),
        Err(e) => return Err(format!("a file couldn't be opened ({})", e.kind())),
    };
    let opened = file.metadata().map_err(|e| format!("a file couldn't be looked at ({})", e.kind()))?;
    if !same_file(&m, &opened) {
        return Err("a file changed into another as it was read: it's left unread".into());
    }
    // Where it resolves, once open: still inside the folder, outside MailCraft's own data.
    let real = std::fs::canonicalize(&at).map_err(|e| format!("a file can't be reached ({})", e.kind()))?;
    if !real.starts_with(root) || own.iter().any(|o| real.starts_with(o)) {
        return Err("a path leads outside the folder granted".into());
    }
    let mut data = Vec::new();
    // One that grew meanwhile is read no further than the most.
    let read = file.take(most.saturating_add(1)).read_to_end(&mut data);
    read.map_err(|e| format!("a file couldn't be read ({})", e.kind()))?;
    if u64::try_from(data.len()).unwrap_or(u64::MAX) > most {
        return Ok(Read1::TooBig(seen));
    }
    Ok(Read1::Is { seen: Seen { size: u64::try_from(data.len()).unwrap_or(u64::MAX), ..seen }, data })
}
