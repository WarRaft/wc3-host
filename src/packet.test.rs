use super::*;

#[test]
fn stat_round_trip() {
    let data: Vec<u8> = (0..=255u8).chain([0, 0, 1, 2]).collect();
    let e = encode_stat(&data);
    assert!(!e.contains(&0));
    assert_eq!(decode_stat(&e), data);
}

#[test]
fn frames_cut() {
    let a = ping(7);
    let b = leavers();
    let mut f = Frames::default();
    let all: Vec<u8> = a.iter().chain(&b).copied().collect();
    f.push(&all[..5]);
    assert_eq!(f.next(), Ok(None));
    f.push(&all[5..]);
    assert_eq!(f.next(), Ok(Some(a)));
    assert_eq!(f.next(), Ok(Some(b)));
    assert_eq!(f.next(), Ok(None));
    f.push(&[1, 2, 3, 4]);
    assert_eq!(f.next(), Err(()));
}

#[test]
fn actions_split() {
    // None: the interval only.
    assert_eq!(incoming_actions(100, &[]), vec![vec![0xF7, 0x0C, 6, 0, 100, 0]]);
    let big: Vec<(u8, Vec<u8>)> = (1..=3).map(|p| (p, vec![p; 1000])).collect();
    let out = incoming_actions(100, &big);
    assert_eq!(out.len(), 3);
    assert_eq!(out[0][1], INCOMING_ACTION2);
    assert_eq!(out[1][1], INCOMING_ACTION2);
    assert_eq!(out[2][1], INCOMING_ACTION);
    for p in &out {
        assert!(p.len() <= ACTIONS_MAX + 8);
        assert_eq!(u16::from_le_bytes([p[2], p[3]]) as usize, p.len());
    }
    // The checksum: CRC-32's low half of the actions.
    let sub = &out[2][8..];
    assert_eq!(u16::from_le_bytes([out[2][6], out[2][7]]), crc32fast::hash(sub) as u16);
}

#[test]
fn reads() {
    let p = Out::new(CHAT_TO_HOST).u8(1).u8(2).str("hi").u32(9).done();
    let mut r = In::new(&p);
    assert_eq!(r.u8(), Some(1));
    assert_eq!(r.u8(), Some(2));
    assert_eq!(r.str(), Some(&b"hi"[..]));
    assert_eq!(r.u32(), Some(9));
    assert_eq!(r.u8(), None);
}

#[test]
fn names() {
    assert_eq!(crate::Settings::new("|cff99ccffПоследние Стражи (Claude)").name.len() <= 31, true);
    assert_eq!(crate::map::plain("|cff99ccffПоследние|r Стражи"), "Последние Стражи");
    assert_eq!(crate::map::plain("a|b"), "a|b");
}
