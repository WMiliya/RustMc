use crate::{
    wire::*,
    world::{AIR, BLOCKS, SPAWN},
};
use std::sync::LazyLock;
use uuid::Uuid;

pub fn status(code: i32) -> Packet {
    let mut b = Buf::packet(2);
    b.raw(&code.to_be_bytes());
    b.0
}
pub fn disconnect(msg: &str) -> Packet {
    let mut b = Buf::packet(5);
    b.i(0).byte(0).str(msg).str("");
    b.0
}
pub fn settings() -> Packet {
    let mut b = Buf::packet(143);
    b.raw(&256u16.to_le_bytes()).raw(&[0; 4]).f(0.0);
    b.0
}
pub fn packs() -> Packet {
    let mut b = Buf::packet(6);
    b.raw(&[0; 22]);
    b.0
}
pub fn stack() -> Packet {
    let mut b = Buf::packet(7);
    b.raw(&[0; 3]).str(VERSION).le(0).raw(&[0; 2]);
    b.0
}
pub fn text(msg: &str) -> Packet {
    let mut b = Buf::packet(9);
    b.raw(&[6, 0]).str(msg).raw(&[0; 3]);
    b.0
}
pub fn signed(id: u32, value: i32) -> Packet {
    let mut b = Buf::packet(id);
    b.i(value);
    b.0
}
pub fn publisher(point: Point, radius: i32) -> Packet {
    let mut b = Buf::packet(121);
    b.block(point.map(|n| n.floor() as i32))
        .u(radius as u32 * 16)
        .le(0);
    b.0
}
pub fn update(p: Pos, id: i32) -> Packet {
    let mut b = Buf::packet(21);
    b.block(p).u(id as u32).u(3).u(0);
    b.0
}
pub fn movement(id: u32, pos: Point, pitch: f32, yaw: f32, teleport: bool, tick: u32) -> Packet {
    let mut b = Buf::packet(19);
    b.u(id)
        .point(pos)
        .f(pitch)
        .f(yaw)
        .f(yaw)
        .byte(if teleport { 2 } else { 0 })
        .byte(1)
        .u(0);
    if teleport {
        b.le(3).le(0);
    }
    b.u(tick);
    b.0
}

