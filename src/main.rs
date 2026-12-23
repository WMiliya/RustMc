mod config;
mod game;
mod input;
mod net;
mod packets;
mod plugins;
mod wire;
mod world;
use anyhow::Result;
use game::Game;
use net::Event;
use rust_raknet::RaknetListener;
use std::{io::BufRead, time::Duration};
use tokio::{
    sync::mpsc,
    task::JoinSet,
    time::{interval, timeout},
};
use wire::*;

#[tokio::main]
async fn main() -> Result<()> {
    let mut game = Game::load()?;
    println!(
        "RustMc {} | Bedrock {VERSION} | protocol {PROTOCOL}",
        env!("CARGO_PKG_VERSION")
    );
    println!(
        "World {} | Plugins: {}",
        game.config.world,
        game.plugins.names()
    );
    if std::env::args().nth(1).as_deref() == Some("--check") {
        println!("Configuration OK");
        return Ok(());
    }
    let mut listener = RaknetListener::bind(&game.config.bind).await?;
    let guid = listener.get_guid();
    let motd = |g: &Game| {
        let c = &g.config;
        format!(
            "MCPE;{};{PROTOCOL};{VERSION};{};{};{guid};{};Creative;1;{};{};",
            c.motd,
            g.count(),
            c.max_players,
            c.world,
            c.bind.port(),
            c.bind.port()
        )
    };
    listener.set_full_motd(motd(&game)).await?;
    listener.listen().await;
    println!(
        "UDP {} | Offline, trusted networks only | type help",
        game.config.bind
    );
    let (tx, mut rx) = mpsc::channel(256);
    let console = tx.clone();
    std::thread::spawn(move || {
        for line in std::io::stdin().lock().lines().map_while(Result::ok) {
            if console.blocking_send(Event::Console(line)).is_err() {
                break;
            }
        }
    });
    let mut sessions = JoinSet::new();
    let mut id = 0;
    let mut tick = interval(Duration::from_millis(50));
    tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    let mut save = interval(Duration::from_secs(game.config.autosave_seconds));
    let ctrl_c = tokio::signal::ctrl_c();
    tokio::pin!(ctrl_c);
    #[cfg(unix)]
    let mut term = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())?;
    let termination = async {
        #[cfg(unix)]
        term.recv().await;
        #[cfg(not(unix))]
        std::future::pending::<()>().await;
    };
    tokio::pin!(termination);
    loop {
        let count = game.count();
        tokio::select! {
            _=&mut ctrl_c=>break,
            _=&mut termination=>break,
            _=tick.tick()=>game.step(),
            _=save.tick()=>if let Err(e)=game.world.save(){eprintln!("Autosave failed: {e:#}");},
            Some(event)=rx.recv()=>if game.event(event){break;},
            Some(result)=sessions.join_next()=>if let Err(e)=result{eprintln!("Session failed: {e}");},
            socket=listener.accept()=>{
                let socket=socket?;
                if sessions.len()>=game.config.max_players+8{let _=socket.close().await;continue;}
                id=(id+1)%1_000_000_000;
                sessions.spawn(net::connection(id,socket,tx.clone()));
            }
        }
        if game.count() != count {
            listener.set_full_motd(motd(&game)).await?;
        }
    }
    game.close();
    drop(rx);
    game.world.save()?;
    let _ = timeout(Duration::from_secs(2), async {
        while sessions.join_next().await.is_some() {}
        listener.close().await
    })
    .await;
    println!("World saved. Stopped.");
    Ok(())
}
