//! ROM discovery and header parsing.

use std::path::{Path, PathBuf};

const ROM_EXTENSIONS: [&str; 6] = ["z64", "n64", "v64", "bin", "zip", "7z"];

#[derive(Clone, Debug, PartialEq)]
pub struct RomEntry {
    pub path: PathBuf,
    /// File name shown in the list.
    pub name: String,
    /// Internal title from the cartridge header, empty for archives.
    pub title: String,
    pub region: &'static str,
    pub size: u64,
}

pub fn is_rom(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| ROM_EXTENSIONS.contains(&e.to_ascii_lowercase().as_str()))
}

fn region_name(code: u8) -> &'static str {
    match code {
        b'E' | b'N' => "USA",
        b'P' | b'X' | b'Y' | b'D' | b'F' | b'I' | b'S' | b'H' | b'U' | b'W' => "Europe",
        b'J' => "Japan",
        b'A' => "Asia",
        b'B' => "Brazil",
        b'C' => "China",
        b'K' => "Korea",
        _ => "Unknown",
    }
}

/// Puts the first `0x40` header bytes into big-endian (z64) order.
fn to_big_endian(header: &mut [u8]) {
    match header.first().copied() {
        // v64: every 16-bit pair is swapped
        Some(0x37) => header
            .as_chunks_mut::<2>()
            .0
            .iter_mut()
            .for_each(|c| c.swap(0, 1)),
        // n64: every 32-bit word is reversed
        Some(0x40) => header
            .as_chunks_mut::<4>()
            .0
            .iter_mut()
            .for_each(|c| c.reverse()),
        _ => {}
    }
}

/// Title and region from a cartridge header (needs at least `0x40` bytes).
pub fn parse_header(header: &[u8]) -> Option<(String, &'static str)> {
    if header.len() < 0x40 {
        return None;
    }
    let mut copy = header[..0x40].to_vec();
    to_big_endian(&mut copy);
    if copy[..4] != [0x80, 0x37, 0x12, 0x40] {
        return None;
    }
    let title: String = copy[0x20..0x34]
        .iter()
        .map(|&b| {
            if (0x20..0x7F).contains(&b) {
                b as char
            } else {
                ' '
            }
        })
        .collect::<String>()
        .trim()
        .to_string();
    Some((title, region_name(copy[0x3E])))
}

fn entry(path: PathBuf) -> RomEntry {
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let size = std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
    let mut title = String::new();
    let mut region = "";
    let is_raw = path
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| !matches!(e.to_ascii_lowercase().as_str(), "zip" | "7z"));
    if is_raw && let Ok(mut file) = std::fs::File::open(&path) {
        use std::io::Read;
        let mut header = [0u8; 0x40];
        if file.read_exact(&mut header).is_ok()
            && let Some((t, r)) = parse_header(&header)
        {
            title = t;
            region = r;
        }
    }
    RomEntry {
        path,
        name,
        title,
        region,
        size,
    }
}

fn walk(dir: &Path, depth: u32, out: &mut Vec<PathBuf>) {
    let Ok(read) = std::fs::read_dir(dir) else {
        return;
    };
    for item in read.flatten() {
        let path = item.path();
        if path.is_dir() {
            if depth > 0 {
                walk(&path, depth - 1, out);
            }
        } else if is_rom(&path) {
            out.push(path);
        }
    }
}

/// ROMs under `root` (two folder levels deep), sorted by name ignoring case.
pub fn scan(root: &Path) -> Vec<RomEntry> {
    let mut paths = Vec::new();
    walk(root, 2, &mut paths);
    let mut roms: Vec<RomEntry> = paths.into_iter().map(entry).collect();
    roms.sort_by_key(|r| r.name.to_ascii_lowercase());
    roms
}

/// "16.0 MB" style size.
pub fn format_size(bytes: u64) -> String {
    if bytes >= 1 << 20 {
        format!("{:.1} MB", bytes as f64 / (1 << 20) as f64)
    } else {
        format!("{} KB", bytes.div_ceil(1024))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn header(first: [u8; 4], title: &str, region: u8) -> Vec<u8> {
        let mut h = vec![0u8; 0x40];
        h[..4].copy_from_slice(&first);
        h[0x20..0x20 + title.len()].copy_from_slice(title.as_bytes());
        h[0x3E] = region;
        h
    }

    #[test]
    fn parses_big_endian_header() {
        let h = header([0x80, 0x37, 0x12, 0x40], "BANJO-KAZOOIE", b'P');
        assert_eq!(
            parse_header(&h),
            Some(("BANJO-KAZOOIE".to_string(), "Europe"))
        );
    }

    #[test]
    fn parses_byte_swapped_header() {
        let mut h = header([0x80, 0x37, 0x12, 0x40], "ZELDA MAJORA", b'E');
        h.as_chunks_mut::<2>()
            .0
            .iter_mut()
            .for_each(|c| c.swap(0, 1));
        assert_eq!(parse_header(&h), Some(("ZELDA MAJORA".to_string(), "USA")));
    }

    #[test]
    fn parses_little_endian_header() {
        let mut h = header([0x80, 0x37, 0x12, 0x40], "SUPER MARIO 64", b'J');
        h.as_chunks_mut::<4>()
            .0
            .iter_mut()
            .for_each(|c| c.reverse());
        assert_eq!(
            parse_header(&h),
            Some(("SUPER MARIO 64".to_string(), "Japan"))
        );
    }

    #[test]
    fn rejects_garbage_and_short_input() {
        assert_eq!(parse_header(&[0u8; 0x40]), None);
        assert_eq!(parse_header(&[0x80, 0x37]), None);
    }

    #[test]
    fn extension_filter_ignores_case() {
        assert!(is_rom(Path::new("a/Game.Z64")));
        assert!(is_rom(Path::new("game.7z")));
        assert!(!is_rom(Path::new("readme.txt")));
        assert!(!is_rom(Path::new("noext")));
    }

    #[test]
    fn sizes_are_readable() {
        assert_eq!(format_size(16 * 1024 * 1024), "16.0 MB");
        assert_eq!(format_size(1500), "2 KB");
    }
}
