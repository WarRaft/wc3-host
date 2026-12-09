//! A map as the host offers it: its bytes (sent to whoever hasn't got
//! it), what the game checks it by, and the lobby's slots from its
//! `war3map.w3i`.

use crate::packet::{self, Slot, Slots};
use sha1::{Digest, Sha1};
use std::path::Path;
use storm_rs::MpqArchive;

/// The game's `Scripts\common.j` and `Scripts\blizzard.j` (1.26a's,
/// from War3Patch.mpq): the map's checksums are of them too. They're the
/// game's, never in this repository: the host is given them.
pub struct Scripts {
    pub common: Vec<u8>,
    pub blizzard: Vec<u8>,
}

impl Scripts {
    /// Read from a folder holding `common.j` and `blizzard.j`.
    pub fn from_folder(dir: &Path) -> std::io::Result<Scripts> {
        Ok(Scripts { common: std::fs::read(dir.join("common.j"))?, blizzard: std::fs::read(dir.join("blizzard.j"))? })
    }
}

pub struct Map {
    /// Where the game keeps it, under its folder (`Maps\Download\X.w3x`):
    /// a player without it gets it there.
    pub path: String,
    pub bytes: Vec<u8>,
    /// The file's CRC-32.
    pub crc: u32,
    /// The game's checksum of its scripts and data, and their SHA-1.
    pub xoro: u32,
    pub sha1: [u8; 20],
    pub width: u16,
    pub height: u16,
    /// The w3i's flags.
    pub options: u32,
    pub slots: Slots,
    /// The map's name (its w3i's; a `TRIGSTR_` as it is).
    pub name: String,
    /// Its forces' names (custom forces; the teams of the slots by number).
    pub forces: Vec<String>,
}

/// What a list of maps shows of one, read from its `war3map.w3i` (and
/// `war3map.wts`) alone: no checksums, quick.
#[derive(Clone, Debug)]
pub struct Info {
    /// Its name, author, description (their colour codes taken out).
    pub name: String,
    pub author: String,
    pub description: String,
    /// The slots a player may take, and all of the lobby's slots.
    pub players: usize,
    pub slots: Slots,
    pub forces: Vec<String>,
}

/// A map's [`Info`].
pub fn info(file: &Path) -> Result<Info, String> {
    let mpq = MpqArchive::open(file).map_err(|e| format!("{}: not a map ({e})", file.display()))?;
    let read = |name: &str| mpq.read_file(name).ok().filter(|b| !b.is_empty());
    let w3i = read("war3map.w3i").ok_or("no war3map.w3i in the map")?;
    let info = w3i_rs::parse(&w3i).map_err(|e| format!("war3map.w3i: {e}"))?;
    let wts = read("war3map.wts");
    let text = |s: &str| plain(&trigstr(s, wts.as_deref()));
    let slots = slots(&info);
    Ok(Info {
        name: text(&info.name),
        author: text(&info.author),
        description: text(&info.description),
        players: slots.slots.iter().filter(|s| s.status == packet::SLOT_OPEN && s.computer == 0).count(),
        slots,
        forces: info.forces.iter().map(|f| text(&f.name)).collect(),
    })
}

/// The map's name as the lobby shows it: its header's (`HM3W`, 4 bytes,
/// the name), colour codes and line breaks taken off; '' if none.
pub fn header_name(file: &Path) -> String {
    use std::io::Read;
    let mut head = vec![0u8; 512];
    let n = std::fs::File::open(file).and_then(|mut f| f.read(&mut head)).unwrap_or(0);
    head.truncate(n);
    if head.len() < 9 || &head[..4] != b"HM3W" {
        return String::new();
    }
    let raw = &head[8..];
    let end = raw.iter().position(|&b| b == 0).unwrap_or(raw.len());
    plain(&String::from_utf8_lossy(&raw[..end]).replace("|n", " ").replace("|N", " ")).split_whitespace().collect::<Vec<_>>().join(" ")
}

