//! One hosted game: its lobby, the map sent to who hasn't got it, the
//! countdown, the loading, then the turns. One task owns it all; each
//! player's connection is any byte stream (TCP, a WebSocket's bytes),
//! read by a task of its own that hands the game whole packets.

use crate::map::Map;
use crate::packet::{self, In};
use std::collections::{BTreeMap, VecDeque};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::sync::{mpsc, watch};

/// How a game is hosted.
#[derive(Clone)]
pub struct Settings {
    /// The game's name, as the list shows it.
    pub name: String,
    /// The host's name: the lobby's player that isn't one (it sends the
    /// map and speaks), gone when the game starts.
    pub host_name: String,
    /// A turn's length.
    pub latency: Duration,
    /// How long a lobby lasts with nobody in it (also before the first).
    pub idle: Duration,
    /// The game's countdown, 5 s as a game's own (none when the lobby was
    /// elsewhere, its countdown done there: the players' games come in to
    /// play, from the main menu).
    pub countdown: Duration,
    /// What the game's LAN list knows it by.
    pub host_counter: u32,
    pub entry_key: u32,
}

impl Settings {
    /// `name` as the game takes it: 31 bytes at most (a longer one's
    /// announcement the game drops), cut at a character's end.
    pub fn new(name: &str) -> Settings {
        let mut end = name.len().min(31);
        while !name.is_char_boundary(end) {
            end -= 1;
        }
        Settings {
            name: name[..end].to_string(),
            host_name: "WarRaft".into(),
            latency: Duration::from_millis(100),
            idle: Duration::from_secs(10 * 60),
            countdown: Duration::from_secs(5),
            host_counter: random() as u32 & 0x0FFF_FFFF | 1,
            entry_key: random() as u32,
        }
    }
}

fn random() -> u64 {
    use std::hash::{BuildHasher, Hasher};
    let mut h = std::collections::hash_map::RandomState::new().build_hasher();
    h.write_u128(Instant::now().elapsed().as_nanos());
    h.finish()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    Lobby,
    Countdown,
    Loading,
    Playing,
    Over,
}

impl State {
    pub fn name(self) -> &'static str {
        match self {
            State::Lobby => "lobby",
            State::Countdown => "countdown",
            State::Loading => "loading",
            State::Playing => "playing",
            State::Over => "over",
        }
    }
}

/// What's seen of a game from outside.
#[derive(Clone, Debug)]
pub struct Status {
    pub state: State,
    /// Its players' names, in the order they came.
    pub players: Vec<String>,
    /// Slots a player may take, and how many of them are taken.
    pub slots: usize,
    pub taken: usize,
    /// Turns after which the players' games differed (their checksums).
    pub desyncs: u32,
}

/// A game being hosted. Cloned freely; the game ends on its own.
#[derive(Clone)]
pub struct Game {
    tx: mpsc::UnboundedSender<Event>,
    status: watch::Receiver<Status>,
    pub map: Arc<Map>,
    pub settings: Arc<Settings>,
    created: Instant,
}

enum Event {
    Connect { tx: mpsc::UnboundedSender<Vec<u8>>, owner: bool, reader: tokio::task::JoinHandle<()>, id: u32 },
    Packet(u32, Vec<u8>),
    Closed(u32),
    Start,
    End,
    Arrange(Box<crate::Lobby>),
}

