# wc3-host

A host bot for Warcraft III 1.26a: hosts a game as the game's own host
would, in the game's protocol (W3GS), over any byte stream. website-rs
builds it into its one binary and feeds it WebSocket bytes (wc3-launcher
carries the game's TCP to them); tests give it a TCP socket.

## At a glance

- **Code:** `src/map.rs` (map bytes, checksums, slots from `war3map.w3i`,
  `map::info`), `src/game.rs` (lobby and game: join, map download,
  countdown, turns, `Game::start`/`end`/`arrange`/`gameinfo`),
  `src/lobby.rs` (`Lobby`: a lobby kept elsewhere), `src/packet.rs`,
  `src/bin/` (the CLI).
- **Build / test:** `cargo test` (stat string encoding, cutting a stream
  into packets, splitting a turn's actions).
- **Try:** `cargo run --release --bin wc3-host -- <map> <folder with
  common.j and blizzard.j> [name]`: announced to this machine's UDP 6112,
  joined at TCP 6113 (anyone in it may start). Tested with the game in
  wc3-run: listed in LAN, joined, map downloaded to `Maps\Download`,
  started by `!start`, loaded, played.

## Rules

- **No addresses:** players are never told each other's; everything goes
  through the host.
- **Blizzard's scripts are never in this repository:** the host is given
  `Scripts\common.j` and `Scripts\blizzard.j` (`Scripts::from_folder`).
- **The site keeps the lobby** (one `Lobby` per game); `Game::arrange`
  hands it to the game before anyone joins; a joining player takes the
  slot with their name (any case), else the first open slot nobody's name
  is in.

## Reference

- **Map check:** the file's CRC-32; the xoro checksum and SHA-1 of the
  game's `common.j` and `blizzard.j` (the map's own if it has them),
  0x03F1379E, then `war3map.j` and the map's data files.
- **Slots from w3i:** a human player's slot open, a computer's taken by a
  computer, the rest closed; a slot's team its force (melee: each its
  own); races fixed only with fixed player settings.
- **Lobby:** joins answered with slots and players (the host's own player
  `WarRaft` among them until start: it sends the map and speaks). Missing
  map sent (MAPPART, 64 parts ahead of what they report), the slot showing
  progress. Team, colour, race, handicap changed as the map allows; chat
  passed on. The owner (a connection marked so) starts with `!start` or
  `Game::start`, not before everyone has the map.
- **`Lobby` (kept elsewhere):** slots, names, choices, changed by the map's
  layout — melee: team, a colour no other slot has, race, handicap;
  custom forces: team by moving to an open slot of that force, race if
  choosable, handicap; fixed player settings: slot and handicap only. An
  empty slot made open, closed or a computer (easy, normal, insane).
- **Game:** a 5 s countdown (`Settings::countdown`; none when the lobby
  and countdown were elsewhere, the launcher's); loading (each player's
  end told to all); a turn every 100 ms with its actions (split past 1452
  bytes as the game splits). A player 50 turns behind stops the game (lag
  screen) until within 25, dropped after a minute. Checksums compared each
  turn, a desync said in chat. Leavers told; over when the last leaves. An
  empty lobby ends after 10 minutes.
- **`map::info`:** what a map list shows (w3i name, author, description,
  players, layout, forces), quick: no checksums.
- **`Game::gameinfo(port)`:** the LAN announcement (GAMEINFO); a game's
  UDP 6112 takes it as a game to join at the sender's address and port.
