use anyhow::{Context, Result, bail, ensure};
use flate2::{Compression, read::DeflateDecoder, write::DeflateEncoder};
use std::io::{Read, Write};

pub const VERSION: &str = "1.21.51";
pub const PROTOCOL: i32 = 766;
pub type Pos = [i32; 3];
pub type Point = [f32; 3];
pub type Packet = Vec<u8>;
const LIMIT: usize = 2 * 1024 * 1024;

#[derive(Default)]
pub struct Buf(pub Packet);
impl Buf {
    pub fn packet(id: u32) -> Self {
        let mut b = Self::default();
        b.u(id);
        b
    }
    pub fn raw(&mut self, v: &[u8]) -> &mut Self {
        self.0.extend_from_slice(v);
        self
    }
    pub fn byte(&mut self, x: u8) -> &mut Self {
        self.0.push(x);
        self
    }
    pub fn u(&mut self, mut x: u32) -> &mut Self {
        while x >= 128 {
            self.byte(x as u8 | 128);
            x >>= 7;
        }
        self.byte(x as u8)
    }
    pub fn i(&mut self, x: i32) -> &mut Self {
        self.u(((x << 1) ^ (x >> 31)) as u32)
    }
    pub fn f(&mut self, x: f32) -> &mut Self {
        self.raw(&x.to_le_bytes())
    }
    pub fn le(&mut self, x: i32) -> &mut Self {
        self.raw(&x.to_le_bytes())
    }
    pub fn data(&mut self, b: &[u8]) -> &mut Self {
        self.u(b.len() as u32).raw(b)
    }
    pub fn str(&mut self, s: &str) -> &mut Self {
        self.data(s.as_bytes())
    }
    pub fn point(&mut self, [x, y, z]: Point) -> &mut Self {
        self.f(x).f(y).f(z)
    }
    pub fn block(&mut self, [x, y, z]: Pos) -> &mut Self {
        self.i(x).u(y as u32).i(z)
    }
}
pub struct Reader<'a>(pub &'a [u8]);
impl<'a> Reader<'a> {
    pub fn take(&mut self, n: usize) -> Result<&'a [u8]> {
        let (a, b) = self.0.split_at_checked(n).context("short packet")?;
        self.0 = b;
        Ok(a)
    }
    pub fn byte(&mut self) -> Result<u8> {
        Ok(self.take(1)?[0])
    }
    pub fn u(&mut self) -> Result<u32> {
        let mut v = 0;
        for shift in (0..35).step_by(7) {
            let b = self.byte()?;
            ensure!(shift < 28 || b < 16, "bad varint");
            v |= ((b & 127) as u32) << shift;
            if b < 128 {
                return Ok(v);
            }
        }
        bail!("long varint")
    }
    pub fn i(&mut self) -> Result<i32> {
        let v = self.u()?;
        Ok((v >> 1) as i32 ^ -((v & 1) as i32))
    }
    pub fn be(&mut self) -> Result<i32> {
        Ok(i32::from_be_bytes(self.take(4)?.try_into()?))
    }
    pub fn f(&mut self) -> Result<f32> {
        let n = f32::from_le_bytes(self.take(4)?.try_into()?);
        ensure!(n.is_finite(), "invalid float");
        Ok(n)
    }
    pub fn point(&mut self) -> Result<Point> {
        Ok([self.f()?, self.f()?, self.f()?])
    }
    pub fn block(&mut self) -> Result<Pos> {
        Ok([self.i()?, self.u()? as i32, self.i()?])
    }
    pub fn data(&mut self) -> Result<&'a [u8]> {
        let n = self.u()?;
        self.take(n as usize)
    }
    pub fn str(&mut self) -> Result<&'a str> {
        Ok(std::str::from_utf8(self.data()?)?)
    }
}
pub fn encode(packets: &[Packet], negotiated: bool) -> Result<Packet> {
    let mut batch = Buf::default();
    for pkt in packets {
        batch.data(pkt);
    }
    let mut out = vec![0xfe];
    if negotiated && batch.0.len() >= 256 {
        out.push(0);
        let mut enc = DeflateEncoder::new(out, Compression::fast());
        enc.write_all(&batch.0)?;
        Ok(enc.finish()?)
    } else {
        if negotiated {
            out.push(255);
        }
        out.extend(batch.0);
        Ok(out)
    }
}
pub fn decode(bytes: &[u8], negotiated: bool) -> Result<Vec<Packet>> {
    let mut r = Reader(bytes);
    ensure!(bytes.len() <= LIMIT && r.byte()? == 0xfe, "bad frame");
    let mut plain = Vec::new();
    if negotiated {
        match r.byte()? {
            0 => {
                DeflateDecoder::new(r.0)
                    .take(LIMIT as u64 + 1)
                    .read_to_end(&mut plain)?;
                ensure!(plain.len() <= LIMIT, "large batch");
                r = Reader(&plain);
            }
            255 => (),
            _ => bail!("unsupported compression"),
        }
    }
    let mut packets = Vec::new();
    while !r.0.is_empty() {
        ensure!(packets.len() < 256, "too many packets");
        let p = r.data()?;
        ensure!(!p.is_empty(), "empty packet");
        packets.push(p.to_vec());
    }
    Ok(packets)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn batch_roundtrip() {
        for n in [5, 256, 18000] {
            for negotiated in [false, true] {
                let ps = vec![vec![3; n], vec![8, 2]];
                assert_eq!(
                    decode(&encode(&ps, negotiated).unwrap(), negotiated).unwrap(),
                    ps
                );
            }
        }
    }
    #[test]
    fn rejects_bad_batches() {
        for b in [
            &[0xfe, 255, 1][..],
            &[0xfe, 255, 0],
            &[0xfe, 255, 255, 255, 255, 255, 31],
            &[0xfe, 4],
        ] {
            assert!(decode(b, true).is_err());
        }
        assert!(decode(&encode(&[vec![1; LIMIT]], true).unwrap(), true).is_err());
    }
    #[test]
    fn signed_numbers() {
        for x in [i32::MIN, -100, -1, 0, 1, 100, i32::MAX] {
            let mut b = Buf::default();
            b.i(x);
            assert_eq!(Reader(&b.0).i().unwrap(), x);
        }
    }
}