impl Game {
    /// A game hosted from now, in the current Tokio runtime.
    pub fn host(map: Arc<Map>, settings: Settings) -> Game {
        let (tx, rx) = mpsc::unbounded_channel();
        let mut slots = map.slots.clone();
        slots.seed = random() as u32;
        let open = slots.slots.iter().filter(|s| s.status == packet::SLOT_OPEN).count();
        let (status_tx, status) = watch::channel(Status { state: State::Lobby, players: vec![], slots: open, taken: 0, desyncs: 0 });
        let settings = Arc::new(settings);
        let host = Host {
            map: map.clone(),
            settings: settings.clone(),
            slots,
            conns: BTreeMap::new(),
            players: Vec::new(),
            virtual_host: Some(1),
            state: State::Lobby,
            countdown: None,
            turns: 0,
            desyncs: 0,
            actions: Vec::new(),
            lag: None,
            started: Instant::now(),
            empty_since: Some(Instant::now()),
            last_ping: Instant::now(),
            slots_dirty: false,
            places: Vec::new(),
            status: status_tx,
        };
        tokio::spawn(host.run(rx));
        Game { tx, status, map, settings, created: Instant::now() }
    }

    /// A player's connection: its bytes are the game's protocol. `owner`:
    /// theirs is the say to start it.
    pub fn connect<S: AsyncRead + AsyncWrite + Send + Unpin + 'static>(&self, stream: S, owner: bool) {
        static NEXT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(1);
        let id = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let (mut rd, mut wr) = tokio::io::split(stream);
        let (out_tx, mut out_rx) = mpsc::unbounded_channel::<Vec<u8>>();
        tokio::spawn(async move {
            while let Some(p) = out_rx.recv().await {
                if wr.write_all(&p).await.is_err() {
                    break;
                }
            }
            let _ = wr.shutdown().await;
        });
        let events = self.tx.clone();
        let reader = tokio::spawn(async move {
            let mut frames = packet::Frames::default();
            let mut buf = vec![0u8; 8192];
            'read: loop {
                let n = match rd.read(&mut buf).await {
                    Ok(0) | Err(_) => break,
                    Ok(n) => n,
                };
                frames.push(&buf[..n]);
                loop {
                    match frames.next() {
                        Ok(Some(p)) => {
                            if events.send(Event::Packet(id, p)).is_err() {
                                return;
                            }
                        }
                        Ok(None) => break,
                        Err(()) => break 'read,
                    }
                }
            }
            let _ = events.send(Event::Closed(id));
        });
        let _ = self.tx.send(Event::Connect { tx: out_tx, owner, reader, id });
    }

    /// The owner's start, as `!start` in the lobby's chat.
    pub fn start(&self) {
        let _ = self.tx.send(Event::Start);
    }

    /// The lobby kept elsewhere (the site's) as it's left: its slots the
    /// game's, each of its players joining into the slot of their name
    /// (one not in it: a slot nobody's). Before the players join.
    pub fn arrange(&self, lobby: &crate::Lobby) {
        let _ = self.tx.send(Event::Arrange(Box::new(lobby.clone())));
    }

    /// Ends the game (a lobby elsewhere given up: its players gone).
    pub fn end(&self) {
        let _ = self.tx.send(Event::End);
    }

    pub fn status(&self) -> Status {
        self.status.borrow().clone()
    }

    /// Waits till the game is over.
    pub async fn over(&self) {
        let mut s = self.status.clone();
        let _ = s.wait_for(|s| s.state == State::Over).await;
    }

    /// The game's LAN announcement: joined at its sender's address, `port`.
    pub fn gameinfo(&self, port: u16) -> Vec<u8> {
        packet::gameinfo(&packet::GameInfo {
            host_counter: self.settings.host_counter,
            entry_key: self.settings.entry_key,
            name: &self.settings.name,
            flags: self.map.game_flags(),
            width: self.map.width,
            height: self.map.height,
            xoro: self.map.xoro,
            path: &self.map.path,
            host: &self.settings.host_name,
            slots_total: 12,
            slots_open: 12,
            uptime: self.created.elapsed().as_secs() as u32,
            port,
        })
    }
}

/// A connection, joined or not yet.
struct Conn {
    tx: mpsc::UnboundedSender<Vec<u8>>,
    reader: tokio::task::JoinHandle<()>,
    owner: bool,
    came: Instant,
    pid: Option<u8>,
}