static ITEMS: LazyLock<Packet> = LazyLock::new(|| {
    let mut b = Buf::default();
    let data = include_str!("items.tsv");
    b.u(data.lines().count() as u32);
    for line in data.lines() {
        let (id, name) = line.split_once('\t').unwrap();
        b.str(&format!("minecraft:{name}"))
            .raw(&id.parse::<i16>().unwrap().to_le_bytes())
            .byte(0);
    }
    b.0
});
pub fn start(id: u32, name: &str) -> Packet {
    let mut b = Buf::packet(11);
    b.i(id as i32).u(id).i(1).point(SPAWN).f(0.).f(0.);
    b.raw(&[0; 10])
        .str("")
        .i(0)
        .i(2)
        .i(1)
        .byte(0)
        .i(0)
        .block([0, 4, 0]);
    b.byte(1)
        .i(0)
        .raw(&[0; 2])
        .i(-1)
        .i(0)
        .byte(0)
        .str("")
        .f(0.)
        .f(0.);
    // Multiplayer, LAN broadcast, commands, game rules, experiments.
    b.raw(&[0, 1, 1, 0, 0, 1, 0]).u(2);
    for rule in ["dodaylightcycle", "doweathercycle"] {
        b.str(rule).raw(&[0, 1, 0]);
    }
    b.le(0).raw(&[0, 0, 0, 1]).le(4).raw(&[0; 10]);
    b.str(VERSION)
        .le(0)
        .le(0)
        .byte(1)
        .str("")
        .str("")
        .raw(&[0; 3]);
    b.str("")
        .str("")
        .str("")
        .str(name)
        .str(name)
        .str("")
        .byte(0);
    // Client movement and inventory for private creative sessions.
    b.i(0).i(0).byte(0).raw(&[0; 8]).i(0).u(0).raw(&ITEMS);
    b.str("")
        .byte(0)
        .str("RustMc")
        .raw(&[10, 0, 0])
        .raw(&[0; 27]);
    b.0
}
fn item(b: &mut Buf, state: i32, id: i32, legacy: bool) {
    b.i(id).raw(&[64, 0]).u(0);
    if !legacy {
        b.byte(0);
    }
    b.i(state).data(&[0; 10]);
}
pub fn inventory(creative: bool) -> Packet {
    let mut b = Buf::packet(if creative { 145 } else { 49 });
    if creative {
        b.u(BLOCKS.len() as u32 - 1);
    } else {
        b.u(0).u(36);
    }
    for (index, &(_, state, id)) in BLOCKS.iter().filter(|v| v.1 != AIR).enumerate() {
        if creative {
            b.u(index as u32 + 1);
        }
        item(&mut b, state, id, creative);
    }
    if !creative {
        for _ in BLOCKS.len() - 1..36 {
            b.i(0);
        }
        b.raw(&[29, 0, 0]);
    }
    b.0
}
pub fn commands(names: &[String]) -> Packet {
    let mut b = Buf::packet(76);
    b.raw(&[0; 5]).u(names.len() as u32);
    for name in names {
        b.str(name)
            .str(&format!("RustMc /{name}"))
            .raw(&[0; 3])
            .le(-1)
            .u(0);
        b.u(1).byte(0).u(1).str("args").raw(&[58, 0, 16, 0, 1, 0]);
    }
    b.raw(&[0; 2]);
    b.0
}
fn abilities(b: &mut Buf, id: u32) {
    b.raw(&(id as i64).to_le_bytes()).raw(&[1, 0, 1, 1, 0]);
    b.le(0x7ffff).le(0x6d0f).f(0.05).f(0.1);
}
pub fn ability_packet(id: u32) -> Packet {
    let mut b = Buf::packet(187);
    abilities(&mut b, id);
    b.0
}
pub fn player(id: u32, uuid: Uuid, name: &str, pos: Point) -> Packet {
    let mut b = Buf::packet(12);
    b.raw(uuid.as_bytes())
        .str(name)
        .u(id)
        .str("")
        .point(pos)
        .point([0.; 3])
        .point([0.; 3])
        .i(0)
        .i(1);
    b.u(1).u(4).u(4).str(name).u(0).u(0);
    abilities(&mut b, id);
    b.u(0).str("").le(0);
    b.0
}
pub fn roster(id: u32, uuid: Uuid, name: &str, add: bool) -> Packet {
    let mut b = Buf::packet(63);
    b.byte((!add) as u8).u(1).raw(uuid.as_bytes());
    if add {
        b.i(id as i32).str(name).str("").str("").le(0);
        // Original two-tone uniforms. No client textures or geometry are redistributed.
        let key = format!("RustMc_{uuid}");
        let mut pixels = Vec::with_capacity(64 * 64 * 4);
        for y in 0..64 {
            for x in 0..64 {
                let rgb = if y < 16 && x >= 32
                    || (32..48).contains(&y)
                    || y >= 48 && !(16..48).contains(&x)
                {
                    [0; 4]
                } else if (y / 4 + x / 4) % 2 == 0 {
                    [22, 123, 136, 255]
                } else {
                    [60, 185, 173, 255]
                };
                pixels.extend(rgb);
            }
        }
        b.str(&key)
            .str("")
            .str(r#"{"geometry":{"default":"geometry.humanoid.custom"}}"#)
            .le(64)
            .le(64)
            .data(&pixels)
            .le(0)
            .le(0)
            .le(0)
            .u(0)
            .str("")
            .str("")
            .str("")
            .str("")
            .str(&key)
            .str("wide")
            .str("#167b88")
            .le(0)
            .le(0)
            .raw(&[0, 0, 0, 1, 0, 0, 0, 0, 0]);
    }
    b.0
}
