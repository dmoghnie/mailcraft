//! Where a file goes in a folder granted, and writing it there: the path the model gave read as
//! names inside the folder (never a full path, never `..`, each name made safe), its subfolders
//! made private to the person (`0700` on Unix), none of them a link, the folder itself still the
//! one granted and outside MailCraft's own data, all checked again right before the file is
//! written. The file is written whole or not at all, and never over another: a name taken gets a
//! number (`name (2).pdf`), and craft-atomic's `write_new` places it by a link that fails rather
//! than replace a file that appeared meanwhile. It's made as any new file is (on Unix `0666` less
//! the umask), so never with permission to run.

use std::io;
use std::path::{Path, PathBuf};

/// The most names a path inside the folder has: its subfolders and the file's.
pub(super) const PARTS_MOST: usize = 8;
/// The longest path asked for, in characters.
const PATH_CHARS_MOST: usize = 512;
/// The highest number a name that's taken is given (`name (999).pdf`).
const NUMBERED_MOST: u32 = 999;

/// A file saved: its path inside the folder (`/` between names), its size, and whether its name
/// was taken, so it was given a number.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct Placed {
    pub path: String,
    pub bytes: usize,
    pub renamed: bool,
}

/// Whether `path` starts with a drive (`C:`): Windows' full path, or one on a drive's own folder.
fn has_drive(path: &str) -> bool {
    let b = path.as_bytes();
    b.first().is_some_and(u8::is_ascii_alphabetic) && b.get(1) == Some(&b':')
}

/// The names `path`, as the model wrote it, gives inside the folder (`/` or `\` between them),
/// each made safe as an attachment's name is; why not, when it's a full path, goes up (`..`),
/// ends in no file's name, or is too long or deep.
pub(super) fn parts_of(path: &str) -> Result<Vec<String>, String> {
    let path = path.trim();
    if path.is_empty() {
        return Err("`path` is where in the folder the file goes, ending with its name".into());
    }
    if path.chars().count() > PATH_CHARS_MOST {
        return Err(format!("`path` is at most {PATH_CHARS_MOST} characters"));
    }
    if path.starts_with(['/', '\\', '~']) || has_drive(path) {
        return Err("`path` is inside the folder: not a full path (no leading /, \\, ~ or drive)".into());
    }
    let given: Vec<&str> = path.split(['/', '\\']).map(str::trim).collect();
    if given.contains(&"..") {
        return Err("`path` stays inside the folder: no `..`".into());
    }
    if given.last().is_none_or(|last| last.is_empty() || *last == ".") {
        return Err("`path` ends with the file's name".into());
    }
    let parts: Vec<String> = given.into_iter().filter(|p| !p.is_empty() && *p != ".").map(mailcraft_mime::sanitize_filename).collect();
    if parts.len() > PARTS_MOST {
        return Err(format!("`path` goes at most {} folders deep", PARTS_MOST.saturating_sub(1)));
    }
    Ok(parts)
}

/// `name` with `n` added before its extension: `scan (2).pdf`.
fn numbered(name: &str, n: u32) -> String {
    match name.rsplit_once('.').filter(|(stem, _)| !stem.is_empty()) {
        Some((stem, ext)) => format!("{stem} ({n}).{ext}"),
        None => format!("{name} ({n})"),
    }
}

/// A subfolder made, private to the person.
fn make_dir(at: &Path) -> io::Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        std::fs::DirBuilder::new().mode(0o700).create(at)
    }
    #[cfg(not(unix))]
    {
        std::fs::create_dir(at)
    }
}

/// Why `root`, the folder granted, can't be saved into now: gone, no longer a folder, or a link
/// (it was kept with its links resolved, so it is still itself only if it resolves to itself).
fn root_refused(root: &Path) -> Option<String> {
    let still = std::fs::symlink_metadata(root).ok().filter(|m| m.is_dir() && !m.file_type().is_symlink()).is_some()
        && std::fs::canonicalize(root).ok().as_deref() == Some(root);
    (!still).then(|| {
        "the folder granted isn't there as it was granted (moved, removed or now a link): the person can grant it again in AI settings".to_string()
    })
}

/// The subfolder of `root` that `dirs` name, its names `shown` so far for what's said: made where
/// it isn't there when `make`, else only checked. Never through a link, nor to a file, nor
/// outside `root` or into MailCraft's own data (`own`).
fn subfolder(root: &Path, dirs: &[String], own: &[PathBuf], make: bool) -> Result<PathBuf, String> {
    if let Some(why) = root_refused(root) {
        return Err(why);
    }
    let mut at = root.to_path_buf();
    let mut shown: Vec<&str> = Vec::new();
    for d in dirs {
        at.push(d);
        shown.push(d);
        let here = shown.join("/");
        match std::fs::symlink_metadata(&at) {
            Ok(m) if m.file_type().is_symlink() => return Err(format!("{here} is a link: MailCraft's AI doesn't save through links")),
            Ok(m) if m.is_dir() => {}
            Ok(_) => return Err(format!("{here} is a file, not a folder")),
            Err(e) if e.kind() == io::ErrorKind::NotFound && make => {
                make_dir(&at).map_err(|e| format!("the folder {here} couldn't be made ({})", e.kind()))?;
            }
            Err(e) => return Err(format!("{here} can't be reached ({})", e.kind())),
        }
    }
    let real = std::fs::canonicalize(&at).map_err(|e| format!("that folder can't be reached ({})", e.kind()))?;
    if !real.starts_with(root) {
        return Err("that path leads outside the folder granted".into());
    }
    if own.iter().any(|o| real.starts_with(o)) {
        return Err("that path is in MailCraft's own data".into());
    }
    Ok(at)
}

/// `data` saved in `root`, the folder granted (its path with links resolved), at `parts` (from
/// [`parts_of`]), under a number where its name is taken; never in MailCraft's own folders
/// (`own`). What was saved, or why not, in words for the model (no full path).
pub(super) fn place(root: &Path, parts: &[String], data: &[u8], own: &[PathBuf]) -> Result<Placed, String> {
    let (name, dirs) = parts.split_last().ok_or("`path` ends with the file's name")?;
    let dir = subfolder(root, dirs, own, true)?;
    let inside = |file: &str| dirs.iter().map(String::as_str).chain([file]).collect::<Vec<_>>().join("/");
    for n in 1..=NUMBERED_MOST {
        let file = if n == 1 { name.clone() } else { numbered(name, n) };
        let target = dir.join(&file);
        match std::fs::symlink_metadata(&target) {
            // Anything there, a link too, keeps its name: the next number is tried.
            Ok(_) => continue,
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            Err(e) => return Err(format!("{} can't be reached ({})", inside(&file), e.kind())),
        }
        // Checked again right before writing: the folder and each subfolder as they were.
        subfolder(root, dirs, own, false)?;
        match craft_atomic::write_new(&target, data) {
            Ok(()) => return Ok(Placed { path: inside(&file), bytes: data.len(), renamed: n > 1 }),
            // One appeared meanwhile: it stays as it is, and the next number is tried.
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(format!("{} couldn't be written ({})", inside(&file), e.kind())),
        }
    }
    Err(format!("{} and every numbered name up to ({NUMBERED_MOST}) are taken", inside(name)))
}