struct Player {
    pid: u8,
    conn: u32,
    name: String,
    /// The map's bytes this player says it has, and those sent.
    has: u32,
    sent: u32,
    downloading: bool,
    loaded: bool,
    /// Turns this player has finished (its keep-alives).
    done: u32,
    checksums: VecDeque<u32>,
    lagging: bool,
}

/// Turns a player may be behind before the game waits for it, and how
/// far it must catch up for the game to go on.
const SYNC_LIMIT: u32 = 50;
/// A lagging player is dropped after this.
const LAG_MAX: Duration = Duration::from_secs(60);
/// The map's bytes sent ahead of what a player says it has.
const DOWNLOAD_AHEAD: u32 = (packet::MAP_PART * 64) as u32;

struct Host {
    map: Arc<Map>,
    settings: Arc<Settings>,
    slots: packet::Slots,
    conns: BTreeMap<u32, Conn>,
    players: Vec<Player>,
    virtual_host: Option<u8>,
    state: State,
    countdown: Option<Instant>,
    turns: u32,
    desyncs: u32,
    actions: Vec<(u8, Vec<u8>)>,
    /// Since when the game waits for players behind.
    lag: Option<Instant>,
    started: Instant,
    empty_since: Option<Instant>,
    last_ping: Instant,
    slots_dirty: bool,
    /// Each slot's player by name ([`Game::arrange`]); empty: any slot.
    places: Vec<Option<String>>,
    status: watch::Sender<Status>,
}

impl Host {
    async fn run(mut self, mut rx: mpsc::UnboundedReceiver<Event>) {
        let mut tick = tokio::time::interval(self.settings.latency);
        tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        while self.state != State::Over {
            tokio::select! {
                e = rx.recv() => match e {
                    Some(e) => self.event(e),
                    None => break,
                },
                _ = tick.tick() => self.tick(),
            }
        }
        self.state = State::Over;
        for (_, c) in std::mem::take(&mut self.conns) {
            c.reader.abort();
        }
        self.publish();
    }

    fn event(&mut self, e: Event) {
        match e {
            Event::Connect { tx, owner, reader, id } => {
                self.conns.insert(id, Conn { tx, reader, owner, came: Instant::now(), pid: None });
            }
            Event::Packet(id, p) => self.packet(id, &p),
            Event::Closed(id) => self.drop_conn(id, packet::LEFT_DISCONNECT),
            Event::Start => self.start(),
            Event::Arrange(l) => {
                if self.state == State::Lobby && self.players.is_empty() {
                    self.slots = packet::Slots { seed: self.slots.seed, ..l.slots };
                    self.places = l.names;
                    self.publish();
                }
            }
            Event::End => {
                for c in self.conns.values() {
                    c.reader.abort();
                }
                self.conns.clear();
                self.players.clear();
                self.state = State::Over;
                self.publish();
            }
        }
    }

    fn send(&self, pid: u8, p: Vec<u8>) {
        if let Some(pl) = self.players.iter().find(|p| p.pid == pid) {
            if let Some(c) = self.conns.get(&pl.conn) {
                let _ = c.tx.send(p);
            }
        }
    }

    fn send_all(&self, p: &[u8]) {
        for pl in &self.players {
            if let Some(c) = self.conns.get(&pl.conn) {
                let _ = c.tx.send(p.to_vec());
            }
        }
    }

    fn player(&mut self, conn: u32) -> Option<&mut Player> {
        self.players.iter_mut().find(|p| p.conn == conn)
    }

    fn publish(&self) {
        let slots = self.slots.slots.iter().filter(|s| s.computer == 0 && s.status != packet::SLOT_CLOSED).count();
        self.status.send_replace(Status {
            state: self.state,
            players: self.players.iter().map(|p| p.name.clone()).collect(),
            slots,
            taken: self.players.len(),
            desyncs: self.desyncs,
        });
    }

