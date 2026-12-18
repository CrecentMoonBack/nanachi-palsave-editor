//! Command-line access to the same core the GUI uses. Every write takes a
//! timestamped backup first.

use anyhow::{anyhow, bail, Context, Result};
use nanachi::app::{read_sav, write_sav};
use nanachi::gvas::Guid;
use nanachi::palsave::{pal_exp, PlayerSave, World};
use nanachi::{oodle, paldata};
use std::collections::BTreeMap;
use std::path::Path;

const USAGE: &str = "나나치의 팰월드 세이브 에디터 (CLI)

  palsave codec
        report whether the native Oodle codec loaded
  palsave info <Level.sav>
        archive summary
  palsave players <Level.sav>
        list players with pal counts
  palsave check <Level.sav>
        report broken references and ids the tables do not know
  palsave pals <Level.sav> -owner <uid> [-species <id>]
        list a player's pals by species
  palsave set-level <Level.sav> -owner <uid> -species <id[,id]> -level <n> [-dry-run]
        set the level of every matching pal
  palsave inv <Level.sav> -player <Players/UID.sav>
        list a player's main inventory
  palsave give <Level.sav> -player <Players/UID.sav> -item <id> -count <n> [-set] [-dry-run]
        add items to the main inventory, or -set an exact count

Ids are the game's internal names. Inventory container ids live in the player
save, which is why the item commands need both files.";

/// "-name value" pairs and bare "-flag"s after the save path.
struct Flags(Vec<String>);

impl Flags {
    fn get(&self, name: &str) -> Option<&str> {
        let i = self
            .0
            .iter()
            .position(|a| a.trim_start_matches('-') == name)?;
        self.0.get(i + 1).map(String::as_str)
    }
    fn need(&self, name: &str) -> Result<&str> {
        self.get(name).ok_or_else(|| anyhow!("-{name} is required"))
    }
    fn has(&self, name: &str) -> bool {
        self.0.iter().any(|a| a.trim_start_matches('-') == name)
    }
}

fn open(path: &str) -> Result<(World, oodle::SaveType)> {
    let (raw, ty, _) = read_sav(Path::new(path))?;
    Ok((World::decode(&raw).context("decode")?, ty))
}

fn save(path: &str, world: &mut World, ty: oodle::SaveType, dry: bool) -> Result<()> {
    if dry {
        println!("dry run: nothing written");
        return Ok(());
    }
    let stamp = chrono::Local::now().format("%Y%m%d-%H%M%S").to_string();
    let backup = write_sav(Path::new(path), &world.encode(), ty, &stamp)?;
    println!("backup: {}\nwrote:  {path}", backup.display());
    Ok(())
}

fn inventory(f: &Flags) -> Result<Guid> {
    let (raw, ..) = read_sav(Path::new(f.need("player")?))?;
    PlayerSave::decode(&raw)?
        .inventory()
        .ok_or_else(|| anyhow!("player save has no main inventory container"))
}

