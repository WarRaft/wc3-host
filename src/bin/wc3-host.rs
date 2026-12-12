//! A game hosted on this machine's network, to try the bot with the game
//! itself: `wc3-host <map> <folder with common.j, blizzard.j> [name]`.
//! The game is announced to this machine's UDP 6112 (Local Area Network's list) and
//! joined at TCP 6113. Anyone in it starts it (`!start`); with
//! `WC3HOST_AUTOSTART=<n>` it starts once n players are in it with the map
//! (games that joined with no menu: `wc3-run`'s `WC3RUN_JOIN`).
//! `WC3HOST_UDP_PORTS=6112,6114`: announced to these ports (a second game
//! on this machine, its `WC3RUN_UDP_PORT=6114`).

use std::sync::Arc;
use std::time::Duration;
use wc3_host::{Game, Map, Scripts, Settings};

#[tokio::main]
async fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.len() < 3 {
        eprintln!("wc3-host <map> <scripts folder> [game name]");
        std::process::exit(2);
    }
    let file = std::path::Path::new(&args[1]);
    let scripts = Scripts::from_folder(std::path::Path::new(&args[2])).expect("common.j and blizzard.j");
    let path = format!("Maps\\Download\\{}", file.file_name().unwrap().to_string_lossy());
    let map = Map::load(file, &path, &scripts).unwrap_or_else(|e| {
        eprintln!("{e}");
        std::process::exit(1)
    });
    println!("{} ({} bytes, xoro {:08x}, {} slots, layout {})", map.path, map.bytes.len(), map.xoro, map.slots.slots.len(), map.slots.layout);
    let name = args.get(3).cloned().unwrap_or_else(|| "WarRaft test".into());
    let game = Game::host(Arc::new(map), Settings::new(&name));
    let port = 6113;
    let listener = tokio::net::TcpListener::bind(("0.0.0.0", port)).await.expect("TCP 6113");
    let udp = std::net::UdpSocket::bind("0.0.0.0:0").unwrap();
    let g = game.clone();
    let autostart = std::env::var("WC3HOST_AUTOSTART").ok().and_then(|v| v.parse::<usize>().ok()).filter(|&n| n > 0);
    let ports: Vec<u16> = std::env::var("WC3HOST_UDP_PORTS").map(|v| v.split(',').filter_map(|p| p.trim().parse().ok()).collect()).unwrap_or(vec![6112]);
    tokio::spawn(async move {
        loop {
            let p = g.gameinfo(port);
            for &to in &ports {
                let _ = udp.send_to(&p, ("127.0.0.1", to));
            }
            let st = g.status();
            println!("{st:?}");
            if autostart.is_some_and(|n| st.players.len() >= n) {
                g.start();
            }
            tokio::time::sleep(Duration::from_secs(3)).await;
        }
    });
    let g = game.clone();
    tokio::spawn(async move {
        loop {
            let Ok((s, a)) = listener.accept().await else { break };
            println!("connected: {a}");
            s.set_nodelay(true).ok();
            g.connect(s, true);
        }
    });
    game.over().await;
    println!("over");
}