    fn packet(&mut self, conn: u32, p: &[u8]) {
        let mut r = In::new(p);
        match p[1] {
            packet::REQJOIN => self.join(conn, &mut r),
            packet::LEAVEGAME => {
                let reason = r.u32().unwrap_or(packet::LEFT_DISCONNECT);
                if let Some(c) = self.conns.get(&conn) {
                    let _ = c.tx.send(packet::leavers());
                }
                self.drop_conn(conn, reason);
            }
            packet::MAPSIZE => {
                let (_, flag, size) = (r.u32(), r.u8(), r.u32());
                if let (Some(flag), Some(size)) = (flag, size) {
                    self.mapsize(conn, flag, size);
                }
            }
            packet::CHAT_TO_HOST => self.chat(conn, &mut r),
            packet::GAMELOADED_SELF if self.state == State::Loading => {
                let Some(pl) = self.player(conn) else { return };
                if pl.loaded {
                    return;
                }
                pl.loaded = true;
                let pid = pl.pid;
                self.send_all(&packet::gameloaded_others(pid));
                if self.players.iter().all(|p| p.loaded) {
                    self.state = State::Playing;
                    self.publish();
                }
            }
            packet::OUTGOING_ACTION if self.state == State::Playing => {
                let _crc = r.u32();
                let data = r.rest().to_vec();
                if let Some(pid) = self.player(conn).map(|p| p.pid) {
                    self.actions.push((pid, data));
                }
            }
            packet::OUTGOING_KEEPALIVE if self.state == State::Playing => {
                let _ = r.u8();
                let sum = r.u32().unwrap_or(0);
                if let Some(pl) = self.player(conn) {
                    pl.done += 1;
                    pl.checksums.push_back(sum);
                }
                self.check_sync();
            }
            packet::PONG_TO_HOST | packet::MAPPARTOK => {}
            _ => {}
        }
    }

    fn free_pid(&mut self) -> Option<u8> {
        let used = |pid: u8, s: &Host| s.virtual_host == Some(pid) || s.players.iter().any(|p| p.pid == pid);
        if let Some(pid) = (1..=12).find(|&pid| !used(pid, self)) {
            return Some(pid);
        }
        // Full: the host's player leaves the lobby to the players.
        let vh = self.virtual_host.take()?;
        self.send_all(&packet::playerleft(vh, packet::LEFT_LOBBY));
        Some(vh)
    }

    fn join(&mut self, conn: u32, r: &mut In) {
        let Some(c) = self.conns.get(&conn) else { return };
        if c.pid.is_some() {
            return;
        }
        let tx = c.tx.clone();
        let (counter, _key, _, _port, _peer) = (r.u32(), r.u32(), r.u8(), r.u16(), r.u32());
        let name = r.str().map(|n| String::from_utf8_lossy(n).into_owned()).unwrap_or_default();
        let reject = |why| {
            let _ = tx.send(packet::rejectjoin(why));
        };
        if self.state != State::Lobby {
            return reject(packet::REJECT_STARTED);
        }
        if counter != Some(self.settings.host_counter) || name.is_empty() || name.len() > 15 || self.players.iter().any(|p| p.name.eq_ignore_ascii_case(&name)) {
            return reject(packet::REJECT_FULL);
        }
        let open = |i: usize| self.slots.slots[i].status == packet::SLOT_OPEN && self.slots.slots[i].computer == 0;
        let mine = self.places.iter().position(|n| n.as_deref().is_some_and(|n| n.eq_ignore_ascii_case(&name)));
        let slot = match mine {
            Some(i) => Some(i).filter(|&i| open(i)),
            None => (0..self.slots.slots.len()).find(|&i| open(i) && self.places.get(i).is_none_or(Option::is_none)),
        };
        let Some(slot) = slot else {
            return reject(packet::REJECT_FULL);
        };
        let Some(pid) = self.free_pid() else { return reject(packet::REJECT_FULL) };
        let s = &mut self.slots.slots[slot];
        s.pid = pid;
        s.status = packet::SLOT_OCCUPIED;
        s.download = 255;
        self.conns.get_mut(&conn).unwrap().pid = Some(pid);
        let _ = tx.send(packet::slotinfojoin(&self.slots, pid));
        if let Some(vh) = self.virtual_host {
            let _ = tx.send(packet::playerinfo(vh, &self.settings.host_name));
        }
        for p in &self.players {
            let _ = tx.send(packet::playerinfo(p.pid, &p.name));
        }
        self.send_all(&packet::playerinfo(pid, &name));
        self.players.push(Player {
            pid,
            conn,
            name,
            has: 0,
            sent: 0,
            downloading: false,
            loaded: false,
            done: 0,
            checksums: VecDeque::new(),
            lagging: false,
        });
        let m = &self.map;
        let _ = tx.send(packet::mapcheck(&m.path, m.bytes.len() as u32, m.crc, m.xoro, &m.sha1));
        self.send_all(&packet::slotinfo(&self.slots));
        self.empty_since = None;
        self.publish();
    }

