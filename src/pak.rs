//! Just enough of an Unreal pak (v11, the version Palworld ships) to pull the
//! icon textures out of the user's own game install, plus DXT -> PNG. The
//! artwork never enters this repository: it is read from the game the user
//! already has, onto their own disk.

use anyhow::{anyhow, bail, Context, Result};
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

const MAGIC: u32 = 0x5A6F_12E1;
const FOOTER: u64 = 16 + 1 + 4 + 4 + 8 + 8 + 20 + 5 * 32;

struct Cur<'a>(&'a [u8], usize);

impl Cur<'_> {
    fn take(&mut self, n: usize) -> Result<&[u8]> {
        let s = self
            .0
            .get(self.1..self.1 + n)
            .ok_or_else(|| anyhow!("pak 인덱스가 잘렸습니다"))?;
        self.1 += n;
        Ok(s)
    }
    fn u32(&mut self) -> Result<u32> {
        Ok(u32::from_le_bytes(self.take(4)?.try_into()?))
    }
    fn u64(&mut self) -> Result<u64> {
        Ok(u64::from_le_bytes(self.take(8)?.try_into()?))
    }
    fn fstring(&mut self) -> Result<String> {
        let n = self.u32()? as i32;
        Ok(if n < 0 {
            let b = self.take(-n as usize * 2)?;
            let u: Vec<u16> = b
                .chunks(2)
                .map(|c| u16::from_le_bytes([c[0], c[1]]))
                .collect();
            String::from_utf16_lossy(&u)
                .trim_end_matches('\0')
                .to_string()
        } else {
            String::from_utf8_lossy(self.take(n as usize)?)
                .trim_end_matches('\0')
                .to_string()
        })
    }
}

pub struct Pak {
    f: File,
    methods: Vec<String>,
    /// (full path, entry offset in the pak)
    pub files: Vec<(String, u64)>,
}

/// Bounds-checked against the file before allocating: a damaged pak must
/// give an error, not a multi-gigabyte allocation.
fn read_at(f: &mut File, at: u64, n: usize) -> Result<Vec<u8>> {
    let len = f.metadata()?.len();
    if at.checked_add(n as u64).is_none_or(|end| end > len) || n > 1 << 28 {
        bail!("게임 파일을 읽다가 범위를 벗어났습니다. 파일이 손상됐을 수 있으니 스팀에서 파일 무결성 검사를 해 보세요");
    }
    let mut b = vec![0; n];
    f.seek(SeekFrom::Start(at))?;
    f.read_exact(&mut b)?;
    Ok(b)
}

impl Pak {
    pub fn open(path: &Path) -> Result<Pak> {
        let mut f =
            File::open(path).with_context(|| format!("{} 를 열 수 없습니다", path.display()))?;
        let len = f.metadata()?.len();
        let foot = read_at(
            &mut f,
            len.checked_sub(FOOTER)
                .ok_or_else(|| anyhow!("pak 이 아닙니다"))?,
            FOOTER as usize,
        )?;
        let mut c = Cur(&foot, 16);
        let encrypted = c.take(1)?[0] != 0;
        if c.u32()? != MAGIC || c.u32()? != 11 {
            bail!("지원하지 않는 pak 형식입니다 (v11 만 읽습니다)");
        }
        if encrypted {
            bail!("암호화된 pak 입니다");
        }
        let (at, size) = (c.u64()?, c.u64()?);
        c.take(20)?;
        let methods = (0..5)
            .map(|_| {
                Ok(String::from_utf8_lossy(c.take(32)?)
                    .trim_end_matches('\0')
                    .to_string())
            })
            .collect::<Result<_>>()?;
        let index = read_at(&mut f, at, size as usize)?;
        let mut c = Cur(&index, 0);
        let mount = c.fstring()?;
        c.u32()?;
        c.u64()?;
        if c.u32()? != 0 {
            c.take(8 + 8 + 20)?;
        }
        if c.u32()? == 0 {
            bail!("pak 에 디렉터리 인덱스가 없습니다");
        }
        let (dir_at, dir_size) = (c.u64()?, c.u64()?);
        c.take(20)?;
        let n = c.u32()? as usize;
        let encoded = c.take(n)?.to_vec();
        let dirs = read_at(&mut f, dir_at, dir_size as usize)?;
        let mut d = Cur(&dirs, 0);
        let mut files = vec![];
        for _ in 0..d.u32()? {
            let dir = d.fstring()?;
            for _ in 0..d.u32()? {
                let name = d.fstring()?;
                let at = d.u32()? as usize;
                // The encoded entry: flag bits, then the offset (32-bit when bit 31 says so).
                let mut e = Cur(&encoded, at);
                let bits = e.u32()?;
                if bits & 0x3f == 0x3f {
                    e.u32()?;
                }
                let off = if bits & (1 << 31) != 0 {
                    e.u32()? as u64
                } else {
                    e.u64()?
                };
                let full = format!("{mount}{dir}{name}").replace("../", "");
                files.push((full.trim_start_matches('/').to_string(), off));
            }
        }
        Ok(Pak { f, methods, files })
    }

