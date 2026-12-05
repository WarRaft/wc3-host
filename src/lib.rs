//! A host bot for Warcraft III 1.26a. A game is hosted as the game's own
//! host would (the lobby, the map sent, the turns), over any byte stream:
//! the site gives it WebSockets' bytes, a test a TCP socket.

pub mod game;
pub mod lobby;
pub mod map;
pub mod packet;

pub use game::{Game, Settings, State, Status};
pub use lobby::{Change, Kind, Lobby};
pub use map::{Info, Map, Scripts};
