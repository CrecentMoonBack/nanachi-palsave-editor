//! The .sav container: a 12-byte header (24 for CNK) in front of a compressed
//! GVAS payload. PlZ and CNK are zlib; PlM is Oodle Kraken, which needs the
//! native codec `nanachi_ooz.dll` built by third_party/oodle/build.sh.
//!
//! Re-compression is not byte-identical to the game's (ooz is not RAD's
//! encoder). Verify edits by entity counts, never by file size.

use anyhow::{anyhow, bail, Context, Result};
use std::io::{Read, Write};
use std::path::PathBuf;
use std::sync::OnceLock;

/// The container kind, stored as the ASCII digit at offset 11.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SaveType {
    Cnk,
    Plm,
    Plz,
}

impl SaveType {
    pub fn name(self) -> &'static str {
        match self {
            SaveType::Cnk => "CNK",
            SaveType::Plm => "PlM",
            SaveType::Plz => "PlZ",
        }
    }
    fn byte(self) -> u8 {
        match self {
            SaveType::Cnk => b'0',
            SaveType::Plm => b'1',
            SaveType::Plz => b'2',
        }
    }
}

/// Turns a whole .sav file into raw GVAS bytes.
pub fn decompress(data: &[u8]) -> Result<(Vec<u8>, SaveType)> {
    let field = |at: usize| -> Result<(usize, usize, [u8; 3], u8)> {
        let h = data
            .get(at..at + 12)
            .ok_or_else(|| anyhow!("file too small to be a save"))?;
        let u32le = |i: usize| u32::from_le_bytes(h[i..i + 4].try_into().unwrap()) as usize;
        Ok((u32le(0), u32le(4), h[8..11].try_into().unwrap(), h[11]))
    };
    let (mut ulen, mut clen, mut magic, mut ty) = field(0)?;
    let mut off = 12;
    // CNK nests a second header right after the first.
    if &magic == b"CNK" {
        (ulen, clen, magic, ty) = field(12)?;
        off = 24;
    }
    if !matches!(&magic, b"PlZ" | b"PlM" | b"CNK") {
        bail!("unknown magic {:?}", String::from_utf8_lossy(&magic));
    }
    let inflate = |b: &[u8]| -> Result<Vec<u8>> {
        let mut out = Vec::with_capacity(ulen);
        flate2::read::ZlibDecoder::new(b)
            .read_to_end(&mut out)
            .context("zlib")?;
        Ok(out)
    };
    let payload = || {
        data.get(off..off + clen)
            .ok_or_else(|| anyhow!("payload truncated: header claims {clen} bytes"))
    };

    let (out, st) = match (&magic, ty) {
        (b"PlM", _) => (kraken_decompress(payload()?, ulen)?, SaveType::Plm),
        // 0x32 is zlib twice, and clen counts the *inner* stream, so the outer
        // one is simply the rest of the file.
        (_, b'2') => {
            let inner = inflate(&data[off..])?;
            if inner.len() != clen {
                bail!(
                    "inner zlib stream is {} bytes, header said {clen}",
                    inner.len()
                );
            }
            (inflate(&inner)?, SaveType::Plz)
        }
        (_, b'0' | b'1') => (inflate(payload()?)?, SaveType::Cnk),
        _ => bail!("unknown save type 0x{ty:02x}"),
    };
    if out.len() != ulen {
        bail!("decompressed {} bytes, header said {ulen}", out.len());
    }
    Ok((out, st))
}

fn deflate(b: &[u8]) -> Result<Vec<u8>> {
    let mut z = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::default());
    z.write_all(b)?;
    Ok(z.finish()?)
}

/// Packs raw GVAS bytes back into a .sav. Always the 12-byte header form.
pub fn compress(gvas: &[u8], t: SaveType) -> Result<Vec<u8>> {
    let packed = match t {
        SaveType::Plm => kraken_compress(gvas)?,
        SaveType::Plz | SaveType::Cnk => deflate(gvas)?,
    };
    // PlZ (0x32) is zlib'd a second time; the header still counts the inner stream.
    let clen = packed.len();
    let packed = if t == SaveType::Plz {
        deflate(&packed)?
    } else {
        packed
    };
    let mut out = Vec::with_capacity(12 + packed.len());
    out.extend_from_slice(&(gvas.len() as u32).to_le_bytes());
    out.extend_from_slice(&(clen as u32).to_le_bytes());
    out.extend_from_slice(match t {
        SaveType::Cnk => b"CNK",
        SaveType::Plm => b"PlM",
        SaveType::Plz => b"PlZ",
    });
    out.push(t.byte());
    out.extend_from_slice(&packed);
    Ok(out)
}