    /// One file's bytes. The in-pak record repeats the entry with its blocks.
    pub fn read(&mut self, off: u64) -> Result<Vec<u8>> {
        let head = read_at(&mut self.f, off, 8 * 3 + 4 + 20 + 4)?;
        let mut c = Cur(&head, 8);
        let (size, usize_) = (c.u64()?, c.u64()? as usize);
        let method = c.u32()?;
        c.take(20)?;
        if usize_ > 1 << 26 {
            bail!("pak 항목 크기가 이상합니다");
        }
        if method == 0 {
            return read_at(&mut self.f, off + 8 * 3 + 4 + 20 + 1 + 4, usize_);
        }
        let n = c.u32()? as usize;
        let rest = read_at(&mut self.f, off + head.len() as u64, n * 16 + 1 + 4)?;
        let mut c = Cur(&rest, 0);
        let blocks: Vec<(u64, u64)> = (0..n)
            .map(|_| Ok((c.u64()?, c.u64()?)))
            .collect::<Result<_>>()?;
        if c.take(1)?[0] != 0 {
            bail!("암호화된 항목입니다");
        }
        let block = c.u32()? as usize;
        let name = self
            .methods
            .get(method as usize - 1)
            .cloned()
            .unwrap_or_default();
        let _ = size;
        if block == 0 {
            bail!("pak 항목 크기가 이상합니다");
        }
        let mut out = Vec::with_capacity(usize_);
        for (s, e) in blocks {
            if e < s || out.len() >= usize_ {
                bail!("pak 블록이 이상합니다");
            }
            let raw = read_at(&mut self.f, off + s, (e - s) as usize)?;
            let want = block.min(usize_ - out.len());
            let before = out.len();
            match name.as_str() {
                "Oodle" => out.extend(crate::oodle::kraken_decompress(&raw, want)?),
                "Zlib" => {
                    flate2::read::ZlibDecoder::new(&raw[..])
                        .take(want as u64 + 1)
                        .read_to_end(&mut out)?;
                }
                m => bail!("모르는 압축 방식 {m}"),
            }
            if out.len() - before != want {
                bail!("pak 블록 크기가 맞지 않습니다");
            }
        }
        if out.len() != usize_ {
            bail!("pak 항목 크기가 맞지 않습니다");
        }
        Ok(out)
    }
}

/// The first mip of a cooked Texture2D (.uexp) as RGBA, for the formats UI
/// icons use. None for anything else.
pub fn texture_rgba(b: &[u8]) -> Option<(u32, u32, Vec<u8>)> {
    let (fmt, i) = ["PF_DXT5", "PF_DXT1", "PF_B8G8R8A8"]
        .iter()
        .find_map(|f| Some((*f, b.windows(f.len()).position(|w| w == f.as_bytes())?)))?;
    let i32_at = |at: usize| Some(i32::from_le_bytes(b.get(at..at + 4)?.try_into().ok()?));
    let (w, h) = (i32_at(i - 16)? as u32, i32_at(i - 12)? as u32);
    let e = i + fmt.len() + 1;
    let flags = i32_at(e + 8)? as u32;
    // Bulk data header: flags, element count, size on disk, offset; 64-bit counts when flagged.
    let (count, data) = if flags & 0x2000 != 0 {
        (
            i64::from_le_bytes(b.get(e + 12..e + 20)?.try_into().ok()?) as usize,
            e + 36,
        )
    } else {
        (i32_at(e + 12)? as usize, e + 28)
    };
    let (bw, bh) = (w.div_ceil(4) as usize, h.div_ceil(4) as usize);
    let need = match fmt {
        "PF_DXT5" => bw * bh * 16,
        "PF_DXT1" => bw * bh * 8,
        _ => (w * h * 4) as usize,
    };
    if count != need || w == 0 || h == 0 {
        return None;
    }
    let src = b.get(data..data + need)?;
    if fmt == "PF_B8G8R8A8" {
        let px = src
            .chunks(4)
            .flat_map(|p| [p[2], p[1], p[0], p[3]])
            .collect();
        return Some((w, h, px));
    }
    let mut px = vec![0u8; (w * h * 4) as usize];
    let step = if fmt == "PF_DXT5" { 16 } else { 8 };
    for (k, blk) in src.chunks(step).enumerate() {
        let (bx, by) = ((k % bw) * 4, (k / bw) * 4);
        let (alpha, color) = if step == 16 {
            (Some(&blk[..8]), &blk[8..])
        } else {
            (None, blk)
        };
        let c = |v: u16| {
            let (r, g, b) = ((v >> 11) & 31, (v >> 5) & 63, v & 31);
            [
                (r * 255 / 31) as u8,
                (g * 255 / 63) as u8,
                (b * 255 / 31) as u8,
                255,
            ]
        };
        let (c0, c1) = (
            u16::from_le_bytes([color[0], color[1]]),
            u16::from_le_bytes([color[2], color[3]]),
        );
        let (p0, p1) = (c(c0), c(c1));
        let mix = |a: u8, b: u8, x: u16, y: u16, d: u16| ((a as u16 * x + b as u16 * y) / d) as u8;
        let four = c0 > c1 || alpha.is_some();
        let pal: [[u8; 4]; 4] = [
            p0,
            p1,
            if four {
                [0, 1, 2]
                    .map(|j| mix(p0[j], p1[j], 2, 1, 3))
                    .into_iter()
                    .chain([255])
                    .collect::<Vec<_>>()
                    .try_into()
                    .ok()?
            } else {
                [0, 1, 2]
                    .map(|j| mix(p0[j], p1[j], 1, 1, 2))
                    .into_iter()
                    .chain([255])
                    .collect::<Vec<_>>()
                    .try_into()
                    .ok()?
            },
            if four {
                [0, 1, 2]
                    .map(|j| mix(p0[j], p1[j], 1, 2, 3))
                    .into_iter()
                    .chain([255])
                    .collect::<Vec<_>>()
                    .try_into()
                    .ok()?
            } else {
                [0, 0, 0, 0]
            },
        ];
        let idx = u32::from_le_bytes(color[4..8].try_into().ok()?);
        let alphas = alpha.map(|a| {
            let (a0, a1) = (a[0] as u16, a[1] as u16);
            let mut t = [a0, a1, 0, 0, 0, 0, 0, 0];
            for j in 2..8 {
                t[j] = if a0 > a1 {
                    (a0 * (8 - j as u16) + a1 * (j as u16 - 1)) / 7
                } else if j < 6 {
                    (a0 * (6 - j as u16) + a1 * (j as u16 - 1)) / 5
                } else if j == 6 {
                    0
                } else {
                    255
                };
            }
            let bits = a[2..8]
                .iter()
                .rev()
                .fold(0u64, |acc, &x| acc << 8 | x as u64);
            (t, bits)
        });
        for n in 0..16 {
            let (x, y) = (bx + n % 4, by + n / 4);
            if x >= w as usize || y >= h as usize {
                continue;
            }
            let mut p = pal[((idx >> (2 * n)) & 3) as usize];
            if let Some((t, bits)) = alphas {
                p[3] = t[((bits >> (3 * n)) & 7) as usize] as u8;
            }
            let o = (y * w as usize + x) * 4;
            px[o..o + 4].copy_from_slice(&p);
        }
    }
    Some((w, h, px))
}

