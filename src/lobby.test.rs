use super::*;
use crate::packet::{RACE_HUMAN, RACE_ORC, RACE_RANDOM, RACE_SELECTABLE, SLOT_CLOSED, SLOT_OPEN};

fn slot(team: u8, color: u8, race: u8) -> Slot {
    Slot { pid: 0, download: 255, status: SLOT_OPEN, computer: 0, team, color, race, ai: 1, handicap: 100 }
}

fn melee() -> Lobby {
    let slots = (0..4).map(|i| slot(i, i, RACE_RANDOM | RACE_SELECTABLE)).collect();
    Lobby::new(&Slots { slots, seed: 0, layout: 0, players: 4 }, &[])
}

fn forces(layout: u8) -> Lobby {
    let race = if layout == 3 { RACE_HUMAN } else { RACE_HUMAN | RACE_SELECTABLE };
    let slots = vec![slot(0, 0, race), slot(0, 1, race), slot(1, 2, race), slot(1, 3, race)];
    Lobby::new(&Slots { slots, seed: 0, layout, players: 4 }, &["West".into(), "East".into()])
}

#[test]
fn entering_and_leaving() {
    let mut l = melee();
    assert_eq!(l.enter("a"), Some(0));
    assert_eq!(l.enter("b"), Some(1));
    assert_eq!(l.enter("a"), Some(0));
    l.set_kind(2, Kind::Closed).unwrap();
    l.set_kind(3, Kind::Computer(2)).unwrap();
    assert_eq!(l.room(), 0);
    assert_eq!(l.enter("c"), None);
    l.leave("a");
    assert_eq!(l.enter("c"), Some(0));
    assert_eq!(l.set_kind(0, Kind::Closed), Err("a player is in that slot"));
}

#[test]
fn melee_choices() {
    let mut l = melee();
    l.enter("a");
    l.enter("b");
    l.change(0, Change::Team(1)).unwrap();
    assert_eq!(l.slots.slots[0].team, 1);
    assert_eq!(l.change(0, Change::Color(1)), Err("that colour is taken"));
    l.change(0, Change::Color(5)).unwrap();
    l.change(0, Change::Race(RACE_ORC)).unwrap();
    assert_eq!(l.slots.slots[0].race, RACE_ORC | RACE_SELECTABLE);
    assert!(l.change(0, Change::Handicap(55)).is_err());
    l.change(0, Change::Handicap(70)).unwrap();
    // A slot taken: race and handicap go along, the slot's colour stays.
    l.take("a", 3).unwrap();
    assert_eq!(l.slot_of("a"), Some(3));
    let s = l.slots.slots[3];
    assert_eq!((s.race, s.handicap, s.color), (RACE_ORC | RACE_SELECTABLE, 70, 3));
    assert_eq!(l.take("b", 3), Err("that slot isn't free"));
    assert_eq!(l.change(2, Change::Team(0)), Err("nobody in that slot"));
}

#[test]
fn custom_forces_move_between_forces() {
    let mut l = forces(1);
    l.enter("a");
    assert_eq!(l.change(0, Change::Color(3)), Err("the map fixes the colours"));
    l.change(0, Change::Team(1)).unwrap();
    assert_eq!(l.slot_of("a"), Some(2));
    assert_eq!((l.slots.slots[2].team, l.slots.slots[2].color), (1, 2));
    l.set_kind(3, Kind::Closed).unwrap();
    l.enter("b");
    l.change(l.slot_of("b").unwrap(), Change::Team(1)).unwrap_err();
    assert_eq!(l.slots.slots[3].status, SLOT_CLOSED);
}

#[test]
fn fixed_settings() {
    let mut l = forces(3);
    l.enter("a");
    assert!(l.change(0, Change::Team(1)).is_err());
    assert!(l.change(0, Change::Race(RACE_ORC)).is_err());
    l.change(0, Change::Handicap(50)).unwrap();
    l.take("a", 3).unwrap();
    assert_eq!(l.slot_of("a"), Some(3));
}

#[test]
fn melee_colours_never_twice() {
    let mut l = melee();
    l.enter("a");
    l.change(0, Change::Color(3)).unwrap();
    l.take("a", 2).unwrap();
    // Slot 0 kept colour 3; slot 2 (colour 2) is a's now.
    l.set_kind(1, Kind::Computer(1)).unwrap();
    l.change(1, Change::Color(3)).unwrap();
    assert_eq!(l.enter("b"), Some(0));
    let colors: Vec<u8> = [0, 1, 2].iter().map(|&i| l.slots.slots[i].color).collect();
    let mut seen = colors.clone();
    seen.sort();
    seen.dedup();
    assert_eq!(seen.len(), 3, "{colors:?}");
}
