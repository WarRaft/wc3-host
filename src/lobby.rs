//! A game's lobby kept apart from the game: the site's and the launchers'
//! (the game's own lobby screen is never shown). The map's slots, the
//! player in each (their name in the game), what each chose, changed as
//! the game's own lobby allows; given to the game ([`crate::Game::arrange`])
//! as it starts, each player then joining into the slot of their name.
//!
//! What may change by the map's layout (its w3i's flags, as the game's
//! lobby does it):
//! - **melee** (layout 0): a player's team (any of the map's), colour (one
//!   no other slot has), race, handicap; any open slot taken;
//! - **custom forces** (1): the team by moving to an open slot of that
//!   force (the slot's colour going with it), race if the map lets it be
//!   chosen, handicap;
//! - **fixed player settings** (3): the slot taken and the handicap only.
//!
//! The owner of the lobby (the site's check, not this one's) makes a slot
//! without a player open, closed or a computer's (easy, normal, insane),
//! and chooses for a computer what a player chooses for themselves.

use crate::packet::{self, Slot, Slots};

#[derive(Clone, Debug)]
pub struct Lobby {
    pub slots: Slots,
    /// Each slot's player (their name in the game): none for a slot
    /// without one. A player's slot is open in `slots` till they join.
    pub names: Vec<Option<String>>,
    /// The map's forces' names (custom forces; none for melee).
    pub forces: Vec<String>,
}

/// What a slot's player (or a computer's, the owner's choice) changes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Change {
    Team(u8),
    Color(u8),
    Race(u8),
    Handicap(u8),
}

/// A slot without a player as the owner makes it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Kind {
    Open,
    Closed,
    /// A computer of a level: 0 easy, 1 normal, 2 insane.
    Computer(u8),
}

/// The races a player chooses from.
pub const RACES: [u8; 5] = [packet::RACE_HUMAN, packet::RACE_ORC, packet::RACE_UNDEAD, packet::RACE_NIGHTELF, packet::RACE_RANDOM];
/// The handicaps.
pub const HANDICAPS: [u8; 6] = [100, 90, 80, 70, 60, 50];

impl Lobby {
    /// The lobby of a map's slots (and its forces' names), nobody in it.
    pub fn new(slots: &Slots, forces: &[String]) -> Lobby {
        Lobby { slots: slots.clone(), names: vec![None; slots.slots.len()], forces: forces.to_vec() }
    }

    pub fn melee(&self) -> bool {
        self.slots.layout == 0
    }

    /// Whether a slot's race may be chosen.
    pub fn race_chosen(&self, slot: usize) -> bool {
        self.slots.slots.get(slot).is_some_and(|s| s.race & packet::RACE_SELECTABLE != 0)
    }

    pub fn slot_of(&self, name: &str) -> Option<usize> {
        self.names.iter().position(|n| n.as_deref() == Some(name))
    }

    /// A slot a player may take: open, nobody's, not a computer's.
    fn free(&self, i: usize) -> bool {
        let s = &self.slots.slots[i];
        s.status == packet::SLOT_OPEN && s.computer == 0 && self.names[i].is_none()
    }

    /// The slots players may still take.
    pub fn room(&self) -> usize {
        (0..self.slots.slots.len()).filter(|&i| self.free(i)).count()
    }

    /// `name` in the lobby: the first slot free (theirs if they're in), none if full.
    pub fn enter(&mut self, name: &str) -> Option<usize> {
        if let Some(i) = self.slot_of(name) {
            return Some(i);
        }
        let i = (0..self.slots.slots.len()).find(|&i| self.free(i))?;
        self.names[i] = Some(name.to_string());
        self.own_color(i);
        Some(i)
    }

    pub fn leave(&mut self, name: &str) {
        if let Some(i) = self.slot_of(name) {
            self.names[i] = None;
        }
    }

