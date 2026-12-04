//! The game's protocol (W3GS) as 1.26a speaks it: a packet is 0xF7, its
//! id, its length (u16, the whole packet's), then its fields, little-endian
//! (an address's port big-endian, as `sockaddr_in` has it).

/// Every packet's first byte.
pub const SIGNATURE: u8 = 0xF7;

// From the host.
pub const PING_FROM_HOST: u8 = 0x01;
pub const SLOTINFOJOIN: u8 = 0x04;
pub const REJECTJOIN: u8 = 0x05;
pub const PLAYERINFO: u8 = 0x06;
pub const PLAYERLEFT: u8 = 0x07;
pub const GAMELOADED_OTHERS: u8 = 0x08;
pub const SLOTINFO: u8 = 0x09;
pub const COUNTDOWN_START: u8 = 0x0A;
pub const COUNTDOWN_END: u8 = 0x0B;
pub const INCOMING_ACTION: u8 = 0x0C;
pub const CHAT_FROM_HOST: u8 = 0x0F;
pub const START_LAG: u8 = 0x10;
pub const STOP_LAG: u8 = 0x11;
pub const LEAVERS: u8 = 0x1B;
pub const SEARCHGAME: u8 = 0x2F;
pub const GAMEINFO: u8 = 0x30;
pub const MAPCHECK: u8 = 0x3D;
pub const STARTDOWNLOAD: u8 = 0x3F;
pub const MAPPART: u8 = 0x43;
pub const INCOMING_ACTION2: u8 = 0x48;

// From a player.
pub const REQJOIN: u8 = 0x1E;
pub const LEAVEGAME: u8 = 0x21;
pub const GAMELOADED_SELF: u8 = 0x23;
pub const OUTGOING_ACTION: u8 = 0x26;
pub const OUTGOING_KEEPALIVE: u8 = 0x27;
pub const CHAT_TO_HOST: u8 = 0x28;
pub const MAPSIZE: u8 = 0x42;
pub const MAPPARTOK: u8 = 0x44;
pub const PONG_TO_HOST: u8 = 0x46;

/// The Frozen Throne's product as the packets have it ("W3XP" read
/// little-endian: "PX3W").
pub const TFT: u32 = u32::from_le_bytes(*b"PX3W");
/// The game's version: 1.26.
pub const VERSION: u32 = 26;

/// REJECTJOIN's reasons.
pub const REJECT_FULL: u32 = 0x09;
pub const REJECT_STARTED: u32 = 0x0A;

/// PLAYERLEFT's reasons.
pub const LEFT_DISCONNECT: u32 = 0x01;
pub const LEFT_LOBBY: u32 = 0x0D;

/// The most a packet's actions take before they go on in another
/// (INCOMING_ACTION2), as the game sends them.
pub const ACTIONS_MAX: usize = 1452;
/// A map's part: the bytes of one MAPPART.
pub const MAP_PART: usize = 1442;

/// A packet being made: its fields put in order, the length written last.
pub struct Out(Vec<u8>);

impl Out {
    pub fn new(id: u8) -> Out {
        Out(vec![SIGNATURE, id, 0, 0])
    }
    pub fn u8(mut self, v: u8) -> Out {
        self.0.push(v);
        self
    }
    pub fn u16(mut self, v: u16) -> Out {
        self.0.extend_from_slice(&v.to_le_bytes());
        self
    }
    pub fn u32(mut self, v: u32) -> Out {
        self.0.extend_from_slice(&v.to_le_bytes());
        self
    }
    pub fn bytes(mut self, v: &[u8]) -> Out {
        self.0.extend_from_slice(v);
        self
    }
    /// A string and its terminating zero.
    pub fn str(self, v: &str) -> Out {
        self.bytes(v.as_bytes()).u8(0)
    }
    /// An address as `sockaddr_in` (16 bytes): the family (2), the port
    /// big-endian, the IPv4 address, 8 zeros. All zero for none.
    pub fn addr(self, a: Option<([u8; 4], u16)>) -> Out {
        match a {
            Some((ip, port)) => self.u16(2).bytes(&port.to_be_bytes()).bytes(&ip).bytes(&[0; 8]),
            None => self.bytes(&[0; 16]),
        }
    }
    pub fn done(mut self) -> Vec<u8> {
        let n = self.0.len() as u16;
        self.0[2..4].copy_from_slice(&n.to_le_bytes());
        self.0
    }
}

/// A packet's fields read in order; past its end, `None`.
pub struct In<'a> {
    b: &'a [u8],
    at: usize,
}