    fn mapsize(&mut self, conn: u32, flag: u8, size: u32) {
        let total = self.map.bytes.len() as u32;
        let state = self.state;
        let Some(pl) = self.player(conn) else { return };
        pl.has = size.min(total);
        let pid = pl.pid;
        let percent = if flag == 1 && size == total {
            100
        } else if state == State::Lobby {
            if !pl.downloading {
                pl.downloading = true;
                pl.sent = pl.has;
                let from = self.virtual_host.unwrap_or(pid);
                self.send(pid, packet::startdownload(from));
            }
            (size as u64 * 100 / total.max(1) as u64) as u8
        } else {
            return;
        };
        if let Some(s) = self.slots.slots.iter_mut().find(|s| s.pid == pid) {
            if s.download != percent {
                s.download = percent;
                self.slots_dirty = true;
                if percent == 100 {
                    self.send_all(&packet::slotinfo(&self.slots));
                    self.slots_dirty = false;
                }
            }
        }
    }

    /// The map's parts sent to who's getting it, a window ahead of what
    /// each has.
    fn downloads(&mut self) {
        let total = self.map.bytes.len() as u32;
        let from = self.virtual_host.unwrap_or(1);
        let mut out = Vec::new();
        for pl in self.players.iter_mut().filter(|p| p.downloading && p.sent < total) {
            while pl.sent < total && pl.sent < pl.has + DOWNLOAD_AHEAD {
                let end = (pl.sent as usize + packet::MAP_PART).min(total as usize);
                out.push((pl.pid, packet::mappart(pl.pid, from, pl.sent, &self.map.bytes[pl.sent as usize..end])));
                pl.sent = end as u32;
            }
        }
        for (pid, p) in out {
            self.send(pid, p);
        }
    }

    fn chat(&mut self, conn: u32, r: &mut In) {
        let Some(pid) = self.player(conn).map(|p| p.pid) else { return };
        let Some(n) = r.u8() else { return };
        let to: Vec<u8> = (0..n).filter_map(|_| r.u8()).collect();
        let _from = r.u8();
        let Some(flag) = r.u8() else { return };
        match flag {
            0x10 | 0x20 => {
                let scope = if flag == 0x20 { r.u32() } else { None };
                let text = r.str().map(|t| String::from_utf8_lossy(t).into_owned()).unwrap_or_default();
                if flag == 0x10 && text.trim().eq_ignore_ascii_case("!start") && self.conns.get(&conn).is_some_and(|c| c.owner) {
                    self.start();
                }
                let to: Vec<u8> = to.into_iter().filter(|t| self.players.iter().any(|p| p.pid == *t)).collect();
                let p = packet::chat(&to, pid, &text, scope);
                for t in to {
                    self.send(t, p.clone());
                }
            }
            0x11..=0x14 if self.state == State::Lobby => {
                let Some(v) = r.u8() else { return };
                self.slot_change(pid, flag, v);
            }
            _ => {}
        }
    }

