//! Vosk model management: locate, download, verify and extract (zip-slip safe).

use std::io::Read;
use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};

/// The description of one downloadable model.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModelInfo {
    pub key: &'static str,
    pub dirname: &'static str,
    pub url: &'static str,
    pub size_mb: i64,
    /// Alphacephei publishes no checksums; `--sha256` enforces one.
    pub sha256: Option<&'static str>,
}

/// The models VoiceType knows.
pub const MODELS: [ModelInfo; 2] = [
    ModelInfo {
        key: "fa-small",
        dirname: "vosk-model-small-fa-0.42",
        url: "https://alphacephei.com/vosk/models/vosk-model-small-fa-0.42.zip",
        size_mb: 53,
        sha256: None,
    },
    ModelInfo {
        key: "fa",
        dirname: "vosk-model-fa-0.42",
        url: "https://alphacephei.com/vosk/models/vosk-model-fa-0.42.zip",
        size_mb: 1600,
        sha256: None,
    },
];

/// A model could not be installed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModelError(pub String);

impl std::fmt::Display for ModelError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for ModelError {}

/// The directory the user's models live in.
pub fn user_models_dir() -> PathBuf {
    let base = std::env::var("XDG_DATA_HOME")
        .ok()
        .filter(|s| !s.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            let home = std::env::var("HOME").unwrap_or_else(|_| "/".to_string());
            PathBuf::from(home).join(".local").join("share")
        });
    base.join("voicetype").join("models")
}

/// The directories that are searched for an installed model.
pub fn search_dirs() -> Vec<PathBuf> {
    vec![PathBuf::from("/usr/share/vosk"), user_models_dir()]
}

/// The installed models, by key.
pub fn installed(dirs: Option<&[PathBuf]>) -> Vec<(String, PathBuf)> {
    let dirs = match dirs {
        Some(d) => d.to_vec(),
        None => search_dirs(),
    };
    let mut found = Vec::new();
    for dir in dirs {
        for info in MODELS.iter() {
            let path = dir.join(info.dirname);
            if path.is_dir() {
                found.push((info.key.to_string(), path));
            }
        }
    }
    found
}

/// The SHA-256 of a file.
pub fn sha256_file(path: &Path) -> std::io::Result<String> {
    let mut file = std::fs::File::open(path)?;
    let mut hasher = Sha256::new();
    let mut buffer = vec![0u8; 1 << 20];
    loop {
        let read = file.read(&mut buffer)?;
        if read == 0 {
            break;
        }
        hasher.update(&buffer[..read]);
    }
    Ok(hex::encode(hasher.finalize()))
}

/// Extract an archive, refusing the paths that would escape the destination.
pub fn safe_extract(
    archive: &Path,
    dest: &Path,
) -> Result<(), ModelError> {
    let file = std::fs::File::open(archive)
        .map_err(|e| ModelError(format!("cannot read the archive: {e}")))?;
    let mut zip = zip::ZipArchive::new(file)
        .map_err(|e| ModelError(format!("not a valid zip archive: {e}")))?;
    for index in 0..zip.len() {
        let entry = zip
            .by_index(index)
            .map_err(|e| ModelError(format!("not a valid zip archive: {e}")))?;
        let Some(name) = entry.enclosed_name() else {
            let raw = entry.name().to_string();
            return Err(ModelError(format!("unsafe path in archive: {raw}")));
        };
        let target = dest.join(&name);
        let root = dest.canonicalize().unwrap_or_else(|_| dest.to_path_buf());
        let resolved = target.canonicalize().unwrap_or_else(|_| {
            // The file does not exist yet: resolve the parent instead.
            match target.parent() {
                Some(parent) => parent
                    .canonicalize()
                    .unwrap_or_else(|_| parent.to_path_buf())
                    .join(target.file_name().unwrap_or_default()),
                None => target.clone(),
            }
        });
        if resolved != root && !resolved.starts_with(&root) {
            return Err(ModelError(format!(
                "unsafe path in archive: {}",
                name.display()
            )));
        }
    }
    zip.extract(dest)
        .map_err(|e| ModelError(format!("cannot extract the archive: {e}")))?;
    Ok(())
}

