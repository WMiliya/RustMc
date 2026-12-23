use crate::{input, packets as pk, wire::*};
use anyhow::{Context, Result, bail, ensure};
use rust_raknet::{RaknetSocket, Reliability};
use std::time::Duration;
use tokio::{
    sync::mpsc,
    time::{Instant, timeout},
};
use uuid::Uuid;

pub type Outbox = mpsc::Sender<Vec<Packet>>;
pub enum Event {
    Join(u32, String, Uuid, Outbox),
    Packets(u32, Vec<Packet>),
    Leave(u32),
    Console(String),
}
async fn send(socket: &RaknetSocket, packets: &[Packet], negotiated: bool) -> Result<()> {
    let frame = encode(packets, negotiated)?;
    socket.send(&frame, Reliability::ReliableOrdered).await?;
    Ok(())
}
async fn handshake(socket: &RaknetSocket) -> Result<(String, Uuid)> {
    let first = decode(&socket.recv().await?, false)?;
    let mut r = Reader(first.first().context("missing request")?);
    ensure!(r.u()? == 193, "expected network settings request");
    let protocol = r.be()?;
    if protocol != PROTOCOL {
        send(
            socket,
            &[pk::status(if protocol < PROTOCOL { 1 } else { 2 })],
            false,
        )
        .await?;
        bail!("expected protocol {PROTOCOL}, got {protocol}");
    }
    send(socket, &[pk::settings()], false).await?;
    let mut profile = None;
    let mut stack_sent = false;
    for _ in 0..16 {
        for packet in decode(&socket.recv().await?, true)? {
            let mut r = Reader(&packet);
            match r.u()? {
                1 if profile.is_none() => {
                    profile = Some(input::login(&mut r)?);
                    send(socket, &[pk::status(0), pk::packs()], true).await?;
                }
                8 if profile.is_some() => match r.byte()? {
                    3 if !stack_sent => {
                        send(socket, &[pk::stack()], true).await?;
                        stack_sent = true;
                    }
                    4 => return profile.context("no player"),
                    _ => bail!("unexpected pack response"),
                },
                5 => bail!("disconnected"),
                _ => (),
            }
        }
    }
    bail!("login incomplete")
}
async fn run(id: u32, socket: &RaknetSocket, events: &mpsc::Sender<Event>) -> Result<()> {
    let (name, uuid) = timeout(Duration::from_secs(15), handshake(socket)).await??;
    let (tx, mut rx) = mpsc::channel(128);
    events.send(Event::Join(id, name, uuid, tx)).await?;
    let mut window = Instant::now();
    let mut count = 0;
    loop {
        tokio::select! {
            batch=rx.recv()=>{
                let Some(batch)=batch else{break;};
                timeout(Duration::from_secs(5),send(socket,&batch,true)).await??;
            }
            data=socket.recv()=>{
                let data=data?;
                if window.elapsed().as_secs()>=1{count=0;window=Instant::now();}
                let packets=decode(&data,true)?;
                count+=packets.len();
                ensure!(count<=512,"packet rate");
                if !packets.is_empty(){events.send(Event::Packets(id,packets)).await?;}
            }
        }
    }
    Ok(())
}
pub async fn connection(id: u32, socket: RaknetSocket, events: mpsc::Sender<Event>) {
    if let Err(e) = run(id, &socket, &events).await {
        eprintln!("Session {id}: {e}");
    }
    let _ = events.send(Event::Leave(id)).await;
    let _ = timeout(Duration::from_millis(400), socket.flush()).await;
    let _ = socket.close().await;
}