// --- native Kraken codec ---------------------------------------------------

const DLL: &str = "nanachi_ooz.dll";
const KRAKEN: i32 = 8;
const LEVEL_NORMAL: i32 = 4; // what palooz uses, and what the game's saves decode as
const DECOMPRESS_PAD: usize = 64;
const COMPRESS_PAD: usize = 65536;

type DecompressFn = unsafe extern "C" fn(*const u8, i64, *mut u8, i64) -> i64;
type CompressFn = unsafe extern "C" fn(i32, i32, *const u8, i64, *mut u8, i64) -> i64;

struct Codec {
    _lib: libloading::Library,
    decompress: DecompressFn,
    compress: CompressFn,
}

/// Reports whether the native codec loads, so the UI can say so up front.
pub fn available() -> Result<()> {
    codec().map(|_| ())
}

fn codec() -> Result<&'static Codec> {
    static CODEC: OnceLock<Result<Codec, String>> = OnceLock::new();
    CODEC.get_or_init(load).as_ref().map_err(|e| anyhow!("{e}"))
}

/// Beside the executable (a release), then the working tree (dev and tests).
fn load() -> Result<Codec, String> {
    let beside_exe = std::env::current_exe()
        .ok()
        .and_then(|p| Some(p.parent()?.join(DLL)));
    let path = [
        beside_exe,
        Some(PathBuf::from(DLL)),
        Some(PathBuf::from("third_party/oodle").join(DLL)),
    ]
    .into_iter()
    .flatten()
    .find(|p| p.exists())
    .ok_or_else(|| format!("{DLL} 를 찾을 수 없습니다 (third_party/oodle/build.sh 로 빌드)"))?;
    let err = |e: libloading::Error| format!("{}: {e}", path.display());
    // SAFETY: the signatures match shim.cpp's exports.
    unsafe {
        let lib = libloading::Library::new(&path).map_err(err)?;
        let decompress = *lib
            .get::<DecompressFn>(b"NanachiOozDecompress\0")
            .map_err(err)?;
        let compress = *lib
            .get::<CompressFn>(b"NanachiOozCompress\0")
            .map_err(err)?;
        Ok(Codec {
            _lib: lib,
            decompress,
            compress,
        })
    }
}

/// Any Oodle codec (ooz reads which one from the stream), not only Kraken.
pub(crate) fn kraken_decompress(src: &[u8], ulen: usize) -> Result<Vec<u8>> {
    let c = codec()?;
    if src.is_empty() || ulen == 0 {
        bail!("nothing to decompress");
    }
    let mut dst = vec![0u8; ulen + DECOMPRESS_PAD];
    // SAFETY: dst has the ulen + padding the decoder requires.
    let n = unsafe {
        (c.decompress)(
            src.as_ptr(),
            src.len() as i64,
            dst.as_mut_ptr(),
            ulen as i64,
        )
    };
    if n != ulen as i64 {
        bail!("oodle decompress failed (returned {n}, want {ulen})");
    }
    dst.truncate(ulen);
    Ok(dst)
}

fn kraken_compress(src: &[u8]) -> Result<Vec<u8>> {
    let c = codec()?;
    if src.is_empty() {
        bail!("nothing to compress");
    }
    let mut dst = vec![0u8; src.len() + COMPRESS_PAD];
    // SAFETY: dst is src + the padding the encoder requires.
    let n = unsafe {
        (c.compress)(
            KRAKEN,
            LEVEL_NORMAL,
            src.as_ptr(),
            src.len() as i64,
            dst.as_mut_ptr(),
            dst.len() as i64,
        )
    };
    if n < 0 || n as usize > dst.len() {
        bail!("oodle compress failed (returned {n})");
    }
    dst.truncate(n as usize);
    Ok(dst)
}