/// The map's picture `stem` (`war3mapPreview`, `war3mapMap`) as the game
/// finds it (.dds, .tga, .blp, the first there): its name and bytes.
pub fn picture(file: &Path, stem: &str) -> Option<(String, Vec<u8>)> {
    let mpq = MpqArchive::open(file).ok()?;
    ["dds", "tga", "blp"].iter().map(|ext| format!("{stem}.{ext}")).find(|n| mpq.has_file(n)).and_then(|n| mpq.read_file(&n).ok().filter(|b| !b.is_empty()).map(|b| (n, b)))
}

/// The map flags (w3i) the lobby reads.
const MELEE: u32 = 0x04;
const FIXED_PLAYER_SETTINGS: u32 = 0x20;
const CUSTOM_FORCES: u32 = 0x40;

/// The game's checksum of a file's bytes: each 4 bytes (then each byte
/// left) XORed in and the value turned 3 bits left.
fn xoro(data: &[u8]) -> u32 {
    let mut v = 0u32;
    let mut words = data.chunks_exact(4);
    for w in &mut words {
        v = (v ^ u32::from_le_bytes([w[0], w[1], w[2], w[3]])).rotate_left(3);
    }
    for &b in words.remainder() {
        v = (v ^ b as u32).rotate_left(3);
    }
    v
}

impl Map {
    /// The map at `file`, kept at `path` in the players' game folders.
    pub fn load(file: &Path, path: &str, scripts: &Scripts) -> Result<Map, String> {
        let bytes = std::fs::read(file).map_err(|e| format!("{}: {e}", file.display()))?;
        let mpq = MpqArchive::open(file).map_err(|e| format!("{}: not a map ({e})", file.display()))?;
        let read = |name: &str| mpq.read_file(name).ok().filter(|b| !b.is_empty());

        // Scripts: the map's own first, else the game's.
        let common = read("Scripts\\common.j").unwrap_or_else(|| scripts.common.clone());
        let blizzard = read("Scripts\\blizzard.j").unwrap_or_else(|| scripts.blizzard.clone());
        let mut sha = Sha1::new();
        let mut x = xoro(&common) ^ xoro(&blizzard);
        sha.update(&common);
        sha.update(&blizzard);
        x = (x.rotate_left(3) ^ 0x03F1_379E).rotate_left(3);
        sha.update([0x9E, 0x37, 0xF1, 0x03]);
        let script = read("war3map.j").or_else(|| read("Scripts\\war3map.j")).ok_or("no war3map.j in the map")?;
        let mut files = vec![script];
        for name in ["war3map.w3e", "war3map.wpm", "war3map.doo", "war3map.w3u", "war3map.w3b", "war3map.w3d", "war3map.w3a", "war3map.w3q"] {
            if let Some(b) = read(name) {
                files.push(b);
            }
        }
        for f in &files {
            x = (x ^ xoro(f)).rotate_left(3);
            sha.update(f);
        }

        let w3i = read("war3map.w3i").ok_or("no war3map.w3i in the map")?;
        let info = w3i_rs::parse(&w3i).map_err(|e| format!("war3map.w3i: {e}"))?;
        let slots = slots(&info);
        if slots.slots.iter().all(|s| s.status != packet::SLOT_OPEN) {
            return Err("no slot for a player in the map".into());
        }
        Ok(Map {
            path: path.to_string(),
            crc: crc32fast::hash(&bytes),
            bytes,
            xoro: x,
            sha1: sha.finalize().into(),
            width: info.playable_width as u16,
            height: info.playable_height as u16,
            options: info.flags,
            slots,
            name: trigstr(&info.name, read("war3map.wts").as_deref()),
            forces: info.forces.iter().map(|f| plain(&trigstr(&f.name, read("war3map.wts").as_deref()))).collect(),
        })
    }

