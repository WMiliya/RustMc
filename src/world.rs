use crate::wire::*;
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    fs::{self, File},
    path::PathBuf,
};

pub const AIR: i32 = 11996;
pub const SPAWN: Point = [0.5, 5.62, 0.5];
// (command name, runtime block state, item network ID) for protocol 766.
pub const BLOCKS: &[(&str, i32, i32)] = &[
    ("stone", 2403, 1),
    ("oak_planks", 13758, 5),
    ("glass", 11468, 20),
    ("sea_lantern", 13765, 169),
    ("white_concrete", 14545, 236),
    ("blue_concrete", 13288, -638),
    ("red_concrete", 13921, -641),
    ("diamond_block", 1242, 57),
    ("grass_block", 10539, 2),
    ("gold_block", 1305, 41),
    ("dirt", 9362, 3),
    ("emerald_block", 3464, 133),
    ("quartz_block", 4993, 155),
    ("glowstone", 5588, 89),
    ("cobblestone", 4904, 4),
    ("air", AIR, 0),
];
pub type Chunk = (i32, i32);
pub fn column([x, _, z]: Point) -> Chunk {
    (
        (x.floor() as i32).div_euclid(16),
        (z.floor() as i32).div_euclid(16),
    )
}
fn base([x, y, z]: Pos) -> i32 {
    match y {
        0 => 12537,
        1 | 2 => 9362,
        3 if x.abs().max(z.abs()) == 2 => 13765,
        3 if x.abs().max(z.abs()) < 2 => 4993,
        3 => 10539,
        _ => AIR,
    }
}
pub fn in_bounds([x, y, z]: Pos) -> bool {
    (-8192..8192).contains(&x) && (-8192..8192).contains(&z) && (1..=319).contains(&y)
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Save {
    format: u32,
    time: i32,
    blocks: Vec<(Pos, i32)>,
}
pub struct World {
    path: PathBuf,
    changes: BTreeMap<Chunk, BTreeMap<Pos, i32>>,
    flat: Packet,
    dirty: bool,
    pub time: i32,
}
impl World {
    pub fn open(path: PathBuf) -> Result<Self> {
        let mut w = Self {
            path,
            changes: BTreeMap::new(),
            flat: vec![],
            dirty: false,
            time: 6000,
        };
        if w.path.try_exists()? {
            let save: Save = serde_json::from_reader(std::io::BufReader::new(File::open(&w.path)?))
                .context("invalid world file")?;
            ensure!(
                save.format == 1 && (0..24000).contains(&save.time),
                "unknown save format or time"
            );
            w.time = save.time;
            for (p, id) in save.blocks {
                ensure!(
                    in_bounds(p) && BLOCKS.iter().any(|b| b.1 == id),
                    "invalid saved block"
                );
                w.set(p, id);
            }
            w.dirty = false;
        }
        w.flat = payload((1, 1), None);
        Ok(w)
    }
    pub fn get(&self, p: Pos) -> i32 {
        let col = (p[0].div_euclid(16), p[2].div_euclid(16));
        self.changes
            .get(&col)
            .and_then(|c| c.get(&p))
            .copied()
            .unwrap_or_else(|| base(p))
    }
    pub fn set(&mut self, p: Pos, id: i32) {
        let col = (p[0].div_euclid(16), p[2].div_euclid(16));
        let chunk = self.changes.entry(col).or_default();
        if base(p) == id {
            chunk.remove(&p);
        } else {
            chunk.insert(p, id);
        }
        if chunk.is_empty() {
            self.changes.remove(&col);
        }
        self.dirty = true;
    }
    pub fn set_time(&mut self, t: i32) {
        self.time = t;
        self.dirty = true;
    }
    pub fn backup(&mut self) -> Result<PathBuf> {
        self.save()?;
        let dir = self
            .path
            .parent()
            .context("missing world directory")?
            .join("backups");
        fs::create_dir_all(&dir)?;
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)?
            .as_nanos();
        let world = self
            .path
            .file_stem()
            .context("missing world name")?
            .to_string_lossy();
        let dest = dir.join(format!("{world}-{stamp}.json"));
        let mut file = File::create_new(&dest)?;
        std::io::copy(&mut File::open(&self.path)?, &mut file)?;
        file.sync_all()?;
        Ok(dest)
    }
    pub fn save(&mut self) -> Result<()> {
        if !self.dirty && self.path.try_exists()? {
            return Ok(());
        }
        if let Some(dir) = self.path.parent() {
            fs::create_dir_all(dir)?;
        }
        let blocks = self
            .changes
            .values()
            .flat_map(|m| m.iter().map(|(p, id)| (*p, *id)))
            .collect();
        let data = Save {
            format: 1,
            time: self.time,
            blocks,
        };
        let tmp = self.path.with_extension("tmp");
        let mut output = std::io::BufWriter::new(File::create(&tmp)?);
        serde_json::to_writer(&mut output, &data)?;
        output.into_inner()?.sync_all()?;
        fs::rename(tmp, &self.path)?;
        self.dirty = false;
        Ok(())
    }
    pub fn chunk(&self, col: Chunk) -> Packet {
        let mut b = Buf::packet(58);
        let edits = self.changes.get(&col);
        let max_y = top(edits);
        let special;
        let bytes = if edits.is_some() || ((-1..=0).contains(&col.0) && (-1..=0).contains(&col.1)) {
            special = payload(col, edits);
            &special
        } else {
            &self.flat
        };
        b.i(col.0)
            .i(col.1)
            .i(0)
            .u((max_y + 5) as u32)
            .byte(0)
            .data(bytes);
        b.0
    }
}
fn top(edits: Option<&BTreeMap<Pos, i32>>) -> i32 {
    edits
        .into_iter()
        .flat_map(|m| m.keys())
        .map(|p| p[1] / 16)
        .max()
        .unwrap_or(0)
}
fn payload((cx, cz): Chunk, edits: Option<&BTreeMap<Pos, i32>>) -> Packet {
    let mut b = Buf::default();
    for sy in -4..=top(edits) {
        b.raw(&[9, 1, sy as u8]);
        if sy < 0 {
            b.byte(1).i(AIR);
            continue;
        }
        let mut states = [AIR; 4096];
        // Bedrock subchunks use the order X, Z, Y with Y in the low bits.
        if sy == 0 {
            for x in 0..16 {
                for z in 0..16 {
                    for y in 0..4 {
                        states[(x << 8) | (z << 4) | y] =
                            base([16 * cx + x as i32, y as i32, 16 * cz + z as i32]);
                    }
                }
            }
        }
        if let Some(map) = edits {
            for (&[x, y, z], &id) in map {
                if y / 16 == sy {
                    states[(((x & 15) << 8) | ((z & 15) << 4) | (y & 15)) as usize] = id;
                }
            }
        }
        storage(&mut b, &states);
    }
    for _ in 0..24 {
        b.byte(1).i(1);
    } // Uniform plains biomes
    b.byte(0); // No border blocks
    b.0
}
fn storage(b: &mut Buf, states: &[i32; 4096]) {
    let mut palette = vec![];
    let indices = states.map(|id| {
        if let Some(i) = palette.iter().position(|v| *v == id) {
            i as u32
        } else {
            palette.push(id);
            palette.len() as u32 - 1
        }
    });
    let bits = match palette.len() {
        1 => {
            b.byte(1).i(palette[0]);
            return;
        }
        2 => 1,
        3..=4 => 2,
        5..=8 => 3,
        9..=16 => 4,
        _ => 5,
    };
    b.byte(2 * bits + 1);
    for group in indices.chunks(32 / bits as usize) {
        let word = group
            .iter()
            .enumerate()
            .fold(0u32, |w, (i, v)| w | (v << (i * bits as usize)));
        b.raw(&word.to_le_bytes());
    }
    b.i(palette.len() as i32);
    for id in palette {
        b.i(id);
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn persistence_and_negative_chunks() {
        let path = std::env::temp_dir().join(format!("rustmc-{}-test.json", std::process::id()));
        let mut w = World::open(path.clone()).unwrap();
        let original = w.chunk((-2, -1));
        w.set([-17, 319, -1], 2403);
        assert_ne!(original, w.chunk((-2, -1)));
        w.set_time(19000);
        w.save().unwrap();
        let mut w = World::open(path.clone()).unwrap();
        assert_eq!(w.get([-17, 319, -1]), 2403);
        assert_eq!(w.time, 19000);
        w.set([-17, 319, -1], AIR);
        assert_eq!(original, w.chunk((-2, -1)));
        fs::remove_file(path).unwrap();
    }
}
