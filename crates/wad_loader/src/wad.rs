//! Bounds-checked IWAD/PWAD archive reader supporting ordered PWAD lump overrides.

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};

use thiserror::Error;

#[derive(Error, Debug)]
pub enum WadError {
    #[error("I/O error reading {path}: {source}")]
    Io {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },
    #[error("Invalid WAD header: {0}")]
    InvalidHeader(&'static str),
    #[error("WAD directory out of bounds (offset={offset}, count={count}, len={len})")]
    DirectoryOutOfBounds {
        offset: usize,
        count: usize,
        len: usize,
    },
    #[error("Lump '{0}' out of bounds")]
    LumpOutOfBounds(String),
    #[error("Required lump '{0}' not found")]
    MissingLump(String),
    #[error("Malformed lump '{name}': {reason}")]
    MalformedLump { name: String, reason: String },
    #[error("No IWAD file found (use --iwad <path> or run scripts/fetch_freedoom.sh)")]
    IwadNotFound,
}

pub type WadResult<T> = Result<T, WadError>;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WadKind {
    Iwad,
    Pwad,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GameMode {
    Doom1,
    Doom2,
}

/// Normalize a lump name to uppercase ASCII trimmed of trailing NULs (max 8 bytes).
pub fn normalize_name(raw: &[u8]) -> [u8; 8] {
    let mut out = [0u8; 8];
    for (i, &b) in raw.iter().take(8).enumerate() {
        if b == 0 {
            break;
        }
        out[i] = b.to_ascii_uppercase();
    }
    out
}

pub fn name_from_str(s: &str) -> [u8; 8] {
    normalize_name(s.as_bytes())
}

pub fn name_to_string(name: &[u8; 8]) -> String {
    let end = name.iter().position(|&b| b == 0).unwrap_or(8);
    String::from_utf8_lossy(&name[..end]).into_owned()
}

#[derive(Clone, Debug)]
pub struct LumpEntry {
    pub name: [u8; 8],
    pub file_index: usize,
    pub offset: usize,
    pub size: usize,
}

impl LumpEntry {
    pub fn name_str(&self) -> String {
        name_to_string(&self.name)
    }
}

#[derive(Debug)]
struct RawWadFile {
    kind: WadKind,
    data: Vec<u8>,
}

/// Archive holding an IWAD and zero or more PWAD override layers.
#[derive(Debug)]
pub struct WadArchive {
    files: Vec<RawWadFile>,
    lumps: Vec<LumpEntry>,
    /// Maps normalized lump name to the LAST (highest-precedence) index in `lumps`.
    by_name: HashMap<[u8; 8], usize>,
    pub iwad_path: PathBuf,
    pub game_mode: GameMode,
}

impl WadArchive {
    pub fn open_iwad(path: impl AsRef<Path>) -> WadResult<Self> {
        Self::open_with_pwads(path, &[] as &[PathBuf])
    }

    pub fn open_with_pwads<P: AsRef<Path>>(
        iwad_path: impl AsRef<Path>,
        pwads: &[P],
    ) -> WadResult<Self> {
        let iwad_buf = iwad_path.as_ref().to_path_buf();
        let mut archive = Self {
            files: Vec::new(),
            lumps: Vec::new(),
            by_name: HashMap::new(),
            iwad_path: iwad_buf.clone(),
            game_mode: GameMode::Doom2,
        };
        archive.push_file(&iwad_buf)?;
        for pwad in pwads {
            archive.push_file(pwad.as_ref())?;
        }
        archive.game_mode = archive.detect_game_mode();
        Ok(archive)
    }

    pub fn from_bytes(bytes: Vec<u8>) -> WadResult<Self> {
        let mut archive = Self {
            files: Vec::new(),
            lumps: Vec::new(),
            by_name: HashMap::new(),
            iwad_path: PathBuf::from("<memory>"),
            game_mode: GameMode::Doom2,
        };
        archive.push_bytes(bytes)?;
        archive.game_mode = archive.detect_game_mode();
        Ok(archive)
    }

    fn push_file(&mut self, path: &Path) -> WadResult<()> {
        let data = fs::read(path).map_err(|source| WadError::Io {
            path: path.to_path_buf(),
            source,
        })?;
        self.push_bytes(data)
    }

    fn push_bytes(&mut self, data: Vec<u8>) -> WadResult<()> {
        if data.len() < 12 {
            return Err(WadError::InvalidHeader("file shorter than 12-byte header"));
        }
        let kind = match &data[0..4] {
            b"IWAD" => WadKind::Iwad,
            b"PWAD" => WadKind::Pwad,
            _ => return Err(WadError::InvalidHeader("magic must be IWAD or PWAD")),
        };
        let count_i32 = i32::from_le_bytes(data[4..8].try_into().unwrap());
        let dir_off_i32 = i32::from_le_bytes(data[8..12].try_into().unwrap());
        if count_i32 < 0 || dir_off_i32 < 0 {
            return Err(WadError::InvalidHeader("negative lump count or directory offset"));
        }
        let count = count_i32 as usize;
        let dir_off = dir_off_i32 as usize;
        let dir_bytes = count
            .checked_mul(16)
            .ok_or(WadError::DirectoryOutOfBounds {
                offset: dir_off,
                count,
                len: data.len(),
            })?;
        let dir_end = dir_off
            .checked_add(dir_bytes)
            .ok_or(WadError::DirectoryOutOfBounds {
                offset: dir_off,
                count,
                len: data.len(),
            })?;
        if dir_end > data.len() {
            return Err(WadError::DirectoryOutOfBounds {
                offset: dir_off,
                count,
                len: data.len(),
            });
        }

        let file_index = self.files.len();
        self.lumps.reserve(count);
        for i in 0..count {
            let base = dir_off + i * 16;
            let filepos_i32 = i32::from_le_bytes(data[base..base + 4].try_into().unwrap());
            let size_i32 = i32::from_le_bytes(data[base + 4..base + 8].try_into().unwrap());
            if filepos_i32 < 0 || size_i32 < 0 {
                return Err(WadError::InvalidHeader("negative lump offset or size"));
            }
            let offset = filepos_i32 as usize;
            let size = size_i32 as usize;
            let name = normalize_name(&data[base + 8..base + 16]);
            if size > 0 {
                let end = offset
                    .checked_add(size)
                    .ok_or_else(|| WadError::LumpOutOfBounds(name_to_string(&name)))?;
                if end > data.len() {
                    return Err(WadError::LumpOutOfBounds(name_to_string(&name)));
                }
            }
            let idx = self.lumps.len();
            self.lumps.push(LumpEntry {
                name,
                file_index,
                offset,
                size,
            });
            self.by_name.insert(name, idx);
        }

        self.files.push(RawWadFile { kind, data });
        Ok(())
    }

    fn detect_game_mode(&self) -> GameMode {
        if self.contains("MAP01") {
            GameMode::Doom2
        } else {
            GameMode::Doom1
        }
    }

    pub fn iwad_kind(&self) -> WadKind {
        self.files.first().map(|f| f.kind).unwrap_or(WadKind::Iwad)
    }

    pub fn lumps(&self) -> &[LumpEntry] {
        &self.lumps
    }

    pub fn contains(&self, name: &str) -> bool {
        self.by_name.contains_key(&name_from_str(name))
    }

    pub fn lump_index(&self, name: &str) -> Option<usize> {
        self.by_name.get(&name_from_str(name)).copied()
    }

    pub fn lump_bytes_by_index(&self, index: usize) -> Option<&[u8]> {
        let entry = self.lumps.get(index)?;
        let file = self.files.get(entry.file_index)?;
        if entry.size == 0 {
            return Some(&[]);
        }
        file.data.get(entry.offset..entry.offset + entry.size)
    }

    pub fn lump_bytes(&self, name: &str) -> Option<&[u8]> {
        let idx = self.lump_index(name)?;
        self.lump_bytes_by_index(idx)
    }

    pub fn require_lump(&self, name: &str) -> WadResult<&[u8]> {
        self.lump_bytes(name)
            .ok_or_else(|| WadError::MissingLump(name.to_ascii_uppercase()))
    }

    /// Return all indices strictly between marker start/end lumps (supports multi-layer PWADs).
    pub fn lumps_between(&self, start_names: &[&str], end_names: &[&str]) -> Vec<usize> {
        let starts: Vec<[u8; 8]> = start_names.iter().map(|s| name_from_str(s)).collect();
        let ends: Vec<[u8; 8]> = end_names.iter().map(|s| name_from_str(s)).collect();
        let mut inside = false;
        let mut result = Vec::new();
        for (i, entry) in self.lumps.iter().enumerate() {
            if starts.contains(&entry.name) {
                inside = true;
                continue;
            }
            if ends.contains(&entry.name) {
                inside = false;
                continue;
            }
            if inside && entry.size > 0 {
                result.push(i);
            }
        }
        result
    }

    /// Discover all available maps (`MAP01..MAP32` or `E1M1..E4M9`).
    pub fn list_maps(&self) -> Vec<String> {
        let mut maps = Vec::new();
        for i in 0..self.lumps.len() {
            let name = self.lumps[i].name_str();
            let is_map = (name.len() == 5
                && name.starts_with("MAP")
                && name[3..].bytes().all(|b| b.is_ascii_digit()))
                || (name.len() == 4
                    && name.as_bytes()[0] == b'E'
                    && name.as_bytes()[1].is_ascii_digit()
                    && name.as_bytes()[2] == b'M'
                    && name.as_bytes()[3].is_ascii_digit());
            if is_map && i + 1 < self.lumps.len() && self.lumps[i + 1].name_str() == "THINGS" {
                if !maps.contains(&name) {
                    maps.push(name);
                }
            }
        }
        maps
    }
}

/// Auto-discover an IWAD file from common workspace and system paths.
pub fn discover_iwad(explicit: Option<&Path>) -> WadResult<PathBuf> {
    if let Some(p) = explicit {
        if p.exists() {
            return Ok(p.to_path_buf());
        }
        return Err(WadError::Io {
            path: p.to_path_buf(),
            source: std::io::Error::new(std::io::ErrorKind::NotFound, "specified IWAD not found"),
        });
    }

    let candidates = [
        "assets/freedoom/freedoom2.wad",
        "assets/freedoom/freedoom1.wad",
        "freedoom2.wad",
        "freedoom1.wad",
        "doom2.wad",
        "DOOM2.WAD",
        "doom.wad",
        "DOOM.WAD",
    ];
    for c in candidates {
        let p = PathBuf::from(c);
        if p.exists() {
            return Ok(p);
        }
    }

    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            for rel in [
                "assets/freedoom/freedoom2.wad",
                "assets/freedoom/freedoom1.wad",
                "../../assets/freedoom/freedoom2.wad",
                "../../assets/freedoom/freedoom1.wad",
            ] {
                let p = dir.join(rel);
                if p.exists() {
                    return Ok(p);
                }
            }
        }
    }

    for sys in [
        "/usr/share/games/doom/freedoom2.wad",
        "/usr/share/games/doom/freedoom1.wad",
        "/usr/share/doom/freedoom2.wad",
    ] {
        let p = PathBuf::from(sys);
        if p.exists() {
            return Ok(p);
        }
    }

    Err(WadError::IwadNotFound)
}
