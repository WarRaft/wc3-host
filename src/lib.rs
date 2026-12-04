//! A host bot for Warcraft III 1.26a. A game is hosted as the game's own
//! host would (the lobby, the map sent, the turns), over any byte stream:
//! the site gives it WebSockets' bytes, a test a TCP socket.

pub mod game;
pub mod map;
pub mod packet;

pub use game::{Game, Settings, State, Status};
pub use map::{Map, Scripts};
