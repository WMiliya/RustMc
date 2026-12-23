use anyhow::{Context, Result, ensure};
use serde::Deserialize;
use std::{fs, net::SocketAddr};
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Config {
    pub bind: SocketAddr,
    pub motd: String,
    pub world: String,
    pub max_players: usize,
    pub view_distance: i32,
    pub autosave_seconds: u64,
    pub spawn_protection: i32,
    pub allowlist: Vec<String>,
}
impl Config {
    pub fn load() -> Result<Self> {
        if !std::path::Path::new("server.toml").exists() {
            fs::write("server.toml", include_str!("../server.toml"))?;
        }
        let c: Self = toml::from_str(&fs::read_to_string("server.toml")?).context("server.toml")?;
        ensure!(
            c.bind.is_ipv4() && c.bind.port() != 0,
            "expected IPv4 and non-zero UDP port"
        );
        ensure!(
            (1..=64).contains(&c.max_players) && (2..=6).contains(&c.view_distance),
            "max_players 1..64, view_distance 2..6"
        );
        ensure!(
            (5..=3600).contains(&c.autosave_seconds) && (0..=64).contains(&c.spawn_protection),
            "autosave_seconds 5..3600, spawn_protection 0..64"
        );
        ensure!(
            !c.world.is_empty()
                && c.world.len() <= 40
                && c.world
                    .chars()
                    .all(|v| v.is_ascii_alphanumeric() || v == '_' || v == '-'),
            "invalid world name"
        );
        ensure!(
            !c.motd.is_empty()
                && c.motd.len() <= 90
                && !c.motd.contains(';')
                && !c.motd.chars().any(char::is_control),
            "invalid MOTD"
        );
        Ok(c)
    }
}
