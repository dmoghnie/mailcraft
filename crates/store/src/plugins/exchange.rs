//! A portable folder contains a revision manifest and its named files, without installation state.
use super::*;
use std::io::Read;

fn read_file(path: &Path, limit: usize) -> Result<Vec<u8>> {
    let meta = std::fs::symlink_metadata(path).map_err(io_err(path))?;
    if !meta.is_file() || meta.len() > limit as u64 {
        return Err(invalid("invalid plugin file type or size"));
    }
    let mut bytes = Vec::new();
    std::fs::File::open(path).map_err(io_err(path))?.take(limit as u64 + 1).read_to_end(&mut bytes).map_err(io_err(path))?;
    if bytes.len() > limit {
        return Err(invalid("plugin file exceeds the size limit"));
    }
    Ok(bytes)
}

impl Bundle {
    pub fn from_folder(dir: &Path) -> Result<Self> {
        if !std::fs::symlink_metadata(dir).map_err(io_err(dir))?.is_dir() {
            return Err(invalid("expected a plugin folder"));
        }
        let raw = read_file(&dir.join("manifest.json"), MAX_FILE)?;
        let Revision { mut bundle, filenames } = serde_json::from_slice(&raw).map_err(|_| invalid("invalid plugin manifest"))?;
        if !bundle.files.is_empty() || filenames.len() > MAX_FILES {
            return Err(invalid("invalid resource list"));
        }
        let mut remaining = MAX_TOTAL;
        for name in filenames {
            if !resource_name(&name) || bundle.files.contains_key(&name) {
                return Err(invalid("invalid resource name"));
            }
            if let Some((prefix, _)) = name.split_once('/')
                && !std::fs::symlink_metadata(dir.join(prefix)).map_err(io_err(dir))?.is_dir()
            {
                return Err(invalid("invalid component folder"));
            }
            let data = read_file(&dir.join(&name), remaining.min(MAX_FILE))?;
            remaining -= data.len();
            bundle.files.insert(name, String::from_utf8(data).map_err(|_| invalid("invalid resource encoding"))?);
        }
        bundle.validate()?;
        Ok(bundle)
    }

    /// Create a fresh folder, so a failed export never replaces someone's existing files.
    pub fn to_folder(&self, dir: &Path) -> Result<()> {
        self.validate()?;
        std::fs::create_dir(dir).map_err(io_err(dir))?;
        let mut header = self.clone();
        let files = std::mem::take(&mut header.files);
        for (name, data) in &files {
            super::super::write_atomic(&dir.join(name), data.as_bytes())?;
        }
        let manifest = Revision { bundle: header, filenames: files.into_keys().collect() };
        let path = dir.join("manifest.json");
        super::super::write_atomic(&path, &super::super::to_json(&path, &manifest)?)
    }
}