impl<'a> In<'a> {
    /// The fields of a whole packet (its header skipped).
    pub fn new(packet: &'a [u8]) -> In<'a> {
        In { b: packet, at: 4 }
    }
    fn take(&mut self, n: usize) -> Option<&'a [u8]> {
        let s = self.b.get(self.at..self.at + n)?;
        self.at += n;
        Some(s)
    }
    pub fn u8(&mut self) -> Option<u8> {
        self.take(1).map(|s| s[0])
    }
    pub fn u16(&mut self) -> Option<u16> {
        self.take(2).map(|s| u16::from_le_bytes([s[0], s[1]]))
    }
    pub fn u32(&mut self) -> Option<u32> {
        self.take(4).map(|s| u32::from_le_bytes([s[0], s[1], s[2], s[3]]))
    }
    /// A string up to its zero (the zero read too); its bytes as they are.
    pub fn str(&mut self) -> Option<&'a [u8]> {
        let n = self.b[self.at.min(self.b.len())..].iter().position(|&c| c == 0)?;
        let s = self.take(n)?;
        self.at += 1;
        Some(s)
    }
    pub fn rest(&mut self) -> &'a [u8] {
        let s = &self.b[self.at.min(self.b.len())..];
        self.at = self.b.len();
        s
    }
}

/// Whole packets cut from a stream's bytes as they come.
#[derive(Default)]
pub struct Frames {
    buf: Vec<u8>,
}

impl Frames {
    pub fn push(&mut self, bytes: &[u8]) {
        self.buf.extend_from_slice(bytes);
    }
    /// The next whole packet; `Err` when the bytes aren't the protocol's.
    pub fn next(&mut self) -> Result<Option<Vec<u8>>, ()> {
        if self.buf.len() < 4 {
            return Ok(None);
        }
        if self.buf[0] != SIGNATURE {
            return Err(());
        }
        let n = u16::from_le_bytes([self.buf[2], self.buf[3]]) as usize;
        if n < 4 {
            return Err(());
        }
        if self.buf.len() < n {
            return Ok(None);
        }
        Ok(Some(self.buf.drain(..n).collect()))
    }
}

/// The game's encoding of the stat string (GAMEINFO's map settings): no
/// zero byte in it. Each 7 bytes are a mask and the bytes: an even byte
/// made odd (+1), its bit in the mask clear; an odd one as it is, its bit
/// set (bit 0 always set).
pub fn encode_stat(data: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(data.len() + data.len() / 7 + 2);
    for chunk in data.chunks(7) {
        let mut mask = 1u8;
        for (i, &b) in chunk.iter().enumerate() {
            if b & 1 == 1 {
                mask |= 1 << (i + 1);
            }
        }
        out.push(mask);
        out.extend(chunk.iter().map(|&b| b | 1));
    }
    out
}

/// What [`encode_stat`] made, back.
pub fn decode_stat(data: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(data.len());
    for chunk in data.chunks(8) {
        let mask = chunk[0];
        for (i, &b) in chunk[1..].iter().enumerate() {
            out.push(if mask & (1 << (i + 1)) != 0 { b } else { b - 1 });
        }
    }
    out
}

/// One slot of the lobby, as SLOTINFO has it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Slot {
    /// The player's id in it, 0 for none.
    pub pid: u8,
    /// How much of the map the player has, in percent; 255 not known.
    pub download: u8,
    pub status: u8,
    /// 1 a computer.
    pub computer: u8,
    pub team: u8,
    pub color: u8,
    pub race: u8,
    /// A computer's level: 0 easy, 1 normal, 2 insane.
    pub ai: u8,
    pub handicap: u8,
}

pub const SLOT_OPEN: u8 = 0;
pub const SLOT_CLOSED: u8 = 1;
pub const SLOT_OCCUPIED: u8 = 2;

pub const RACE_HUMAN: u8 = 0x01;
pub const RACE_ORC: u8 = 0x02;
pub const RACE_NIGHTELF: u8 = 0x04;
pub const RACE_UNDEAD: u8 = 0x08;
pub const RACE_RANDOM: u8 = 0x20;
pub const RACE_SELECTABLE: u8 = 0x40;

/// The lobby's slots and what goes with them in SLOTINFO.
#[derive(Clone, Debug)]
pub struct Slots {
    pub slots: Vec<Slot>,
    pub seed: u32,
    /// 0 melee, 1 custom forces, 3 custom forces with fixed player
    /// settings.
    pub layout: u8,
    /// The slots players may take (not observers').
    pub players: u8,
}

impl Slots {
    fn put(&self, o: Out) -> Out {
        let mut o = o.u16(7 + 9 * self.slots.len() as u16).u8(self.slots.len() as u8);
        for s in &self.slots {
            o = o.bytes(&[s.pid, s.download, s.status, s.computer, s.team, s.color, s.race, s.ai, s.handicap]);
        }
        o.u32(self.seed).u8(self.layout).u8(self.players)
    }
}

pub fn slotinfo(s: &Slots) -> Vec<u8> {
    s.put(Out::new(SLOTINFO)).done()
}

/// The answer to a join: the slots, the joiner's id, the address the
/// host sees them at (none: no player connects to another directly).
pub fn slotinfojoin(s: &Slots, pid: u8) -> Vec<u8> {
    s.put(Out::new(SLOTINFOJOIN)).u8(pid).addr(None).done()
}

pub fn rejectjoin(reason: u32) -> Vec<u8> {
    Out::new(REJECTJOIN).u32(reason).done()
}

