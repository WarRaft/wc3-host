# wc3-host

A host bot for Warcraft III 1.26a: a game hosted the way the game's own
host would do it, in the game's protocol (W3GS), over any byte stream.
The WarRaft site ([website-rs](https://github.com/WarRaft/website-rs))
builds it into its one binary and gives it its WebSockets' bytes
([wc3-launcher](https://github.com/WarRaft/wc3-launcher) carries the
game's TCP to them); a test gives it a TCP socket.

`Game::end` ends a game (a lobby elsewhere given up).

## What it does

- **The map** (`map.rs`): its bytes, the file's CRC-32, and what the game
  checks a map by: the xoro checksum and SHA-1 of the game's
  `Scripts\common.j` and `Scripts\blizzard.j` (the map's own if it has
  them), 0x03F1379E, then `war3map.j` and the map's data files. The
  game's two scripts are given to the host (`Scripts::from_folder`): they
  are Blizzard's, never in this repository. The lobby's slots come from
  `war3map.w3i`: a human player's slot open, a computer's taken by a
  computer, the rest closed; a slot's team its force (a melee map's each
  its own); races fixed only with fixed player settings.
- **The lobby** (`game.rs`): a join answered with the slots and the
  players (the host's own player, `WarRaft`, among them till the game
  starts: it sends the map and speaks), the map checked; who hasn't got it
  gets it (MAPPART, 64 parts ahead of what they say they have), the slot
  showing how much. Team, colour, race and handicap changed as the map
  allows; the chat passed on. The owner (a connection marked so) starts
  it: `!start` in the chat or `Game::start`; not before everyone has the
  map.
- **A lobby kept elsewhere** (`lobby.rs`, `Lobby`): the slots, a
  player's name in each and what each chose, changed as the game's lobby
  allows by the map's layout (melee: team, a colour no other slot has,
  race, handicap; custom forces: the team by moving to an open slot of
  that force, the race if the map lets it be chosen, handicap; fixed
  player settings: the slot and handicap only); a slot without a player
  made open, closed or a computer (easy, normal, insane). The site keeps
  one for each game; `Game::arrange` gives it to the game before anyone
  joins, and a player joining takes the slot of their name (any case),
  else the first open one nobody's name is in.
- `map::info`: what a list of maps shows of a map (its w3i's name,
  author, description, players, layout and forces), quick: no checksums.
- **The game**: a 5 s countdown (`Settings::countdown`; none when the lobby and its countdown were elsewhere, the launcher's), the loading (each player's end told to
  all), then a turn each 100 ms with the actions sent in it (split as the
  game splits them past 1452 bytes). A player more than 50 turns behind
  stops the game (the game's lag screen) till they're within 25, dropped
  after a minute. Each turn's checksums compared: a desync is said in the
  chat. Players leaving are told to the rest; the game is over when the
  last leaves. A lobby nobody is in ends after 10 minutes.
- **No addresses**: players are never told each other's; everything goes
  through the host.
- `Game::gameinfo(port)`: the game's LAN announcement (GAMEINFO), which a
  game's UDP 6112 takes as a game on the network to join at the sender's
  address and that port.

## Trying it

`cargo run --release --bin wc3-host -- <map> <folder with common.j and
blizzard.j> [name]`: the game announced to this machine's UDP 6112 and
joined at TCP 6113 (whoever is in it may start it). Tested with the game
in [wc3-run](https://github.com/WarRaft/wc3-run): the game listed in Local
Area Network (its map, creator and speed shown), joined, the map
downloaded to `Maps\Download` (the same bytes), started by `!start`,
loaded and played.

`cargo test`: the packets (the stat string's encoding, cutting a stream
into packets, a turn's actions split).