/// RGBA8 to a PNG file's bytes (no filtering; zlib does the work).
pub fn png(w: u32, h: u32, rgba: &[u8]) -> Vec<u8> {
    use std::io::Write;
    let mut raw = Vec::with_capacity(rgba.len() + h as usize);
    for row in rgba.chunks(w as usize * 4) {
        raw.push(0);
        raw.extend_from_slice(row);
    }
    let mut z = flate2::write::ZlibEncoder::new(vec![], flate2::Compression::default());
    z.write_all(&raw).expect("in-memory write");
    let idat = z.finish().expect("in-memory write");
    let mut out = b"\x89PNG\r\n\x1a\n".to_vec();
    let mut chunk = |ty: &[u8], data: &[u8]| {
        out.extend((data.len() as u32).to_be_bytes());
        let mut crc = flate2::Crc::new();
        crc.update(ty);
        crc.update(data);
        out.extend(ty);
        out.extend(data);
        out.extend(crc.sum().to_be_bytes());
    };
    let mut ihdr = vec![];
    ihdr.extend(w.to_be_bytes());
    ihdr.extend(h.to_be_bytes());
    ihdr.extend([8, 6, 0, 0, 0]);
    chunk(b"IHDR", &ihdr);
    chunk(b"IDAT", &idat);
    chunk(b"IEND", &[]);
    out
}

#[cfg(test)]
mod tests {
    #[test]
    fn dxt5_solid_block_decodes() {
        // One 4x4 DXT5 block: alpha 255, colour 0xF800 (red), all indices 0.
        let mut b = b"xxxxxxxxxxxx".to_vec();
        b.extend(4i32.to_le_bytes());
        b.extend(4i32.to_le_bytes());
        b.extend(1u32.to_le_bytes());
        b.extend(8i32.to_le_bytes());
        b.extend(b"PF_DXT5\0");
        b.extend([0, 0, 0, 0, 1, 0, 0, 0, 0x48, 0, 0, 0]);
        b.extend(16i32.to_le_bytes());
        b.extend(16i32.to_le_bytes());
        b.extend(0i64.to_le_bytes());
        b.extend([255, 255, 0, 0, 0, 0, 0, 0, 0x00, 0xF8, 0, 0, 0, 0, 0, 0]);
        let (w, h, px) = super::texture_rgba(&b).unwrap();
        assert_eq!((w, h), (4, 4));
        assert_eq!(&px[..4], &[255, 0, 0, 255]);
        assert!(super::png(w, h, &px).starts_with(b"\x89PNG"));
    }
}