/// A player of the game made known to another. No addresses: players
/// reach each other through the host only.
pub fn playerinfo(pid: u8, name: &str) -> Vec<u8> {
    Out::new(PLAYERINFO).u32(2).u8(pid).str(name).u8(1).u8(0).addr(None).addr(None).done()
}

pub fn playerleft(pid: u8, reason: u32) -> Vec<u8> {
    Out::new(PLAYERLEFT).u8(pid).u32(reason).done()
}

pub fn gameloaded_others(pid: u8) -> Vec<u8> {
    Out::new(GAMELOADED_OTHERS).u8(pid).done()
}

pub fn ping(ms: u32) -> Vec<u8> {
    Out::new(PING_FROM_HOST).u32(ms).done()
}

pub fn leavers() -> Vec<u8> {
    Out::new(LEAVERS).done()
}

/// A chat message from `from` to `to` (0x10 the lobby's; 0x20 the game's,
/// `scope` its addressees: 0 all, 1 allies, 2 observers, 3+n player n).
pub fn chat(to: &[u8], from: u8, text: &str, game_scope: Option<u32>) -> Vec<u8> {
    let mut o = Out::new(CHAT_FROM_HOST).u8(to.len() as u8).bytes(to).u8(from);
    o = match game_scope {
        Some(s) => o.u8(0x20).u32(s),
        None => o.u8(0x10),
    };
    o.str(text).done()
}

/// What the host says of the map: its path in the game's folder, its
/// size, its file's CRC-32, the game's checksum (xoro) and SHA-1 of it.
pub fn mapcheck(path: &str, size: u32, crc: u32, xoro: u32, sha1: &[u8; 20]) -> Vec<u8> {
    Out::new(MAPCHECK).u32(1).str(path).u32(size).u32(crc).u32(xoro).bytes(sha1).done()
}

pub fn startdownload(from: u8) -> Vec<u8> {
    Out::new(STARTDOWNLOAD).u32(1).u8(from).done()
}

pub fn mappart(to: u8, from: u8, offset: u32, data: &[u8]) -> Vec<u8> {
    Out::new(MAPPART).u8(to).u8(from).u32(1).u32(offset).u32(crc32fast::hash(data)).bytes(data).done()
}

/// One turn's actions (each the player's id, its length, its bytes),
/// split as the game splits them: what doesn't fit goes first in
/// INCOMING_ACTION2s, the last packet the turn's INCOMING_ACTION.
pub fn incoming_actions(interval: u16, actions: &[(u8, Vec<u8>)]) -> Vec<Vec<u8>> {
    let mut out = Vec::new();
    let mut sub: Vec<u8> = Vec::new();
    let flush = |sub: &[u8], id: u8, interval: u16| {
        let o = Out::new(id).u16(interval);
        if sub.is_empty() { o.done() } else { o.u16(crc32fast::hash(sub) as u16).bytes(sub).done() }
    };
    for (pid, data) in actions {
        let n = 3 + data.len();
        if !sub.is_empty() && sub.len() + n > ACTIONS_MAX {
            out.push(flush(&sub, INCOMING_ACTION2, 0));
            sub.clear();
        }
        sub.push(*pid);
        sub.extend_from_slice(&(data.len() as u16).to_le_bytes());
        sub.extend_from_slice(data);
    }
    out.push(flush(&sub, INCOMING_ACTION, interval));
    out
}

pub fn start_lag(players: &[(u8, u32)]) -> Vec<u8> {
    let mut o = Out::new(START_LAG).u8(players.len() as u8);
    for &(pid, ms) in players {
        o = o.u8(pid).u32(ms);
    }
    o.done()
}

pub fn stop_lag(pid: u8, ms: u32) -> Vec<u8> {
    Out::new(STOP_LAG).u8(pid).u32(ms).done()
}

/// A LAN game's announcement, to UDP 6112: the game listed in Local Area
/// Network, joined at the sender's address and `port`.
pub struct GameInfo<'a> {
    pub host_counter: u32,
    pub entry_key: u32,
    pub name: &'a str,
    /// The map's settings (the stat string's flags).
    pub flags: u32,
    pub width: u16,
    pub height: u16,
    pub xoro: u32,
    pub path: &'a str,
    pub host: &'a str,
    pub slots_total: u32,
    pub slots_open: u32,
    pub uptime: u32,
    pub port: u16,
}

pub fn gameinfo(g: &GameInfo) -> Vec<u8> {
    let stat = Out(Vec::new()).u32(g.flags).u8(0).u16(g.width).u16(g.height).u32(g.xoro).str(g.path).str(g.host).u8(0).0;
    Out::new(GAMEINFO)
        .u32(TFT)
        .u32(VERSION)
        .u32(g.host_counter)
        .u32(g.entry_key)
        .str(g.name)
        .u8(0)
        .bytes(&encode_stat(&stat))
        .u8(0)
        .u32(g.slots_total)
        .u32(1)
        .u32(1)
        .u32(g.slots_open)
        .u32(g.uptime)
        .u16(g.port)
        .done()
}

#[cfg(test)]
#[path = "packet.test.rs"]
mod tests;