    /// A player's team, colour, race or handicap, as the lobby allows.
    fn slot_change(&mut self, pid: u8, what: u8, v: u8) {
        let Some(i) = self.slots.slots.iter().position(|s| s.pid == pid) else { return };
        let melee = self.slots.layout == 0;
        match what {
            0x11 if v < 12 => {
                if melee {
                    self.slots.slots[i].team = v;
                } else if self.slots.layout != 3 {
                    // Custom forces: the player moves to an open slot of
                    // that force.
                    let Some(j) = self.slots.slots.iter().position(|s| s.team == v && s.status == packet::SLOT_OPEN && s.computer == 0) else { return };
                    let (a, b) = (self.slots.slots[i], self.slots.slots[j]);
                    let s = &mut self.slots.slots;
                    s[j] = packet::Slot { team: b.team, color: b.color, ..a };
                    s[i] = packet::Slot { team: a.team, color: a.color, ..b };
                } else {
                    return;
                }
            }
            0x12 if v < 12 && melee => {
                if self.slots.slots.iter().any(|s| s.color == v && s.status == packet::SLOT_OCCUPIED) {
                    return;
                }
                self.slots.slots[i].color = v;
            }
            0x13 => {
                let s = &mut self.slots.slots[i];
                let ok = [packet::RACE_HUMAN, packet::RACE_ORC, packet::RACE_NIGHTELF, packet::RACE_UNDEAD, packet::RACE_RANDOM].contains(&v);
                if s.race & packet::RACE_SELECTABLE == 0 || !ok {
                    return;
                }
                s.race = v | packet::RACE_SELECTABLE;
            }
            0x14 if [50, 60, 70, 80, 90, 100].contains(&v) => self.slots.slots[i].handicap = v,
            _ => return,
        }
        self.send_all(&packet::slotinfo(&self.slots));
    }

    fn start(&mut self) {
        if self.state != State::Lobby || self.players.is_empty() {
            return;
        }
        if let Some(s) = self.slots.slots.iter().find(|s| s.status == packet::SLOT_OCCUPIED && s.computer == 0 && s.download != 100) {
            let pid = s.pid;
            let name = self.players.iter().find(|p| p.pid == pid).map(|p| p.name.clone()).unwrap_or_default();
            self.say_all(&format!("{name} hasn't got the map yet"));
            return;
        }
        if let Some(vh) = self.virtual_host.take() {
            self.send_all(&packet::playerleft(vh, packet::LEFT_LOBBY));
        }
        self.send_all(&packet::Out::new(packet::COUNTDOWN_START).done());
        self.state = State::Countdown;
        self.countdown = Some(Instant::now());
        self.publish();
    }

    /// The host's word to everyone in the lobby.
    fn say_all(&self, text: &str) {
        let Some(from) = self.virtual_host.or(self.players.first().map(|p| p.pid)) else { return };
        let to: Vec<u8> = self.players.iter().map(|p| p.pid).collect();
        self.send_all(&packet::chat(&to, from, text, None));
    }

    fn drop_conn(&mut self, conn: u32, reason: u32) {
        let Some(c) = self.conns.remove(&conn) else { return };
        c.reader.abort();
        let Some(pid) = c.pid else { return };
        self.players.retain(|p| p.pid != pid);
        if self.state == State::Lobby {
            if let Some(s) = self.slots.slots.iter_mut().find(|s| s.pid == pid) {
                *s = packet::Slot { pid: 0, download: 255, status: packet::SLOT_OPEN, handicap: 100, ..*s };
            }
            self.send_all(&packet::playerleft(pid, packet::LEFT_LOBBY));
            self.send_all(&packet::slotinfo(&self.slots));
        } else {
            self.send_all(&packet::playerleft(pid, reason));
        }
        if self.players.is_empty() {
            if self.state == State::Lobby {
                self.empty_since = Some(Instant::now());
            } else {
                self.state = State::Over;
            }
        }
        self.publish();
    }

