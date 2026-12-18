//! Named passive / skill sets, kept outside any save in the user's config dir.
//! The file format is shared with the Go builds, so existing presets carry over.

use anyhow::{bail, Context, Result};
use chrono::{DateTime, FixedOffset, Local};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

pub const MAX_PRESETS: usize = 100;

#[derive(Serialize, Deserialize, Clone)]
pub struct Preset {
    pub name: String,
    pub ids: Vec<String>,
    pub updated: DateTime<FixedOffset>,
}

pub struct Store {
    path: PathBuf,
    list: Option<Vec<Preset>>,
}

impl Store {
    pub fn new(file: &str) -> Store {
        let dir = std::env::var_os("APPDATA").map(PathBuf::from).or_else(|| {
            std::env::var_os("XDG_CONFIG_HOME")
                .map(PathBuf::from)
                .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))
        });
        let path = dir.map_or_else(
            || PathBuf::from(file),
            |d| d.join("NanachiPalSaveEditor").join(file),
        );
        Store { path, list: None }
    }

    /// A corrupt file is moved aside rather than overwritten, so presets
    /// worth recovering by hand are not lost.
    fn load(&mut self) -> Result<&mut Vec<Preset>> {
        if self.list.is_none() {
            let list = match std::fs::read(&self.path) {
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => vec![],
                Err(e) => return Err(e).context("프리셋을 읽지 못했습니다"),
                Ok(b) => match serde_json::from_slice(&b) {
                    Ok(l) => l,
                    Err(e) => {
                        let bad = self.path.with_extension("json.broken");
                        let _ = std::fs::rename(&self.path, &bad);
                        self.list = Some(vec![]);
                        bail!(
                            "프리셋 파일이 손상되어 {} 로 옮겼습니다: {e}",
                            bad.display()
                        );
                    }
                },
            };
            self.list = Some(list);
        }
        Ok(self.list.as_mut().unwrap())
    }

    fn save(&mut self) -> Result<()> {
        let body = serde_json::to_vec_pretty(self.list.as_ref().unwrap())?;
        std::fs::create_dir_all(self.path.parent().unwrap_or(".".as_ref()))?;
        let tmp = self.path.with_extension("json.tmp");
        std::fs::write(&tmp, body)?;
        std::fs::rename(tmp, &self.path)?;
        Ok(())
    }

    /// Most recently updated first.
    pub fn all(&mut self) -> Result<Vec<Preset>> {
        let mut out = self.load()?.clone();
        out.sort_by(|a, b| b.updated.cmp(&a.updated));
        Ok(out)
    }

    pub fn find(&mut self, name: &str) -> Result<Preset> {
        let hit = self
            .load()?
            .iter()
            .find(|p| p.name.eq_ignore_ascii_case(name))
            .cloned();
        hit.with_context(|| format!("그런 이름의 프리셋이 없습니다: {name}"))
    }

    /// Replaces a preset of the same name (case-insensitive).
    pub fn put(&mut self, name: &str, ids: Vec<String>) -> Result<()> {
        let now = Local::now().fixed_offset();
        let list = self.load()?;
        let full = list.len() >= MAX_PRESETS;
        match list.iter_mut().find(|p| p.name.eq_ignore_ascii_case(name)) {
            Some(p) => {
                p.ids = ids;
                p.updated = now;
            }
            None if full => bail!("프리셋은 최대 {MAX_PRESETS}개까지입니다"),
            None => list.push(Preset {
                name: name.into(),
                ids,
                updated: now,
            }),
        }
        self.save()
    }

    pub fn remove(&mut self, name: &str) -> Result<()> {
        let list = self.load()?;
        let i = list.iter().position(|p| p.name.eq_ignore_ascii_case(name));
        let Some(i) = i else {
            bail!("그런 이름의 프리셋이 없습니다: {name}")
        };
        list.remove(i);
        self.save()
    }
}
