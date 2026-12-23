use crate::{
    wire::*,
    world::{AIR, BLOCKS, in_bounds},
};
use anyhow::{Context, Result, bail, ensure};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use serde::Deserialize;
use uuid::Uuid;
#[derive(Deserialize)]
struct Identity {
    chain: Vec<String>,
}
#[derive(Deserialize)]
struct Claims {
    #[serde(rename = "extraData")]
    extra: Option<Profile>,
}
#[derive(Deserialize)]
pub struct Profile {
    #[serde(rename = "displayName")]
    pub name: String,
    identity: String,
}
pub fn login(r: &mut Reader) -> Result<(String, Uuid)> {
    ensure!(r.be()? == PROTOCOL, "wrong protocol");
    let mut tokens = Reader(r.data()?);
    let len = u32::from_le_bytes(tokens.take(4)?.try_into()?) as usize;
    ensure!(len <= 65536, "identity too large");
    let identity: Identity = serde_json::from_slice(tokens.take(len)?)?;
    ensure!((1..=4).contains(&identity.chain.len()), "invalid chain");
    // Offline identity only. Never grant permissions using an unverified profile.
    for jwt in identity.chain.iter().rev() {
        let data = URL_SAFE_NO_PAD.decode(jwt.split('.').nth(1).context("invalid token")?)?;
        if let Some(p) = serde_json::from_slice::<Claims>(&data)?.extra {
            ensure!(
                p.name.trim() == p.name
                    && (1..=24).contains(&p.name.chars().count())
                    && p.name
                        .chars()
                        .all(|c| c.is_alphanumeric() || " _-#".contains(c)),
                "invalid name"
            );
            return Ok((p.name, Uuid::parse_str(&p.identity)?));
        }
    }
    bail!("missing offline profile")
}

fn read_item(r: &mut Reader) -> Result<i32> {
    let id = r.i()?;
    if id != 0 {
        r.take(2)?;
        r.u()?;
        if r.byte()? != 0 {
            r.i()?;
        }
        r.i()?;
        r.data()?;
    }
    Ok(id)
}
pub fn transaction(r: &mut Reader) -> Result<Option<(Pos, i32)>> {
    if r.i()? != 0 {
        return Ok(None);
    }
    if r.u()? != 2 {
        return Ok(None);
    }
    let count = r.u()?;
    ensure!(count <= 64, "too many actions");
    for _ in 0..count {
        match r.u()? {
            0 | 2 | 100 | 99999 => {
                r.u()?;
            }
            1 | 3 => (),
            _ => return Ok(None),
        }
        r.u()?;
        read_item(r)?;
        read_item(r)?;
    }
    let kind = r.u()?;
    r.u()?;
    let mut p = r.block()?;
    if kind == 2 {
        return Ok(Some((p, AIR)));
    }
    if kind != 0 || !in_bounds(p) {
        return Ok(None);
    }
    let face = r.i()?;
    let offset = [
        [0, -1, 0],
        [0, 1, 0],
        [0, 0, -1],
        [0, 0, 1],
        [-1, 0, 0],
        [1, 0, 0],
    ];
    let Some(delta) = offset.get(face as usize) else {
        return Ok(None);
    };
    for i in 0..3 {
        p[i] += delta[i];
    }
    r.i()?;
    let item = read_item(r)?;
    Ok(BLOCKS
        .iter()
        .find(|b| b.2 == item && item != 0)
        .map(|b| (p, b.1)))
}