    fn tick(&mut self) {
        let now = Instant::now();
        // Who connected and never joined.
        let stale: Vec<u32> = self.conns.iter().filter(|(_, c)| c.pid.is_none() && now - c.came > Duration::from_secs(20)).map(|(&id, _)| id).collect();
        for id in stale {
            self.drop_conn(id, packet::LEFT_DISCONNECT);
        }
        if now - self.last_ping >= Duration::from_secs(5) {
            self.last_ping = now;
            self.send_all(&packet::ping((now - self.started).as_millis() as u32));
        }
        match self.state {
            State::Lobby => {
                if self.empty_since.is_some_and(|t| now - t > self.settings.idle) {
                    self.state = State::Over;
                    return;
                }
                self.downloads();
                if self.slots_dirty {
                    self.slots_dirty = false;
                    self.send_all(&packet::slotinfo(&self.slots));
                }
            }
            State::Countdown => {
                if self.countdown.is_some_and(|t| now - t >= self.settings.countdown) {
                    self.send_all(&packet::Out::new(packet::COUNTDOWN_END).done());
                    self.state = State::Loading;
                    self.publish();
                }
            }
            State::Loading => {}
            State::Playing => self.turn(now),
            State::Over => {}
        }
    }

    /// A turn: the actions sent, unless the game waits for players
    /// behind.
    fn turn(&mut self, now: Instant) {
        let turns = self.turns;
        let behind: Vec<u8> = self.players.iter().filter(|p| turns.saturating_sub(p.done) > SYNC_LIMIT).map(|p| p.pid).collect();
        match self.lag {
            None if !behind.is_empty() => {
                for p in self.players.iter_mut().filter(|p| behind.contains(&p.pid)) {
                    p.lagging = true;
                }
                let lag: Vec<(u8, u32)> = behind.iter().map(|&p| (p, 0)).collect();
                self.send_all(&packet::start_lag(&lag));
                self.lag = Some(now);
                return;
            }
            Some(since) => {
                let ms = (now - since).as_millis() as u32;
                let caught: Vec<u8> = self.players.iter().filter(|p| p.lagging && turns.saturating_sub(p.done) < SYNC_LIMIT / 2).map(|p| p.pid).collect();
                for pid in caught {
                    if let Some(p) = self.players.iter_mut().find(|p| p.pid == pid) {
                        p.lagging = false;
                    }
                    self.send_all(&packet::stop_lag(pid, ms));
                }
                if now - since > LAG_MAX {
                    let gone: Vec<u32> = self.players.iter().filter(|p| p.lagging).map(|p| p.conn).collect();
                    for c in gone {
                        self.drop_conn(c, packet::LEFT_DISCONNECT);
                    }
                }
                if self.players.iter().any(|p| p.lagging) {
                    return;
                }
                self.lag = None;
            }
            None => {}
        }
        let actions = std::mem::take(&mut self.actions);
        for p in packet::incoming_actions(self.settings.latency.as_millis() as u16, &actions) {
            self.send_all(&p);
        }
        self.turns += 1;
    }

    /// Each turn's checksums, once every player has sent theirs: one
    /// differing is a desync (said in the chat; the game goes on).
    fn check_sync(&mut self) {
        while !self.players.is_empty() && self.players.iter().all(|p| !p.checksums.is_empty()) {
            let sums: Vec<u32> = self.players.iter_mut().map(|p| p.checksums.pop_front().unwrap()).collect();
            if sums.iter().any(|&s| s != sums[0]) {
                self.desyncs += 1;
                self.publish();
                let to: Vec<u8> = self.players.iter().map(|p| p.pid).collect();
                if let Some(&from) = to.first() {
                    self.send_all(&packet::chat(&to, from, "Desync: the players' games differ", Some(0)));
                }
            }
        }
    }
}
