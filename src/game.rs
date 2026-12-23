use crate::{
    config::Config,
    input,
    net::{Event, Outbox},
    packets as pk,
    plugins::Plugins,
    wire::*,
    world::*,
};
use anyhow::{Context, Result, bail, ensure};
use std::{
    collections::{BTreeMap, BTreeSet},
    time::Instant,
};
use uuid::Uuid;
struct Player {
    name: String,
    uuid: Uuid,
    tx: Outbox,
    pos: Point,
    home: Option<Point>,
    radius: i32,
    center: Option<Chunk>,
    joined: Instant,
    last_chat: Option<Instant>,
    last_move: Option<Instant>,
    broken: std::cell::Cell<bool>,
}
impl Player {
    fn send(&self, ps: Vec<Packet>) {
        if self.tx.try_send(ps).is_err() {
            self.broken.set(true);
        }
    }
    fn tell(&self, msg: &str) {
        self.send(vec![pk::text(msg)]);
    }
    fn show(&self, id: u32) -> Vec<Packet> {
        vec![
            pk::roster(id, self.uuid, &self.name, true),
            pk::player(id, self.uuid, &self.name, self.pos),
        ]
    }
    fn near(&self, pos: Pos) -> bool {
        self.pos
            .iter()
            .zip(pos)
            .map(|(a, b)| (a - (b as f32 + 0.5)).powi(2))
            .sum::<f32>()
            <= 100.
    }
}
pub struct Game {
    pub config: Config,
    pub world: World,
    pub plugins: Plugins,
    players: BTreeMap<u32, Player>,
    banned: BTreeSet<String>,
    tick: u32,
}
impl Game {
    pub fn load() -> Result<Self> {
        let config = Config::load()?;
        let path = format!("worlds/{}.json", config.world);
        let world = World::open(path.into())?;
        let plugins = Plugins::load()?;
        let banned = match std::fs::read("banned.json") {
            Ok(data) => serde_json::from_slice(&data)?,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => BTreeSet::new(),
            Err(e) => return Err(e.into()),
        };
        Ok(Self {
            config,
            world,
            plugins,
            players: BTreeMap::new(),
            banned,
            tick: 0,
        })
    }
    pub fn count(&self) -> usize {
        self.players.len()
    }
    fn list(&self) -> String {
        self.players
            .values()
            .map(|p| p.name.as_str())
            .collect::<Vec<_>>()
            .join(", ")
    }
    fn broadcast(&self, packets: Vec<Packet>, except: Option<u32>) {
        for (&id, p) in &self.players {
            if Some(id) != except && p.center.is_some() {
                p.send(packets.clone());
            }
        }
    }
    fn say(&self, msg: &str) {
        println!("{msg}");
        self.broadcast(vec![pk::text(msg)], None);
    }
    fn join(&mut self, id: u32, name: String, uuid: Uuid, tx: Outbox) {
        let key = name.to_lowercase();
        let c = &self.config;
        let deny = if self.count() >= c.max_players {
            Some("Server full")
        } else if self.banned.contains(&key) {
            Some("Banned")
        } else if !c.allowlist.is_empty() && !c.allowlist.iter().any(|a| a.to_lowercase() == key) {
            Some("Not on allowlist")
        } else if self
            .players
            .values()
            .any(|p| p.name.to_lowercase() == key || p.uuid == uuid)
        {
            Some("Already connected")
        } else {
            None
        };
        if let Some(reason) = deny {
            let _ = tx.try_send(vec![pk::disconnect(reason)]);
            return;
        }
        println!("+ {name} (#{id})");
        let p = Player {
            name,
            uuid,
            tx,
            pos: SPAWN,
            home: None,
            radius: c.view_distance,
            center: None,
            joined: Instant::now(),
            last_chat: None,
            last_move: None,
            broken: false.into(),
        };
        p.send(vec![
            pk::start(id, &c.world),
            pk::signed(10, self.world.time),
            pk::ability_packet(id),
            pk::commands(&self.plugins.commands()),
            pk::inventory(true),
            pk::inventory(false),
        ]);
        self.players.insert(id, p);
    }
    pub fn remove(&mut self, id: u32, reason: Option<&str>) {
        let Some(p) = self.players.remove(&id) else {
            return;
        };
        if let Some(reason) = reason {
            p.send(vec![pk::disconnect(reason)]);
        }
        println!("- {} (#{id})", p.name);
        if p.center.is_some() {
            self.broadcast(
                vec![
                    pk::signed(14, id as i32),
                    pk::roster(id, p.uuid, &p.name, false),
                ],
                None,
            );
            for s in self.plugins.notice("on_quit", &p.name) {
                self.say(&s);
            }
        }
    }
    pub fn close(&mut self) {
        for p in self.players.values() {
            p.send(vec![pk::disconnect("Server stopping")]);
        }
        self.players.clear();
    }
    fn publish(&mut self, id: u32) {
        let p = self.players.get_mut(&id).unwrap();
        let center = column(p.pos);
        let old = p.center.replace(center);
        if old == Some(center) {
            return;
        }
        let r = p.radius;
        let mut batch = vec![pk::publisher(p.pos, r)];
        let mut columns = vec![];
        for x in -r..=r {
            for z in -r..=r {
                let col = (center.0 + x, center.1 + z);
                if old.is_none_or(|(a, b)| (a - col.0).abs() > r || (b - col.1).abs() > r) {
                    columns.push((x * x + z * z, col));
                }
            }
        }
        columns.sort_unstable();
        for (_, col) in columns {
            batch.push(self.world.chunk(col));
            if batch.len() == 24 {
                p.send(std::mem::take(&mut batch));
            }
        }
        if old.is_none() {
            batch.push(pk::status(3));
        }
        if !batch.is_empty() {
            p.send(batch);
        }
        if old.is_none() {
            let p = &self.players[&id];
            for (&other, q) in &self.players {
                if other != id && q.center.is_some() {
                    p.send(q.show(other));
                    q.send(p.show(id));
                }
            }
            for s in self.plugins.notice("on_join", &p.name) {
                p.tell(&s);
            }
        }
    }
    fn spawn(&mut self, id: u32, radius: i32) {
        let p = self.players.get_mut(&id).unwrap();
        if p.center.is_none() {
            p.radius = radius.clamp(2, self.config.view_distance);
            p.send(vec![pk::signed(70, p.radius)]);
            self.publish(id);
        }
    }
    pub fn step(&mut self) {
        self.tick = self.tick.wrapping_add(1);
        let mut pending = vec![];
        for (&id, p) in &self.players {
            if p.broken.get() || p.tx.is_closed() {
                pending.push((id, false));
            } else if p.center.is_none() && p.joined.elapsed().as_secs() >= 2 {
                pending.push((id, true));
            }
        }
        for (id, spawn) in pending {
            if spawn {
                self.spawn(id, self.config.view_distance);
            } else {
                self.remove(id, None);
            }
        }
    }
    fn move_to(&mut self, id: u32, pos: Point, pitch: f32, yaw: f32, teleport: bool) {
        let p = self.players.get_mut(&id).unwrap();
        let [x, y, z] = pos;
        if x.abs() >= 8192. || z.abs() >= 8192. || !(1.0..=330.).contains(&y) {
            p.send(vec![pk::movement(id, p.pos, 0., 0., true, self.tick)]);
            return;
        }
        if !teleport {
            if p.last_move.is_some_and(|t| t.elapsed().as_millis() < 35) {
                return;
            }
            if p.pos.iter().zip(pos).any(|(a, b)| (a - b).abs() > 32.) {
                p.send(vec![pk::movement(id, p.pos, 0., 0., true, self.tick)]);
                return;
            }
        }
        p.last_move = Some(Instant::now());
        p.pos = pos;
        self.publish(id);
        self.broadcast(
            vec![pk::movement(id, pos, pitch, yaw, teleport, self.tick)],
            if teleport { None } else { Some(id) },
        );
    }
    fn edit(&mut self, id: u32, pos: Pos, state: i32) -> Result<()> {
        let p = &self.players[&id];
        ensure!(
            in_bounds(pos) && p.near(pos),
            "Build within 10 blocks, Y=1..319"
        );
        let [x, _, z] = pos;
        let radius = self.config.spawn_protection;
        let block = BLOCKS
            .iter()
            .find(|b| b.1 == state)
            .context("Unknown block")?
            .0;
        if (radius > 0 && x.abs().max(z.abs()) <= radius)
            || !self.plugins.permits(&p.name, pos, block)?
        {
            p.send(vec![pk::update(pos, self.world.get(pos))]);
            bail!("Protected. Try /rules");
        }
        if self.world.get(pos) != state {
            self.world.set(pos, state);
            self.plugins.changed(&p.name, pos, block);
        }
        self.broadcast(vec![pk::update(pos, state)], None);
        Ok(())
    }
    fn command(&mut self, id: u32, line: &str) -> Result<()> {
        let line = line.trim().trim_start_matches(['!', '/']);
        let (cmd, args) = split(line);
        let p = &self.players[&id];
        let msg = match cmd.to_ascii_lowercase().as_str() {
            "help" => format!("/{}", self.plugins.commands().join(" /")),
            "plugins" => self.plugins.names(),
            "version" => format!(
                "RustMc {} | Bedrock {VERSION} | {PROTOCOL}",
                env!("CARGO_PKG_VERSION")
            ),
            "pos" => format!(
                "X {:.1} Y {:.1} Z {:.1}",
                p.pos[0],
                p.pos[1] - 1.62,
                p.pos[2]
            ),
            "list" => format!(
                "{}/{}: {}",
                self.count(),
                self.config.max_players,
                self.list()
            ),
            "spawn" => {
                self.move_to(id, SPAWN, 0., 0., true);
                return Ok(());
            }
            "sethome" => {
                let pos = p.pos;
                self.players.get_mut(&id).unwrap().home = Some(pos);
                "Home set for this session".into()
            }
            "home" => {
                let pos = p.home.context("Use /sethome first")?;
                self.move_to(id, pos, 0., 0., true);
                return Ok(());
            }
            "blocks" => BLOCKS.iter().map(|b| b.0).collect::<Vec<_>>().join(", "),
            "setblock" => {
                let mut a = args.split_whitespace();
                let mut pos = [0; 3];
                for v in &mut pos {
                    *v = a.next().context("/setblock x y z block")?.parse()?;
                }
                let name = a.next().context("See /blocks")?;
                let state = BLOCKS
                    .iter()
                    .find(|b| b.0 == name)
                    .context("Unknown block. See /blocks")?
                    .1;
                self.edit(id, pos, state)?;
                return Ok(());
            }
            s => self.plugins.command(s, &p.name, args)?,
        };
        if !msg.is_empty() {
            self.players[&id].tell(&msg);
        }
        Ok(())
    }
    fn message(&mut self, id: u32, line: &str, command: bool) -> Result<()> {
        let p = self.players.get_mut(&id).unwrap();
        if p.last_chat.is_some_and(|t| t.elapsed().as_millis() < 250) {
            return Ok(());
        }
        p.last_chat = Some(Instant::now());
        let line = line.trim();
        ensure!(
            !line.is_empty()
                && line.len() <= 512
                && !line.chars().any(|c| c.is_control() || c == '§'),
            "Invalid message"
        );
        if command || line.starts_with(['!', '/']) {
            return self.command(id, line);
        }
        let text = self.plugins.chat(&p.name, line.to_string())?;
        if text.is_empty() {
            p.tell("Message blocked");
        } else {
            let name = p.name.clone();
            self.say(&format!("<{name}> {text}"));
        }
        Ok(())
    }
    fn packet(&mut self, id: u32, data: &[u8]) -> Result<()> {
        let mut r = Reader(data);
        let kind = r.u()?;
        if kind == 5 {
            self.remove(id, None);
            return Ok(());
        }
        if kind == 69 {
            self.spawn(id, r.i()?);
            return Ok(());
        }
        if self.players[&id].center.is_none() {
            return Ok(());
        }
        let result = match kind {
            9 if r.byte()? == 1 => {
                r.byte()?;
                r.str()?;
                self.message(id, r.str()?, false)
            }
            77 => self.message(id, r.str()?, true),
            19 | 144 => {
                let (pos, pitch, yaw) = if kind == 19 {
                    r.u()?;
                    (r.point()?, r.f()?, r.f()?)
                } else {
                    let pitch = r.f()?;
                    let yaw = r.f()?;
                    (r.point()?, pitch, yaw)
                };
                self.move_to(id, pos, pitch, yaw, false);
                Ok(())
            }
            30 => {
                if let Some((pos, state)) = input::transaction(&mut r)? {
                    self.edit(id, pos, state)
                } else {
                    Ok(())
                }
            }
            36 => {
                r.u()?;
                if matches!(r.i()?, 13 | 26) {
                    self.edit(id, r.block()?, AIR)
                } else {
                    Ok(())
                }
            }
            _ => Ok(()),
        };
        if let Err(e) = result {
            self.players[&id].tell(&format!("§c{e}"));
        }
        Ok(())
    }
    pub fn event(&mut self, event: Event) -> bool {
        match event {
            Event::Join(id, name, uuid, out) => self.join(id, name, uuid, out),
            Event::Leave(id) => self.remove(id, None),
            Event::Packets(id, packets) => {
                for data in packets {
                    if !self.players.contains_key(&id) {
                        break;
                    }
                    if let Err(e) = self.packet(id, &data) {
                        eprintln!("Invalid packet from #{id}: {e}");
                        self.remove(id, Some("Invalid packet"));
                        break;
                    }
                }
            }
            Event::Console(s) => match self.console(s.trim()) {
                Ok(stop) => return stop,
                Err(e) => eprintln!("{e:#}"),
            },
        }
        false
    }
    fn console(&mut self, line: &str) -> Result<bool> {
        let (cmd, args) = split(line);
        match cmd {
            "stop" => return Ok(true),
            "backup" => println!("Backup saved to {}", self.world.backup()?.display()),
            "save" => {
                self.world.save()?;
                println!("Saved");
            }
            "list" => println!("{} online: {}", self.count(), self.list()),
            "say" => self.say(&format!("§6[Server] §f{args}")),
            "time" => {
                let t: i32 = args.parse()?;
                ensure!((0..24000).contains(&t), "time 0..23999");
                self.world.set_time(t);
                self.broadcast(vec![pk::signed(10, t)], None);
            }
            "reload" => {
                let next = Plugins::load()?;
                self.plugins = next;
                self.broadcast(vec![pk::commands(&self.plugins.commands())], None);
                println!("Loaded {}", self.plugins.names());
            }
            "kick" | "ban" | "unban" => {
                ensure!(!args.is_empty(), "Name required");
                let key = args.to_lowercase();
                if cmd != "kick" {
                    let mut next = self.banned.clone();
                    if cmd == "ban" {
                        next.insert(key.clone());
                    } else {
                        next.remove(&key);
                    }
                    std::fs::write("banned.json.tmp", serde_json::to_vec_pretty(&next)?)?;
                    std::fs::rename("banned.json.tmp", "banned.json")?;
                    self.banned = next;
                }
                if cmd != "unban"
                    && let Some((&id, _)) = self
                        .players
                        .iter()
                        .find(|(_, p)| p.name.to_lowercase() == key)
                {
                    self.remove(id, Some("Removed by server console"));
                }
            }
            "plugins" => println!("{}", self.plugins.names()),
            _ => println!(
                "list | say <message> | kick/ban/unban <name> | time <0..23999> | save | backup | plugins | reload | stop"
            ),
        }
        Ok(false)
    }
}
fn split(s: &str) -> (&str, &str) {
    s.split_once(char::is_whitespace)
        .map(|(a, b)| (a, b.trim()))
        .unwrap_or((s, ""))
}