/// Download and install a model.
pub fn install(
    key: &str,
    dest_dir: Option<&Path>,
    url: Option<&str>,
    expected_sha256: Option<&str>,
    mut progress: Option<&mut dyn FnMut(u64, u64)>,
) -> Result<PathBuf, ModelError> {
    let Some(info) = MODELS.iter().find(|m| m.key == key) else {
        return Err(ModelError(format!(
            "unknown model '{key}' (available: {})",
            MODELS.iter().map(|m| m.key).collect::<Vec<_>>().join(", ")
        )));
    };
    let dest_dir = dest_dir
        .map(|p| p.to_path_buf())
        .unwrap_or_else(user_models_dir);
    let final_path = dest_dir.join(info.dirname);
    if final_path.is_dir() {
        return Ok(final_path);
    }
    let expected = expected_sha256.or(info.sha256);
    std::fs::create_dir_all(&dest_dir)
        .map_err(|e| ModelError(format!("cannot create {}: {e}", dest_dir.display())))?;
    let temp = tempfile::tempdir_in(&dest_dir)
        .map_err(|e| ModelError(format!("cannot create a temporary directory: {e}")))?;
    let archive = temp.path().join("model.zip");

    let client = reqwest::blocking::Client::builder()
        .timeout(std::time::Duration::from_secs(60))
        .build()
        .map_err(|e| ModelError(format!("download failed: {e}")))?;
    let url = url.unwrap_or(info.url);
    let mut response = client
        .get(url)
        .send()
        .map_err(|e| ModelError(format!("download failed: {e}")))?;
    if !response.status().is_success() {
        return Err(ModelError(format!(
            "download failed: HTTP {}",
            response.status().as_u16()
        )));
    }
    let total = response.content_length().unwrap_or(0);
    let mut done = 0u64;
    let mut file = std::fs::File::create(&archive)
        .map_err(|e| ModelError(format!("download failed: {e}")))?;
    let mut buffer = vec![0u8; 1 << 20];
    loop {
        let read = response
            .read(&mut buffer)
            .map_err(|e| ModelError(format!("download failed: {e}")))?;
        if read == 0 {
            break;
        }
        use std::io::Write;
        file.write_all(&buffer[..read])
            .map_err(|e| ModelError(format!("download failed: {e}")))?;
        done += read as u64;
        if let Some(callback) = progress.as_deref_mut() {
            callback(done, total);
        }
    }
    drop(file);

    let digest = sha256_file(&archive)
        .map_err(|e| ModelError(format!("cannot read the archive: {e}")))?;
    if let Some(expected) = expected {
        if digest != expected.to_lowercase() {
            return Err(ModelError(format!(
                "checksum mismatch: expected {expected}, got {digest}"
            )));
        }
    }
    let extract_to = temp.path().join("x");
    std::fs::create_dir_all(&extract_to)
        .map_err(|e| ModelError(format!("cannot extract the archive: {e}")))?;
    safe_extract(&archive, &extract_to)?;
    let extracted = extract_to.join(info.dirname);
    if !extracted.is_dir() {
        return Err(ModelError(format!(
            "archive does not contain '{}/'",
            info.dirname
        )));
    }
    let manifest = format!("{{\"key\": \"{key}\", \"sha256\": \"{digest}\"}}");
    std::fs::write(extracted.join("voicetype-manifest.json"), manifest)
        .map_err(|e| ModelError(format!("cannot write the manifest: {e}")))?;
    std::fs::rename(&extracted, &final_path).map_err(|e| {
        ModelError(format!(
            "cannot move the model to {}: {e}",
            final_path.display()
        ))
    })?;
    Ok(final_path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_models_are_listed() {
        assert_eq!(MODELS.len(), 2);
        assert_eq!(MODELS[0].key, "fa-small");
    }

    #[test]
    fn an_unknown_model_is_refused() {
        let err = install("nope", None, None, None, None).unwrap_err();
        assert!(err.0.starts_with("unknown model 'nope'"));
    }
}