    /// `name` into the free slot `to`: their race and handicap go with
    /// them (as the slot allows), the slot's team and colour stay.
    pub fn take(&mut self, name: &str, to: usize) -> Result<(), &'static str> {
        if to >= self.slots.slots.len() || !self.free(to) {
            return Err("that slot isn't free");
        }
        let Some(from) = self.slot_of(name) else { return Err("not in the lobby") };
        self.move_slot(from, to);
        Ok(())
    }

    /// Slot `from`'s occupant (a player, a computer) moved to free slot `to`.
    fn move_slot(&mut self, from: usize, to: usize) {
        let (a, b) = (self.slots.slots[from], self.slots.slots[to]);
        let race = if b.race & packet::RACE_SELECTABLE != 0 && a.race & packet::RACE_SELECTABLE != 0 { a.race } else { b.race };
        let s = &mut self.slots.slots;
        s[to] = Slot { team: b.team, color: b.color, race, ..a };
        s[from] = Slot { team: a.team, color: a.color, race: a.race, ..b };
        self.names.swap(from, to);
        self.own_color(to);
    }

    /// Whether a slot is someone's: a player's or a computer's.
    fn taken(&self, i: usize) -> bool {
        self.names[i].is_some() || self.slots.slots[i].computer == 1
    }

    /// Melee: a slot taken given a colour no other taken slot has (a
    /// slot's colour stays with it when its player goes).
    fn own_color(&mut self, i: usize) {
        if !self.melee() {
            return;
        }
        let used = |c: u8, l: &Lobby| (0..l.slots.slots.len()).any(|j| j != i && l.taken(j) && l.slots.slots[j].color == c);
        if used(self.slots.slots[i].color, self) {
            if let Some(c) = (0..12).find(|&c| !used(c, self)) {
                self.slots.slots[i].color = c;
            }
        }
    }

    /// A slot's choice (a player's own, or a computer's).
    pub fn change(&mut self, slot: usize, c: Change) -> Result<(), &'static str> {
        let Some(&s) = self.slots.slots.get(slot) else { return Err("no such slot") };
        if self.names[slot].is_none() && s.computer == 0 {
            return Err("nobody in that slot");
        }
        match c {
            Change::Team(t) if self.melee() => {
                if t as usize >= self.slots.slots.len() {
                    return Err("no such team");
                }
                self.slots.slots[slot].team = t;
            }
            Change::Team(t) if self.slots.layout != 3 => {
                let Some(to) = (0..self.slots.slots.len()).find(|&i| self.slots.slots[i].team == t && self.free(i)) else { return Err("no free slot in that team") };
                self.move_slot(slot, to);
            }
            Change::Team(_) => return Err("the map fixes the teams"),
            Change::Color(c) if self.melee() => {
                if c > 11 {
                    return Err("no such colour");
                }
                let taken = (0..self.slots.slots.len()).any(|i| i != slot && self.slots.slots[i].color == c && self.taken(i));
                if taken {
                    return Err("that colour is taken");
                }
                self.slots.slots[slot].color = c;
            }
            Change::Color(_) => return Err("the map fixes the colours"),
            Change::Race(r) => {
                if !self.race_chosen(slot) || !RACES.contains(&r) {
                    return Err("the map fixes the race");
                }
                self.slots.slots[slot].race = r | packet::RACE_SELECTABLE;
            }
            Change::Handicap(h) => {
                if !HANDICAPS.contains(&h) {
                    return Err("no such handicap");
                }
                self.slots.slots[slot].handicap = h;
            }
        }
        Ok(())
    }

    /// A slot without a player made open, closed or a computer's.
    pub fn set_kind(&mut self, slot: usize, k: Kind) -> Result<(), &'static str> {
        if slot >= self.slots.slots.len() {
            return Err("no such slot");
        }
        if self.names[slot].is_some() {
            return Err("a player is in that slot");
        }
        let s = &mut self.slots.slots[slot];
        match k {
            Kind::Open => *s = Slot { status: packet::SLOT_OPEN, computer: 0, download: 255, ..*s },
            Kind::Closed => *s = Slot { status: packet::SLOT_CLOSED, computer: 0, download: 255, ..*s },
            Kind::Computer(ai) if ai <= 2 => *s = Slot { status: packet::SLOT_OCCUPIED, computer: 1, ai, download: 100, ..*s },
            Kind::Computer(_) => return Err("no such level"),
        }
        self.own_color(slot);
        Ok(())
    }
}

#[cfg(test)]
#[path = "lobby.test.rs"]
mod tests;