    /// The stat string's flags (the game's settings): fast, the map's
    /// visibility, no observers, teams together and fixed.
    pub fn game_flags(&self) -> u32 {
        0x0000_0002 | 0x0000_0800 | 0x0000_4000 | 0x0006_0000
    }
}

/// A text without the game's colour codes (`|cAARRGGBB`, `|r`).
pub fn plain(s: &str) -> String {
    let mut out = String::new();
    let mut rest = s;
    while let Some(i) = rest.find('|') {
        out.push_str(&rest[..i]);
        let after = &rest[i + 1..];
        if (after.starts_with('c') || after.starts_with('C')) && after.len() >= 9 && after[1..9].bytes().all(|b| b.is_ascii_hexdigit()) {
            rest = &after[9..];
        } else if after.starts_with('r') || after.starts_with('R') {
            rest = &after[1..];
        } else {
            out.push('|');
            rest = after;
        }
    }
    out.push_str(rest);
    out
}

/// A `TRIGSTR_<n>` as its text in the map's `war3map.wts` (`STRING <n>`,
/// then the text between `{` and `}`); anything else as it is.
fn trigstr(s: &str, wts: Option<&[u8]>) -> String {
    let (Some(n), Some(wts)) = (s.strip_prefix("TRIGSTR_").and_then(|n| n.parse::<u32>().ok()), wts) else { return s.to_string() };
    let text = String::from_utf8_lossy(wts.strip_prefix(b"\xEF\xBB\xBF".as_slice()).unwrap_or(wts)).into_owned();
    let mut lines = text.lines();
    while let Some(l) = lines.next() {
        if l.trim().strip_prefix("STRING ").and_then(|k| k.trim().parse::<u32>().ok()) == Some(n) {
            let mut out = Vec::new();
            let mut inside = false;
            for l in lines.by_ref() {
                match l.trim() {
                    "{" if !inside => inside = true,
                    "}" if inside => return out.join("\n"),
                    _ if inside => out.push(l),
                    _ => {}
                }
            }
        }
    }
    s.to_string()
}

/// The lobby's slots as the map's players and forces make them: a human
/// player's open, a computer's taken by a computer, the rest closed; the
/// team its force; a melee map's each its own team, races chosen.
fn slots(info: &w3i_rs::Info) -> Slots {
    let race = |r: i32| match r {
        1 => packet::RACE_HUMAN,
        2 => packet::RACE_ORC,
        3 => packet::RACE_UNDEAD,
        4 => packet::RACE_NIGHTELF,
        _ => packet::RACE_RANDOM,
    };
    let melee = info.flags & MELEE != 0 || info.flags & CUSTOM_FORCES == 0;
    let fixed = info.flags & FIXED_PLAYER_SETTINGS != 0;
    let mut slots: Vec<Slot> = info
        .players
        .iter()
        .enumerate()
        .map(|(i, p)| {
            let color = p.number.clamp(0, 11) as u8;
            let team = if melee {
                i as u8
            } else {
                info.forces.iter().position(|f| f.players & (1 << color) != 0).unwrap_or(0) as u8
            };
            let (status, computer) = match p.kind {
                1 => (packet::SLOT_OPEN, 0),
                2 => (packet::SLOT_OCCUPIED, 1),
                _ => (packet::SLOT_CLOSED, 0),
            };
            let race = if melee { packet::RACE_RANDOM } else { race(p.race) };
            Slot {
                pid: 0,
                download: if computer == 1 { 100 } else { 255 },
                status,
                computer,
                team,
                color,
                race: if fixed { race } else { race | packet::RACE_SELECTABLE },
                ai: 1,
                handicap: 100,
            }
        })
        .collect();
    slots.truncate(12);
    let layout = match (info.flags & CUSTOM_FORCES != 0, fixed) {
        (false, _) => 0,
        (true, false) => 1,
        (true, true) => 3,
    };
    let players = slots.len() as u8;
    Slots { slots, seed: 0, layout, players }
}
