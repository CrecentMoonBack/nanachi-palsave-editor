//! User-supplied artwork beside the executable. None ships with the project;
//! without it the UI falls back to text names.

use anyhow::{anyhow, bail, Result};
use std::path::{Path, PathBuf};

const EXTS: [&str; 2] = ["webp", "png"];

fn ext_ok(p: &Path) -> bool {
    p.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| EXTS.contains(&e.to_ascii_lowercase().as_str()))
}

pub fn dir() -> Option<PathBuf> {
    let exe = std::env::current_exe()
        .ok()
        .and_then(|e| e.parent().map(Path::to_path_buf));
    let cwd = std::env::current_dir().ok();
    let rel = Path::new("assets").join("icons");
    let mut c = vec![];
    if let Some(d) = exe {
        c.push(d.join(&rel));
        c.push(d.join("icons"));
    }
    if let Some(d) = cwd {
        c.push(d.join(&rel));
        c.push(d.join("..").join("..").join(&rel));
    }
    c.into_iter().find(|p| p.is_dir())
}

/// Where new artwork goes: beside the executable, as dir() looks there first.
fn target() -> Result<PathBuf> {
    let exe = std::env::current_exe()?;
    let d = exe
        .parent()
        .ok_or_else(|| anyhow!("실행 파일 위치를 모릅니다"))?
        .join("assets")
        .join("icons");
    std::fs::create_dir_all(&d)?;
    Ok(d)
}

/// Pal and item icons straight from the user's own game install, as PNG.
/// `game` may be the install folder, its Paks folder, or the .pak itself.
pub fn extract_from_game(game: &Path) -> Result<usize> {
    let pak = [
        game.to_path_buf(),
        game.join("Pal-Windows.pak"),
        game.join("Pal")
            .join("Content")
            .join("Paks")
            .join("Pal-Windows.pak"),
    ]
    .into_iter()
    .find(|p| p.is_file())
    .ok_or_else(|| {
        anyhow!(
            "{} 에서 Pal-Windows.pak 을 찾지 못했습니다. 팰월드 설치 폴더를 고르세요",
            game.display()
        )
    })?;
    let mut pak = crate::pak::Pak::open(&pak)?;
    let to = target()?;
    let wanted: Vec<(String, u64)> = pak
        .files
        .iter()
        .filter(|(p, _)| {
            (p.contains("/Texture/PalIcon/") || p.contains("/InventoryItemIcon/Texture/"))
                && p.ends_with(".uexp")
        })
        .cloned()
        .collect();
    let mut n = 0;
    for (path, off) in wanted {
        let Some((w, h, px)) = crate::pak::texture_rgba(&pak.read(off)?) else {
            continue;
        };
        let stem = path
            .rsplit('/')
            .next()
            .unwrap_or_default()
            .trim_end_matches(".uexp")
            .to_lowercase();
        // A bare file name only: nothing from the pak may write outside the folder.
        if stem.is_empty() || stem.starts_with('.') || stem.contains(['\\', ':']) {
            continue;
        }
        std::fs::write(to.join(format!("{stem}.png")), crate::pak::png(w, h, &px))?;
        n += 1;
    }
    if n == 0 {
        bail!("아이콘을 하나도 꺼내지 못했습니다");
    }
    Ok(n)
}

/// The same artwork as scripts/fetch-icons.sh: palworld-save-pal's public
/// repository, one directory of it, via the user's git.
pub fn fetch_upstream() -> Result<usize> {
    const REPO: &str = "https://github.com/oMaN-Rod/palworld-save-pal.git";
    const DIR: &str = "ui/src/lib/assets/img";
    let tmp = std::env::temp_dir().join(format!("nanachi-icons-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    let git = |args: &[&str]| -> Result<()> {
        let ok = std::process::Command::new("git")
            .args(args)
            .status()
            .map_err(|_| anyhow!("git 이 설치되어 있지 않습니다. git 을 설치하거나 '게임 폴더 고르고 꺼내기'를 쓰세요"))?
            .success();
        if !ok {
            bail!("git {} 실패", args[0]);
        }
        Ok(())
    };
    let t = tmp.to_string_lossy().to_string();
    let result = (|| {
        git(&[
            "clone",
            "--quiet",
            "--depth",
            "1",
            "--filter=blob:none",
            "--sparse",
            REPO,
            &t,
        ])?;
        git(&["-C", &t, "sparse-checkout", "set", "--no-cone", DIR])?;
        let to = target()?;
        let mut n = 0;
        for e in std::fs::read_dir(tmp.join(DIR))?.flatten() {
            let p = e.path();
            if p.extension().is_some_and(|x| x == "webp") {
                std::fs::copy(&p, to.join(e.file_name()))?;
                n += 1;
            }
        }
        if n == 0 {
            bail!("받은 아이콘이 없습니다. 저장소 구조가 바뀌었을 수 있습니다");
        }
        Ok(n)
    })();
    let _ = std::fs::remove_dir_all(&tmp);
    result
}

pub fn count() -> usize {
    let Some(d) = dir() else { return 0 };
    std::fs::read_dir(d).map_or(0, |r| {
        r.flatten()
            .filter(|e| e.path().is_file() && ext_ok(&e.path()))
            .count()
    })
}

/// A bare file name inside the icon folder, or None. The name comes from the
/// webview, so anything that could leave the folder is refused.
pub fn resolve(name: &str) -> Option<PathBuf> {
    if name.is_empty()
        || name.contains(['/', '\\', ':'])
        || name.starts_with('.')
        || !ext_ok(Path::new(name))
    {
        return None;
    }
    let full = dir()?.join(name);
    full.is_file().then_some(full)
}

pub fn has(name: &str) -> bool {
    resolve(name).is_some()
}

pub fn content_type(p: &Path) -> &'static str {
    if p.extension().is_some_and(|e| e.eq_ignore_ascii_case("png")) {
        "image/png"
    } else {
        "image/webp"
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn refuses_escapes() {
        for bad in ["../x.webp", "a\\b.webp", "C:x.webp", ".x.webp", "x.exe", ""] {
            assert!(super::resolve(bad).is_none(), "{bad}");
        }
    }
}