fn run(args: &[String]) -> Result<()> {
    let Some(cmd) = args.first() else {
        println!("{USAGE}");
        return Ok(());
    };
    if cmd == "codec" {
        oodle::available()?;
        println!("oodle codec: ok");
        return Ok(());
    }
    if matches!(cmd.as_str(), "help" | "-h" | "--help") {
        println!("{USAGE}");
        return Ok(());
    }
    let path = args
        .get(1)
        .filter(|p| !p.starts_with('-'))
        .ok_or_else(|| anyhow!("expected a .sav path after {cmd}"))?;
    let f = Flags(args[2..].to_vec());
    let owner = || -> Result<Guid> { f.need("owner")?.parse().map_err(|e| anyhow!("-owner: {e}")) };

    match cmd.as_str() {
        "info" => {
            let (raw, ty, size) = read_sav(Path::new(path))?;
            let w = World::decode(&raw)?;
            let players = w.players().count();
            println!("file        {path}\nsize        {size} bytes\nformat      {}\nexpanded    {} bytes", ty.name(), raw.len());
            println!(
                "engine      {}\nplayers     {players}\npals        {}\nitem slots  {}",
                w.file.engine,
                w.chars.len() - players,
                w.item_slot_count()
            );
        }
        "icons" => {
            let n = nanachi::icons::extract_from_game(std::path::Path::new(path))?;
            println!("{n} icons extracted");
        }
        "check" => {
            let (w, _) = open(path)?;
            let mut n = 0;
            for line in w.diagnose() {
                println!("{line}");
                n += 1;
            }
            for c in w.chars.iter().filter(|c| !c.pal.is_player()) {
                for p in c.pal.problems() {
                    println!("{} ({}): {p}", c.pal.character_id(), c.instance_id);
                    n += 1;
                }
            }
            println!("{n} issue(s)");
        }
        "players" => {
            let (w, _) = open(path)?;
            println!("{:<38} {:<22} {:>6}", "UID", "NAME", "PALS");
            for p in w.players() {
                let name = Some(p.pal.nickname())
                    .filter(|n| !n.is_empty())
                    .unwrap_or("(unnamed)");
                println!(
                    "{:<38} {:<22} {:>6}",
                    p.player_uid,
                    name,
                    w.pals_owned_by(p.player_uid).count()
                );
            }
        }
        "pals" => {
            let (w, _) = open(path)?;
            let want = f.get("species").map(str::to_lowercase);
            let mut by: BTreeMap<String, (usize, i64, i64)> = BTreeMap::new();
            for c in w.pals_owned_by(owner()?) {
                let sp = c.pal.species();
                if want.as_ref().is_some_and(|s| *s != sp.to_lowercase()) {
                    continue;
                }
                let lv = c.pal.level();
                let e = by.entry(sp.into()).or_insert((0, lv, lv));
                *e = (e.0 + 1, e.1.min(lv), e.2.max(lv));
            }
            if by.is_empty() {
                println!("no matching pals");
                return Ok(());
            }
            println!("{:<30} {:>6}  LEVEL", "SPECIES", "COUNT");
            for (sp, (n, lo, hi)) in &by {
                let name = paldata::pal_name(sp).map_or(sp.clone(), |ko| format!("{sp} ({ko})"));
                let lv = if lo == hi {
                    lo.to_string()
                } else {
                    format!("{lo}-{hi}")
                };
                println!("{name:<30} {n:>6}  {lv}");
            }
            println!(
                "{:<30} {:>6}",
                "total",
                by.values().map(|v| v.0).sum::<usize>()
            );
        }
        "set-level" => {
            let level: i64 = f.need("level")?.parse()?;
            let want: Vec<String> = f
                .need("species")?
                .split(',')
                .map(|s| s.trim().to_lowercase())
                .filter(|s| !s.is_empty())
                .collect();
            let exp = pal_exp(level)
                .ok_or_else(|| anyhow!("no experience value known for level {level}"))?;
            let owner = owner()?;
            let (mut w, ty) = open(path)?;
            let mut changed: BTreeMap<String, usize> = BTreeMap::new();
            for c in w
                .chars
                .iter_mut()
                .filter(|c| !c.pal.is_player() && c.pal.owner() == Some(owner))
            {
                if want.contains(&c.pal.species().to_lowercase()) {
                    c.pal.set_level_and_exp(level, exp)?;
                    *changed.entry(c.pal.species().into()).or_default() += 1;
                }
            }
            if changed.is_empty() {
                println!("no matching pals; nothing to do");
                return Ok(());
            }
            for (sp, n) in &changed {
                println!("  {sp:<28} {n:>4} -> level {level}");
            }
            save(path, &mut w, ty, f.has("dry-run"))?;
        }
        "inv" => {
            let cid = inventory(&f)?;
            let (w, _) = open(path)?;
            let items = w.container_items(cid);
            println!(
                "container {cid}, {} occupied slots\n\n{:>5}  {:<36} {:>10}",
                items.len(),
                "SLOT",
                "ITEM",
                "COUNT"
            );
            for s in items {
                println!("{:>5}  {:<36} {:>10}", s.index, s.static_id.value, s.count);
            }
        }
        "give" => {
            let item = f.need("item")?;
            let count: i32 = f.need("count")?.parse()?;
            let cid = inventory(&f)?;
            let (mut w, ty) = open(path)?;
            if f.has("set") {
                w.set_item_count(cid, item, count)?;
                println!("  {item} set to {count}");
            } else {
                if count <= 0 {
                    bail!("-count must be positive");
                }
                let max = paldata::item(item).map_or(0, |i| i.max_stack_count as i32);
                let slot = w.give_item(cid, item, count, max)?;
                println!("  {item} +{count} -> slot {slot}");
            }
            save(path, &mut w, ty, f.has("dry-run"))?;
        }
        _ => bail!("unknown command {cmd:?} (try: palsave help)"),
    }
    Ok(())
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if let Err(e) = run(&args) {
        eprintln!("error: {e:#}");
        std::process::exit(1);
    }
}
