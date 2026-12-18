//! The GUI's command surface, independent of the window toolkit: the Tauri
//! shell forwards `call(method, args)` here. Every method is safe before a
//! save is open: a UI calls them in whatever order the user clicks.

use crate::gvas::{self, Guid, Property};
use crate::oodle::{self, SaveType};
use crate::palsave::{self as ps, DpsStore, Pal, PlayerSave, World};
use crate::{icons, paldata, presets};
use anyhow::{anyhow, bail, Context, Result};
use serde::de::DeserializeOwned;
use serde::Serialize;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

/// A side file (player save or restoration storage). Written only when
/// edited: even a byte-identical rewrite replaces a file the game owns.
struct Side<T> {
    path: PathBuf,
    data: T,
    dirty: bool,
}

struct Open {
    path: PathBuf,
    ty: SaveType,
    world: World,
    players: HashMap<Guid, Side<PlayerSave>>,
    dps: HashMap<Guid, Side<DpsStore>>,
    /// WorldOption.sav beside Level.sav, when the world has one.
    options: Option<Side<gvas::File>>,
    /// Player saves of deleted players: moved aside as backups on save.
    retired: Vec<PathBuf>,
}

pub struct App {
    save: Option<Open>,
    /// Another world opened read-only to import pals from.
    foreign: Option<World>,
    passive_presets: presets::Store,
    skill_presets: presets::Store,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct PassiveInfo {
    id: String,
    name: String,
    name_en: String,
    desc: String,
    rank: i64,
    /// False for an id the table lacks; shown raw rather than dropped, since
    /// dropping it would lose it on the next write.
    known: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct SkillInfo {
    id: String,
    name: String,
    name_en: String,
    element: String,
    #[serde(rename = "type")]
    kind: String,
    power: i64,
    unique: bool,
    known: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct WorkInfo {
    id: &'static str,
    name: &'static str,
    /// What books added (what the save stores); `base` is the species'
    /// innate rank. How they combine is unconfirmed, so both are shown.
    bonus: i64,
    base: i64,
    has_any: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct PalInfo {
    instance_id: String,
    species_id: String,
    name: String,
    nickname: String,
    is_boss: bool,
    gender: String,
    icon: String,
    awakened: bool,
    level: i64,
    exp: i64,
    rank: i64,
    talent_hp: i64,
    talent_melee: i64,
    talent_shot: i64,
    talent_defense: i64,
    soul_attack: i64,
    soul_defence: i64,
    soul_craft_speed: i64,
    soul_hp: i64,
    friendship: i64,
    /// "box", "party", "base", "dps" or "" when no slot is recorded.
    location: &'static str,
    /// 1-based camp number, 0 when not at a camp.
    camp: usize,
    passives: Vec<PassiveInfo>,
    skills: Vec<SkillInfo>,
    work: Vec<WorkInfo>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ItemInfo {
    slot: i32,
    item_id: String,
    name: String,
    count: i32,
    icon: String,
}

#[derive(Serialize)]
struct Choice {
    id: String,
    name: String,
    icon: String,
}

#[derive(Serialize)]
struct PalChoice {
    id: String,
    name: String,
    icon: String,
    /// pal | boss | predator | gym | npc: the picker's category filter.
    kind: &'static str,
    elements: Vec<String>,
    partner: String,
}

fn pal_kind(p: &paldata::Pal) -> &'static str {
    let id = p.id.to_ascii_lowercase();
    if id.starts_with("gym_") {
        "gym"
    } else if id.starts_with("predator_") {
        "predator"
    } else if !p.is_pal {
        "npc"
    } else if id.starts_with("boss_")
        || id.starts_with("raid_")
        || p.is_tower_boss
        || p.is_raid_boss
    {
        "boss"
    } else {
        "pal"
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct StatInfo {
    key: String,
    name: String,
    value: i64,
    known: bool,
}

fn describe_passive(id: &str) -> PassiveInfo {
    match paldata::passive(id) {
        Some(p) => PassiveInfo {
            id: id.into(),
            name: if p.name_ko.is_empty() {
                id.into()
            } else {
                p.name_ko.clone()
            },
            name_en: p.name_en.clone(),
            desc: p.desc_ko.clone(),
            rank: p.rank,
            known: true,
        },
        None => PassiveInfo {
            id: id.into(),
            name: id.into(),
            name_en: "".into(),
            desc: "".into(),
            rank: 0,
            known: false,
        },
    }
}

fn describe_skill(id: &str) -> SkillInfo {
    let s = paldata::skill(id);
    SkillInfo {
        id: id.into(),
        name: s
            .map(|s| s.name_ko.as_str())
            .filter(|n| !n.is_empty())
            .unwrap_or(id)
            .into(),
        name_en: s.map_or("".into(), |s| s.name_en.clone()),
        element: s.map_or("".into(), |s| s.element.clone()),
        kind: s.map_or("".into(), |s| s.kind.clone()),
        power: s.map_or(0, |s| s.power),
        unique: s.is_some_and(|s| s.unique),
        known: s.is_some(),
    }
}

/// Korean labels, game defaults and the few published ranges for WorldOption.sav.
fn option_names() -> Value {
    serde_json::from_str(include_str!("../data/world_options.json")).expect("embedded json")
}

/// Published range if any; otherwise just "not below zero" (or -1 where the
/// game's default is -1, meaning unlimited).
fn option_range(names: &Value, key: &str) -> (f64, Option<f64>) {
    let r = &names["ranges"][key];
    match (r[0].as_f64(), r[1].as_f64()) {
        (Some(lo), hi) => (lo, hi),
        _ => (
            names["defaults"][key]
                .as_f64()
                .filter(|d| *d < 0.0)
                .map_or(0.0, |_| -1.0),
            None,
        ),
    }
}

/// The fetched artwork is .webp, the game-extracted one .png; same stems.
fn first_icon(names: impl IntoIterator<Item = String>) -> String {
    names
        .into_iter()
        .flat_map(|f| [f.replace(".webp", ".png"), f])
        .find(|f| icons::has(f))
        .unwrap_or_default()
}

fn pal_icon(species: &str) -> String {
    first_icon(paldata::pal_icon_candidates(species))
}

fn item_icon(id: &str) -> String {
    first_icon(paldata::item_icon(id))
}

/// Every job in the game's order, so the list does not reshuffle between
/// pals; a book can grant a job the species has no talent for.
fn describe_work(species: &str, bonuses: &[(String, i64)]) -> Vec<WorkInfo> {
    let base = paldata::base_work(species);
    paldata::WORK
        .iter()
        .map(|&(id, name)| {
            let bonus = bonuses.iter().find(|(j, _)| j == id).map_or(0, |b| b.1);
            let base = base.and_then(|b| b.get(id)).copied().unwrap_or(0);
            WorkInfo {
                id,
                name,
                bonus,
                base,
                has_any: bonus > 0 || base > 0,
            }
        })
        .collect()
}

fn describe_pal(instance: Guid, p: &Pal, location: &'static str) -> PalInfo {
    let species = p.species();
    PalInfo {
        instance_id: instance.to_string(),
        species_id: species.into(),
        name: paldata::pal_name(species).unwrap_or(species).into(),
        nickname: p.nickname().into(),
        is_boss: p.is_boss(),
        gender: p.gender().into(),
        icon: pal_icon(species),
        awakened: p.is_awakened(),
        level: p.level(),
        exp: p.exp(),
        rank: p.rank(),
        talent_hp: p.stat("Talent_HP"),
        talent_melee: p.stat("Talent_Melee"),
        talent_shot: p.stat("Talent_Shot"),
        talent_defense: p.stat("Talent_Defense"),
        soul_attack: p.stat("Rank_Attack"),
        soul_defence: p.stat("Rank_Defence"),
        soul_craft_speed: p.stat("Rank_CraftSpeed"),
        soul_hp: p.stat("Rank_HP"),
        friendship: p.friendship(),
        location,
        camp: 0,
        passives: p.passives().iter().map(|id| describe_passive(id)).collect(),
        skills: p.equip_waza().iter().map(|id| describe_skill(id)).collect(),
        work: describe_work(species, &p.work_bonuses()),
    }
}

/// The game drops an id it does not know, so a typo would look applied and
/// quietly cost a slot: refuse unknown and duplicate ids up front.
fn validate_ids(ids: &[String], max: usize, what: &str, known: fn(&str) -> bool) -> Result<()> {
    if ids.len() > max {
        bail!("{what}은(는) 최대 {max}개까지입니다 ({}개 요청)", ids.len());
    }
    for (i, id) in ids.iter().enumerate() {
        if ids[..i].contains(id) {
            bail!("{what}이(가) 중복됩니다: {id}");
        }
        if !known(id) {
            bail!("알 수 없는 {what}입니다: {id}");
        }
    }
    Ok(())
}

/// Upper bound for repeat actions (clone N), so a typo cannot flood a palbox.
const MAX_BATCH: i64 = 100;

fn option_settings(f: &gvas::File) -> Option<&gvas::Properties> {
    f.root.props("OptionWorldData")?.props("Settings")
}

fn option_settings_mut(f: &mut gvas::File) -> Option<&mut gvas::Properties> {
    f.root.props_mut("OptionWorldData")?.props_mut("Settings")
}

fn validate_passives(ids: &[String]) -> Result<()> {
    validate_ids(ids, ps::MAX_PASSIVES, "패시브", |id| {
        paldata::passive(id).is_some()
    })
}

fn validate_skills(ids: &[String]) -> Result<()> {
    validate_ids(ids, ps::MAX_EQUIP_WAZA, "액티브 스킬", |id| {
        paldata::skill(id).is_some()
    })
}

fn preset_name(name: &str) -> Result<String> {
    let name = name.trim();
    if name.is_empty() {
        bail!("프리셋 이름을 입력하세요");
    }
    if name.chars().count() > 40 {
        bail!("프리셋 이름이 너무 깁니다 (최대 40자)");
    }
    Ok(name.into())
}

/// Weapons and armour share a name across grades; the trailing _2.._5 tells them apart.
fn item_grade(id: &str) -> Option<u32> {
    let b = id.as_bytes();
    (b.len() >= 2 && b[b.len() - 2] == b'_' && (b'2'..=b'5').contains(&b[b.len() - 1]))
        .then(|| (b[b.len() - 1] - b'0') as u32)
}

pub fn read_sav(path: &Path) -> Result<(Vec<u8>, SaveType, usize)> {
    let data = std::fs::read(path).with_context(|| path.display().to_string())?;
    let (raw, ty) = oodle::decompress(&data).context("압축 해제 실패")?;
    Ok((raw, ty, data.len()))
}

/// Backup first, always: a save holds other players' progress too.
pub fn write_sav(path: &Path, raw: &[u8], ty: SaveType, stamp: &str) -> Result<PathBuf> {
    let packed = oodle::compress(raw, ty).context("압축 실패")?;
    let mut backup = path.as_os_str().to_owned();
    backup.push(format!(".{stamp}.bak"));
    std::fs::copy(path, &backup).context("백업 실패")?;
    std::fs::write(path, packed)?;
    Ok(backup.into())
}

fn guid(s: &str) -> Result<Guid> {
    s.parse().map_err(|e| anyhow!("잘못된 ID {s}: {e}"))
}

fn arg<T: DeserializeOwned>(args: &[Value], i: usize) -> Result<T> {
    let v = args.get(i).cloned().unwrap_or(Value::Null);
    serde_json::from_value(v).with_context(|| format!("인자 {i} 형식이 잘못되었습니다"))
}

impl Default for App {
    fn default() -> Self {
        App {
            save: None,
            foreign: None,
            passive_presets: presets::Store::new("passive-presets.json"),
            skill_presets: presets::Store::new("skill-presets.json"),
        }
    }
}

impl App {
    /// One entry point for the frontend; method names and positional args
    /// are the ones the frontend already used under Wails.
    pub fn call(&mut self, method: &str, a: &[Value]) -> Result<Value> {
        fn j<T: Serialize>(v: T) -> Result<Value> {
            Ok(serde_json::to_value(v)?)
        }
        match method {
            "Status" => Ok(self.status()),
            "OpenSave" => self.open_save(Path::new(&arg::<String>(a, 0)?)),
            "Players" => self.players(),
            "Pals" => j(self.pals(guid(&arg::<String>(a, 0)?)?)?),
            "PalSpecies" => self.pal_species(guid(&arg::<String>(a, 0)?)?),
            "BasePals" => j(self.base_pals(&arg::<String>(a, 0)?)?),
            "BaseCamps" => self.base_camps(&arg::<String>(a, 0)?),
            "BaseStorages" => self.base_storages(&arg::<String>(a, 0)?),
            "HasDPS" => j(self.open()?.dps.contains_key(&guid(&arg::<String>(a, 0)?)?)),
            "DPSPals" => j(self.dps_pals(guid(&arg::<String>(a, 0)?)?)?),
            "MovePalFromDPS" => {
                j(self.move_from_dps(guid(&arg::<String>(a, 0)?)?, guid(&arg::<String>(a, 1)?)?)?)
            }
            "MovePalToDPS" => {
                j(self.move_to_dps(guid(&arg::<String>(a, 0)?)?, guid(&arg::<String>(a, 1)?)?)?)
            }
            "PalboxSpace" => j(self.palbox_space(guid(&arg::<String>(a, 0)?)?)?),
            "AddPal" => j(self.add_pal(a)?),
            "DeletePal" => j(self.world()?.delete_pal(guid(&arg::<String>(a, 0)?)?)?),
            "SetPalGender" => j(self.pal(a)?.set_gender(&arg::<String>(a, 1)?)?),
            "SetPalAlpha" => j(self.pal(a)?.set_alpha(arg(a, 1)?)?),
            "SetPalAwakening" => j(self.pal(a)?.set_awakened(arg(a, 1)?)?),
            "SetPalLevel" => {
                let level: i64 = arg(a, 1)?;
                let exp = ps::pal_exp(level)
                    .ok_or_else(|| anyhow!("레벨 {level} 은(는) 범위를 벗어납니다"))?;
                j(self.pal(a)?.set_level_and_exp(level, exp)?)
            }
            "SetPalRank" => j(self.pal(a)?.set_rank(arg(a, 1)?)?),
            "SetPalTalent" => j(self.pal(a)?.set_talent(&arg::<String>(a, 1)?, arg(a, 2)?)?),
            "SetPalRankBonus" => j(self
                .pal(a)?
                .set_rank_bonus(&arg::<String>(a, 1)?, arg(a, 2)?)?),
            "SetPalFriendship" => j(self.pal(a)?.set_friendship(arg(a, 1)?)?),
            "SetPalWorkSuitability" => {
                let job: String = arg(a, 1)?;
                if paldata::label(&paldata::WORK, &job).is_none() {
                    bail!("알 수 없는 노동 적성입니다: {job}");
                }
                j(self.pal(a)?.set_work_suitability(&job, arg(a, 2)?)?)
            }
            "WorkSuitabilityOptions" => j(paldata::WORK
                .iter()
                .map(|(id, name)| json!({"ID": id, "NameKO": name}))
                .collect::<Vec<_>>()),
            "SetPalPassives" => {
                let ids: Vec<String> = arg(a, 1)?;
                validate_passives(&ids)?;
                j(self.pal(a)?.set_passives(&ids)?)
            }
            "SetPalSkills" => {
                let ids: Vec<String> = arg(a, 1)?;
                validate_skills(&ids)?;
                j(self.pal(a)?.set_equip_waza(&ids)?)
            }
            "SearchPals" => j(self.search_pals(&arg::<String>(a, 0)?)),
            "SearchPassives" => j(paldata::search_passives(&arg::<String>(a, 0)?)
                .map(|p| describe_passive(&p.id))
                .collect::<Vec<_>>()),
            "SearchSkills" => j(paldata::search_skills(&arg::<String>(a, 0)?)
                .iter()
                .map(|s| describe_skill(&s.id))
                .collect::<Vec<_>>()),
            "SearchItems" => j(self.search_items(&arg::<String>(a, 0)?)),
            "Presets" | "SkillPresets" => self.list_presets(method == "Presets"),
            "SavePreset" | "SaveSkillPreset" => {
                let passive = method == "SavePreset";
                let name = preset_name(&arg::<String>(a, 0)?)?;
                let ids: Vec<String> = arg(a, 1)?;
                if ids.is_empty() {
                    bail!("하나 이상 골라야 합니다");
                }
                if passive {
                    validate_passives(&ids)?
                } else {
                    validate_skills(&ids)?
                }
                j(self.store(passive).put(&name, ids)?)
            }
            "DeletePreset" => j(self.passive_presets.remove(&arg::<String>(a, 0)?)?),
            "DeleteSkillPreset" => j(self.skill_presets.remove(&arg::<String>(a, 0)?)?),
            "ApplyPreset" => {
                let ids = self.passive_presets.find(&arg::<String>(a, 1)?)?.ids;
                // Re-validated: the table can change under an old preset.
                validate_passives(&ids).context("이 프리셋은 쓸 수 없습니다")?;
                self.pal(a)?.set_passives(&ids)?;
                j(ids
                    .iter()
                    .map(|id| describe_passive(id))
                    .collect::<Vec<_>>())
            }
            "ApplySkillPreset" => {
                let ids = self.skill_presets.find(&arg::<String>(a, 1)?)?.ids;
                validate_skills(&ids).context("이 프리셋은 쓸 수 없습니다")?;
                self.pal(a)?.set_equip_waza(&ids)?;
                j(ids.iter().map(|id| describe_skill(id)).collect::<Vec<_>>())
            }
            "PlayerDetail" => self.player_detail(guid(&arg::<String>(a, 0)?)?),
            "SetPlayerLevel" => {
                let level: i64 = arg(a, 1)?;
                // The player curve, not the pal one: they diverge sharply.
                let exp = ps::player_exp(level).filter(|_| level <= ps::MAX_PAL_LEVEL);
                let exp = exp.ok_or_else(|| {
                    anyhow!(
                        "레벨 {level} 은(는) 범위를 벗어납니다 (1-{})",
                        ps::MAX_PAL_LEVEL
                    )
                })?;
                j(self.player(a)?.set_level_and_exp(level, exp)?)
            }
            "SetPlayerUnusedPoints" => j(self.player(a)?.set_unused_status_point(arg(a, 1)?)?),
            "SetPlayerStat" => {
                let (track, key): (String, String) = (arg(a, 1)?, arg(a, 2)?);
                let list = if track == "ex" {
                    ps::EX_STATUS_POINTS
                } else {
                    ps::STATUS_POINTS
                };
                let p = self.player(a)?;
                // The key is written verbatim: refuse one neither the save nor the table knows.
                if paldata::label(&paldata::STATUS_POINTS, &key).is_none()
                    && !p.status_points(list).iter().any(|(k, _)| *k == key)
                {
                    bail!("알 수 없는 스테이터스입니다: {key}");
                }
                j(p.set_status_point(list, &key, arg(a, 3)?)?)
            }
            "Relics" => self.relics(guid(&arg::<String>(a, 0)?)?),
            "SetRelic" => j(self.set_relic(
                guid(&arg::<String>(a, 0)?)?,
                &arg::<String>(a, 1)?,
                arg(a, 2)?,
            )?),
            "Inventory" => {
                let c = self.inventory(&arg::<String>(a, 0)?)?;
                j(self.describe_container(c)?)
            }
            "SetItemCount" => {
                let c = self.inventory(&arg::<String>(a, 0)?)?;
                j(self
                    .world()?
                    .set_item_count(c, &arg::<String>(a, 1)?, arg(a, 2)?)?)
            }
            "SetPlayerSlotCount" => {
                let c = self.inventory(&arg::<String>(a, 0)?)?;
                j(self.world()?.set_slot_count(c, arg(a, 1)?, arg(a, 2)?)?)
            }
            "GiveItem" => {
                let c = self.inventory(&arg::<String>(a, 0)?)?;
                j(self.give(c, &arg::<String>(a, 1)?, arg(a, 2)?)?)
            }
            "SetContainerItemCount" => {
                let c = self.container(&arg::<String>(a, 0)?)?;
                j(self
                    .world()?
                    .set_item_count(c, &arg::<String>(a, 1)?, arg(a, 2)?)?)
            }
            "SetSlotCount" => {
                let c = self.container(&arg::<String>(a, 0)?)?;
                j(self.world()?.set_slot_count(c, arg(a, 1)?, arg(a, 2)?)?)
            }
            "GiveContainerItem" => {
                let c = self.container(&arg::<String>(a, 0)?)?;
                j(self.give(c, &arg::<String>(a, 1)?, arg(a, 2)?)?)
            }
            "IllegalPals" => j(self.illegal_pals(guid(&arg::<String>(a, 0)?)?)?),
            "FixIllegalPals" => j(self.fix_illegal_pals(guid(&arg::<String>(a, 0)?)?)?),
            "Technologies" => self.technologies(guid(&arg::<String>(a, 0)?)?),
            "SetTechPoints" => {
                let uid = guid(&arg::<String>(a, 0)?)?;
                let (n, b) = (arg(a, 1)?, arg(a, 2)?);
                j(self.player_save_mut(uid)?.set_tech_points(n, b)?)
            }
            "SetTech" => {
                let uid = guid(&arg::<String>(a, 0)?)?;
                let ids: Vec<String> = arg(a, 1)?;
                if let Some(bad) = ids.iter().find(|i| paldata::tech(i).is_none()) {
                    bail!("모르는 기술입니다: {bad}");
                }
                j(self.player_save_mut(uid)?.set_tech(&ids, arg(a, 2)?)?)
            }
            "ClonePal" => {
                let instance = guid(&arg::<String>(a, 0)?)?;
                let n: i64 = arg(a, 1)?;
                // Into the owner's palbox, whoever is selected: a base pal
                // can belong to a guildmate.
                let owner = self
                    .open()?
                    .world
                    .chars
                    .iter()
                    .find(|c| c.instance_id == instance)
                    .and_then(|c| c.pal.owner());
                let palbox = self.palbox(owner.ok_or_else(|| anyhow!("주인이 없는 팰입니다"))?)?;
                if !(1..=MAX_BATCH).contains(&n) {
                    bail!("복제 수는 1~{MAX_BATCH} 입니다");
                }
                self.need_space(palbox, n as usize)?;
                let w = self.world()?;
                for _ in 0..n {
                    w.clone_pal(instance, palbox)?;
                }
                j(n)
            }
            "RenamePlayer" => j(self
                .world()?
                .rename_player(guid(&arg::<String>(a, 0)?)?, &arg::<String>(a, 1)?)?),
            "DeletePlayer" => j(self.delete_player(guid(&arg::<String>(a, 0)?)?)?),
            "Guilds" => self.guilds(),
            "SetGuildAdmin" => j(self
                .world()?
                .set_guild_admin(guid(&arg::<String>(a, 0)?)?, guid(&arg::<String>(a, 1)?)?)?),
            "MoveToGuild" => j(self
                .world()?
                .move_to_guild(guid(&arg::<String>(a, 0)?)?, guid(&arg::<String>(a, 1)?)?)?),
            "Diagnose" => j(self.open()?.world.diagnose()),
            "ForeignPals" => self.foreign_pals(Path::new(&arg::<String>(a, 0)?)),
            "ImportPals" => {
                j(self.import_pals(guid(&arg::<String>(a, 0)?)?, &arg::<Vec<String>>(a, 1)?)?)
            }
            "WorldOptions" => self.world_options(),
            "SetWorldOptions" => j(self.set_world_options(&arg(a, 0)?)?),
            "SaveToDisk" => self.save_to_disk(),
            "ExtractIcons" => j(icons::extract_from_game(Path::new(&arg::<String>(a, 0)?))?),
            "FetchIcons" => j(icons::fetch_upstream()?),
            _ => bail!("알 수 없는 명령입니다: {method}"),
        }
    }

    fn open(&self) -> Result<&Open> {
        self.save
            .as_ref()
            .ok_or_else(|| anyhow!("세이브가 열려 있지 않습니다"))
    }

    fn open_mut(&mut self) -> Result<&mut Open> {
        self.save
            .as_mut()
            .ok_or_else(|| anyhow!("세이브가 열려 있지 않습니다"))
    }

    fn world(&mut self) -> Result<&mut World> {
        Ok(&mut self.open_mut()?.world)
    }

    fn store(&mut self, passive: bool) -> &mut presets::Store {
        if passive {
            &mut self.passive_presets
        } else {
            &mut self.skill_presets
        }
    }

    /// The character whose instance id is args[0].
    fn pal(&mut self, a: &[Value]) -> Result<&mut Pal> {
        let id = guid(&arg::<String>(a, 0)?)?;
        Ok(&mut self.world()?.char_mut(id)?.pal)
    }

    /// The player whose uid is args[0].
    fn player(&mut self, a: &[Value]) -> Result<&mut Pal> {
        let id = guid(&arg::<String>(a, 0)?)?;
        let c = self
            .world()?
            .chars
            .iter_mut()
            .find(|c| c.pal.is_player() && c.player_uid == id);
        Ok(&mut c
            .ok_or_else(|| anyhow!("플레이어를 찾을 수 없습니다: {id}"))?
            .pal)
    }

    fn player_save(&self, uid: Guid) -> Result<&PlayerSave> {
        let s = self.open()?.players.get(&uid);
        Ok(&s
            .ok_or_else(|| anyhow!("이 플레이어의 세이브 파일이 없습니다 (Players 폴더 확인)"))?
            .data)
    }

    fn palbox(&self, uid: Guid) -> Result<Guid> {
        self.player_save(uid)?
            .palbox()
            .ok_or_else(|| anyhow!("팰박스를 찾을 수 없습니다"))
    }

    fn inventory(&self, uid: &str) -> Result<Guid> {
        self.player_save(guid(uid)?)?
            .inventory()
            .ok_or_else(|| anyhow!("인벤토리 컨테이너를 찾을 수 없습니다"))
    }

    /// A container id from the UI, refused if the save does not hold it.
    fn container(&self, id: &str) -> Result<Guid> {
        let c = guid(id)?;
        if !self.open()?.world.has_container(c) {
            bail!("그런 보관함이 없습니다");
        }
        Ok(c)
    }

    fn status(&self) -> Value {
        let codec = oodle::available();
        json!({
            "codecOk": codec.is_ok(),
            "codecError": codec.err().map(|e| format!("{e:#}")).unwrap_or_default(),
            "iconsOk": icons::count() > 0,
            "iconCount": icons::count(),
            "saveOpen": self.save.is_some(),
            "savePath": self.save.as_ref().map(|s| s.path.display().to_string()).unwrap_or_default(),
            "maxPassives": ps::MAX_PASSIVES,
            "maxLevel": ps::MAX_PAL_LEVEL,
            "maxRank": ps::MAX_RANK,
            "maxTalent": ps::MAX_TALENT,
            "maxRankBonus": ps::MAX_RANK_BONUS,
            "maxWork": ps::MAX_WORK_RANK,
            "maxFriendship": ps::MAX_FRIENDSHIP,
        })
    }

    /// Level.sav plus every save in the sibling Players folder: inventory
    /// container ids live there. An unreadable side file is skipped, not fatal.
    fn open_save(&mut self, path: &Path) -> Result<Value> {
        let (raw, ty, size) = read_sav(path)?;
        let world = World::decode(&raw).context("디코드 실패")?;
        let mut players = HashMap::new();
        let mut dps_files = vec![];
        let dir = path.parent().unwrap_or(Path::new(".")).join("Players");
        for e in std::fs::read_dir(&dir).into_iter().flatten().flatten() {
            let p = e.path();
            let name = e.file_name().to_string_lossy().to_lowercase();
            if !name.ends_with(".sav") {
                continue;
            }
            if name.ends_with("_dps.sav") {
                dps_files.push(p);
                continue;
            }
            let Ok(save) = read_sav(&p).and_then(|(raw, ..)| PlayerSave::decode(&raw)) else {
                continue;
            };
            if let Some(uid) = save.uid() {
                players.insert(
                    uid,
                    Side {
                        path: p,
                        data: save,
                        dirty: false,
                    },
                );
            }
        }
        // A store belongs to the player whose save shares its file stem (which
        // works even when empty), else to the owner its pals record.
        let mut dps = HashMap::new();
        for p in dps_files {
            let Ok(store) = read_sav(&p).and_then(|(raw, ..)| DpsStore::decode(&raw)) else {
                continue;
            };
            let name = p.file_name().unwrap().to_string_lossy().to_lowercase();
            let sibling = name.trim_end_matches("_dps.sav").to_string() + ".sav";
            let by_name = players.iter().find(|(_, s)| {
                s.path.file_name().unwrap().to_string_lossy().to_lowercase() == sibling
            });
            let uid = by_name
                .map(|(u, _)| *u)
                .or_else(|| store.pals().first().map(|d| d.owner));
            if let Some(uid) = uid {
                dps.insert(
                    uid,
                    Side {
                        path: p,
                        data: store,
                        dirty: false,
                    },
                );
            }
        }
        let player_count = world.players().count();
        let info = json!({
            "path": path.display().to_string(),
            "format": ty.name(),
            "engine": world.file.engine,
            "sizeBytes": size,
            "playerCount": player_count,
            "palCount": world.chars.len() - player_count,
            "itemSlots": world.item_slot_count(),
            "playerSaves": players.len(),
        });
        let opt_path = path.with_file_name("WorldOption.sav");
        let options = read_sav(&opt_path)
            .ok()
            .and_then(|(raw, ..)| gvas::File::decode(&raw).ok())
            .map(|data| Side {
                path: opt_path,
                data,
                dirty: false,
            });
        self.save = Some(Open {
            path: path.into(),
            ty,
            world,
            players,
            dps,
            options,
            retired: vec![],
        });
        Ok(info)
    }

    fn players(&self) -> Result<Value> {
        let o = self.open()?;
        let mut out: Vec<Value> = o
            .world
            .players()
            .map(|c| {
                let save = o.players.get(&c.player_uid);
                let items = save
                    .and_then(|s| s.data.inventory())
                    .map_or(0, |id| o.world.container_items(id).len());
                let name = c.pal.nickname();
                json!({
                    "uid": c.player_uid.to_string(),
                    "name": if name.is_empty() { "(이름 없음)" } else { name },
                    "level": c.pal.level(),
                    "palCount": o.world.pals_owned_by(c.player_uid).count(),
                    "hasSave": save.is_some(),
                    "itemCount": items,
                })
            })
            .collect();
        out.sort_by_key(|p| std::cmp::Reverse(p["palCount"].as_u64()));
        Ok(Value::Array(out))
    }

    /// Box or party by the owner's own container ids; anything else is a base.
    fn location(&self, owner: Guid, p: &Pal) -> &'static str {
        let (Some(cid), Ok(s)) = (p.container_id(), self.player_save(owner)) else {
            return "";
        };
        if s.palbox() == Some(cid) {
            "box"
        } else if s.party() == Some(cid) {
            "party"
        } else {
            "base"
        }
    }

    fn pals(&self, owner: Guid) -> Result<Vec<PalInfo>> {
        let o = self.open()?;
        let mut out: Vec<_> = o
            .world
            .pals_owned_by(owner)
            .map(|c| describe_pal(c.instance_id, &c.pal, self.location(owner, &c.pal)))
            .collect();
        out.sort_by(|a, b| a.name.cmp(&b.name).then(b.level.cmp(&a.level)));
        Ok(out)
    }

    fn pal_species(&self, owner: Guid) -> Result<Value> {
        let mut by: Vec<(String, String, String, usize, i64, i64)> = vec![];
        for p in self.pals(owner)? {
            match by.iter_mut().find(|s| s.0 == p.species_id) {
                Some(s) => {
                    s.3 += 1;
                    s.4 = s.4.min(p.level);
                    s.5 = s.5.max(p.level);
                }
                None => by.push((p.species_id, p.name, p.icon, 1, p.level, p.level)),
            }
        }
        by.sort_by(|a, b| b.3.cmp(&a.3).then(a.1.cmp(&b.1)));
        let out: Vec<Value> = by
            .into_iter()
            .map(|(id, name, icon, n, lo, hi)| json!({"speciesId": id, "name": name, "icon": icon, "count": n, "minLevel": lo, "maxLevel": hi}))
            .collect();
        Ok(Value::Array(out))
    }

    /// The player's guild's camps, from BaseCampSaveData (so a camp with no
    /// workers still appears), in a stable order so numbers persist.
    fn guild_camps(&self, uid: &str) -> Result<Vec<ps::BaseCamp>> {
        let w = &self.open()?.world;
        let Some(guild) = w.guild_of(guid(uid)?) else {
            return Ok(vec![]);
        };
        let mut camps: Vec<_> = w
            .base_camps()
            .into_iter()
            .filter(|c| c.guild == guild)
            .collect();
        camps.sort_by_key(|c| c.id.to_string());
        Ok(camps)
    }

    fn base_pals(&self, uid: &str) -> Result<Vec<PalInfo>> {
        let w = &self.open()?.world;
        let mut out = vec![];
        for (i, camp) in self.guild_camps(uid)?.iter().enumerate() {
            for c in w
                .chars
                .iter()
                .filter(|c| !c.pal.is_player() && c.pal.container_id() == Some(camp.container))
            {
                let mut info = describe_pal(c.instance_id, &c.pal, "base");
                info.camp = i + 1;
                out.push(info);
            }
        }
        out.sort_by(|a, b| {
            a.camp
                .cmp(&b.camp)
                .then(a.name.cmp(&b.name))
                .then(b.level.cmp(&a.level))
        });
        Ok(out)
    }

    /// Numbered for display: the save's names are untranslated placeholders.
    fn base_camps(&self, uid: &str) -> Result<Value> {
        let w = &self.open()?.world;
        let camps = self
            .guild_camps(uid)?
            .into_iter()
            .enumerate()
            .map(|(i, c)| {
                let n = w
                    .chars
                    .iter()
                    .filter(|ch| !ch.pal.is_player() && ch.pal.container_id() == Some(c.container))
                    .count();
                json!({"index": i + 1, "name": c.name, "palCount": n})
            });
        Ok(Value::Array(camps.collect()))
    }

    /// Empty chests are listed too: an empty chest is a place to put things.
    fn base_storages(&self, uid: &str) -> Result<Value> {
        let w = &self.open()?.world;
        let camps = self.guild_camps(uid)?;
        let mut out = vec![];
        for s in w.camp_storages() {
            let Some(n) = camps.iter().position(|c| c.id == s.camp) else {
                continue;
            };
            out.push((n + 1, s.kind, s.container));
        }
        out.sort_by(|a, b| (a.0, &a.1).cmp(&(b.0, &b.1)));
        let out = out.into_iter().map(|(camp, kind, c)| {
            Ok(json!({"camp": camp, "kind": kind, "containerId": c.to_string(), "items": self.describe_container(c)?}))
        });
        Ok(Value::Array(out.collect::<Result<_>>()?))
    }

    fn dps_pals(&self, uid: Guid) -> Result<Vec<PalInfo>> {
        let Some(d) = self.open()?.dps.get(&uid) else {
            return Ok(vec![]);
        };
        Ok(d.data
            .pals()
            .iter()
            .map(|p| describe_pal(p.instance, &p.pal, "dps"))
            .collect())
    }

    fn move_from_dps(&mut self, uid: Guid, instance: Guid) -> Result<()> {
        let palbox = self.palbox(uid)?;
        let o = self.open_mut()?;
        let d = o
            .dps
            .get_mut(&uid)
            .ok_or_else(|| anyhow!("이 플레이어의 복원 스토리지가 없습니다"))?;
        o.world.move_from_dps(&mut d.data, instance, palbox)?;
        d.dirty = true;
        Ok(())
    }

    fn move_to_dps(&mut self, uid: Guid, instance: Guid) -> Result<()> {
        let o = self.open_mut()?;
        let d = o
            .dps
            .get_mut(&uid)
            .ok_or_else(|| anyhow!("이 플레이어의 복원 스토리지가 없습니다"))?;
        o.world.move_to_dps(&mut d.data, instance)?;
        d.dirty = true;
        Ok(())
    }

    fn palbox_space(&self, uid: Guid) -> Result<i32> {
        let palbox = self.palbox(uid)?;
        self.open()?
            .world
            .pal_container_space(palbox)
            .ok_or_else(|| anyhow!("팰박스 컨테이너를 찾을 수 없습니다"))
    }

    /// Into the palbox, not the party: the party is small and usually full.
    fn add_pal(&mut self, a: &[Value]) -> Result<String> {
        let owner = guid(&arg::<String>(a, 0)?)?;
        let species: String = arg(a, 1)?;
        let talents: HashMap<String, i64> = arg::<Option<_>>(a, 4)?.unwrap_or_default();
        let passives: Vec<String> = arg::<Option<_>>(a, 5)?.unwrap_or_default();
        if paldata::pal(&species).is_none() {
            bail!("모르는 팰입니다: {species}");
        }
        validate_passives(&passives)?;
        let spec = ps::NewPal {
            species,
            level: arg(a, 2)?,
            rank: arg(a, 3)?,
            talents: talents.into_iter().collect(),
            passives,
            alpha: arg(a, 6)?,
            gender: arg::<Option<String>>(a, 7)?.unwrap_or_default(),
            nickname: arg::<Option<String>>(a, 8)?.unwrap_or_default(),
            owner,
            container: self.palbox(owner)?,
        };
        Ok(self.world()?.add_pal(&spec)?.to_string())
    }

    /// Pals first (ordinary, tower, raid; Paldeck order), then human NPCs
    /// by name, which the game also lets you keep.
    fn search_pals(&self, q: &str) -> Vec<PalChoice> {
        let mut found: Vec<_> = paldata::search_pals(q).collect();
        found.sort_by_key(|p| {
            let tier = if !p.is_pal {
                3
            } else if p.is_raid_boss {
                2
            } else if p.is_tower_boss {
                1
            } else {
                0
            };
            // Unnumbered (gym pairs at -1/-2) after the Paldeck, not before it.
            let deck = if p.is_pal { p.pal_deck_index } else { 0 };
            (
                tier,
                deck <= 0,
                deck,
                if p.is_pal {
                    String::new()
                } else {
                    p.name_ko.clone()
                },
                p.id.clone(),
            )
        });
        // All of them: the picker filters by category/element and pages itself.
        found
            .into_iter()
            .map(|p| PalChoice {
                id: p.id.clone(),
                name: paldata::pal_name(&p.id).unwrap_or(&p.id).into(),
                icon: pal_icon(&p.id),
                kind: pal_kind(p),
                elements: p.element_types.clone(),
                partner: p.partner_ko.clone(),
            })
            .collect()
    }

    fn search_items(&self, q: &str) -> Vec<Choice> {
        paldata::search_items(q)
            .take(50)
            .map(|it| {
                let mut name = paldata::item_name(&it.id).unwrap_or(&it.id).to_string();
                if let Some(g) = item_grade(&it.id) {
                    name = format!("{name} (등급 {g} · {})", it.id);
                }
                Choice {
                    id: it.id.clone(),
                    name,
                    icon: item_icon(&it.id),
                }
            })
            .collect()
    }

    fn list_presets(&mut self, passive: bool) -> Result<Value> {
        let list = self.store(passive).all()?;
        let out = list.into_iter().map(|p| {
            if passive {
                let v: Vec<_> = p.ids.iter().map(|id| describe_passive(id)).collect();
                json!({"name": p.name, "stale": v.iter().any(|x| !x.known), "passives": v})
            } else {
                let v: Vec<_> = p.ids.iter().map(|id| describe_skill(id)).collect();
                json!({"name": p.name, "stale": v.iter().any(|x| !x.known), "skills": v})
            }
        });
        Ok(Value::Array(out.collect()))
    }

    fn player_detail(&mut self, uid: Guid) -> Result<Value> {
        let p = self.player(&[Value::String(uid.to_string())])?;
        // The game's order, then anything the label table does not cover.
        let stats = |list: &str| -> Vec<StatInfo> {
            let mut have = p.status_points(list);
            have.sort_by_key(|(k, _)| {
                paldata::STATUS_POINTS
                    .iter()
                    .position(|(id, _)| id == k)
                    .unwrap_or(usize::MAX)
            });
            have.into_iter()
                .map(|(key, value)| {
                    let label = paldata::label(&paldata::STATUS_POINTS, &key);
                    StatInfo {
                        name: label.unwrap_or(&key).into(),
                        known: label.is_some(),
                        key,
                        value,
                    }
                })
                .collect()
        };
        Ok(json!({
            "uid": uid.to_string(),
            "name": p.nickname(),
            "level": p.level(),
            "exp": p.exp(),
            "unused": p.unused_status_point(),
            "stats": stats(ps::STATUS_POINTS),
            "ex": stats(ps::EX_STATUS_POINTS),
        }))
    }

    /// Known relic types first in a fixed order, then anything else the save holds.
    fn relics(&self, uid: Guid) -> Result<Value> {
        let have = self.player_save(uid)?.relics();
        let count = |k: &str| have.iter().find(|(h, _)| h == k).map_or(0, |h| h.1);
        let mut out: Vec<Value> = paldata::RELICS
            .iter()
            .map(|(id, name)| {
                let key = format!("EPalRelicType::{id}");
                json!({"key": key, "name": name, "count": count(&key), "known": true})
            })
            .collect();
        for (key, n) in &have {
            let bare = key.trim_start_matches("EPalRelicType::");
            if paldata::label(&paldata::RELICS, bare).is_none() {
                out.push(json!({"key": key, "name": key, "count": n, "known": false}));
            }
        }
        Ok(Value::Array(out))
    }

    fn set_relic(&mut self, uid: Guid, ty: &str, count: i64) -> Result<()> {
        let o = self.open_mut()?;
        let s = o
            .players
            .get_mut(&uid)
            .ok_or_else(|| anyhow!("이 플레이어의 세이브 파일이 없습니다"))?;
        // Written verbatim: allow a type the save already holds, refuse an invented one.
        let bare = ty.trim_start_matches("EPalRelicType::");
        if paldata::label(&paldata::RELICS, bare).is_none()
            && !s.data.relics().iter().any(|(k, _)| k == ty)
        {
            bail!("알 수 없는 유물 종류입니다: {ty}");
        }
        s.data.set_relic(ty, count)?;
        s.dirty = true;
        Ok(())
    }

    fn describe_container(&self, id: Guid) -> Result<Vec<ItemInfo>> {
        let mut out: Vec<_> = self
            .open()?
            .world
            .container_items(id)
            .into_iter()
            .map(|s| {
                let item = s.static_id.value;
                ItemInfo {
                    slot: s.index,
                    name: paldata::item_name(&item).unwrap_or(&item).into(),
                    icon: item_icon(&item),
                    count: s.count,
                    item_id: item,
                }
            })
            .collect();
        out.sort_by_key(|i| i.slot);
        Ok(out)
    }

    /// A non-stackable item (max stack 1) is an object with its own state
    /// record; given as a plain stack, a weapon cannot reload.
    fn give(&mut self, c: Guid, item: &str, count: i32) -> Result<i32> {
        let info = paldata::item(item);
        let w = self.world()?;
        if info.is_some_and(|i| i.max_stack_count == 1) {
            let info = info.unwrap();
            // The record's tail depends on the category, so any item of the
            // same type_b already in the save serves as the model; with none,
            // a fresh record is built from the table.
            let donor = if w.has_dynamic_item(item) {
                Some(item.to_string())
            } else {
                paldata::items_of_type(&info.type_b)
                    .find(|c| c.id != item && w.has_dynamic_item(&c.id))
                    .map(|d| d.id.clone())
            };
            let mut last = 0;
            for _ in 0..count {
                last = w.give_instanced_item(c, item, donor.as_deref())?;
            }
            return Ok(last);
        }
        w.give_item(c, item, count, info.map_or(0, |i| i.max_stack_count as i32))
    }

    fn player_save_mut(&mut self, uid: Guid) -> Result<&mut PlayerSave> {
        let s = self.open_mut()?.players.get_mut(&uid);
        let s = s.ok_or_else(|| anyhow!("이 플레이어의 세이브 파일이 없습니다"))?;
        s.dirty = true;
        Ok(&mut s.data)
    }

    fn illegal_pals(&self, uid: Guid) -> Result<Vec<Value>> {
        Ok(self
            .open()?
            .world
            .pals_owned_by(uid)
            .filter_map(|c| {
                let problems = c.pal.problems();
                (!problems.is_empty()).then(|| {
                    json!({
                        "instanceId": c.instance_id.to_string(),
                        "name": paldata::pal_name(c.pal.character_id()).unwrap_or(c.pal.character_id()),
                        "level": c.pal.level(),
                        "problems": problems,
                    })
                })
            })
            .collect())
    }

    fn fix_illegal_pals(&mut self, uid: Guid) -> Result<usize> {
        let w = self.world()?;
        let mut n = 0;
        for c in w
            .chars
            .iter_mut()
            .filter(|c| c.pal.owner() == Some(uid) && !c.pal.is_player())
        {
            n += c.pal.fix_limits()? as usize;
        }
        Ok(n)
    }

    fn technologies(&self, uid: Guid) -> Result<Value> {
        let s = self.player_save(uid)?;
        let have: std::collections::HashSet<String> = s
            .unlocked_tech()
            .into_iter()
            .map(|t| t.to_ascii_lowercase())
            .collect();
        let (points, boss) = s.tech_points();
        let list: Vec<Value> = paldata::techs()
            .map(|t| {
                json!({
                    "id": t.id, "name": t.name_ko, "levelCap": t.level_cap,
                    "boss": t.is_boss, "cost": t.cost, "unlocked": have.contains(&t.id.to_ascii_lowercase()),
                })
            })
            .collect();
        Ok(json!({ "points": points, "bossPoints": boss, "list": list }))
    }

    /// Days since each member's last login, by the world's own clock.
    fn guilds(&self) -> Result<Value> {
        let w = &self.open()?.world;
        let now = w.now_ticks().unwrap_or(0);
        const DAY: i64 = 864_000_000_000; // FDateTime ticks are 100 ns
        let out: Vec<Value> = w
            .guilds()
            .into_iter()
            .map(|g| {
                let members: Vec<Value> = g
                    .members
                    .iter()
                    .map(|m| {
                        json!({
                            "uid": m.uid.to_string(), "name": m.name,
                            "days": ((now - m.last_online) / DAY).max(0),
                            "admin": m.uid == g.admin,
                        })
                    })
                    .collect();
                json!({ "id": g.id.to_string(), "name": g.name, "members": members })
            })
            .collect();
        Ok(Value::Array(out))
    }

    fn delete_player(&mut self, uid: Guid) -> Result<()> {
        let o = self.open_mut()?;
        let containers = o.players.get(&uid).map_or(vec![], |s| s.data.containers());
        o.world.delete_player(uid, &containers)?;
        if let Some(s) = o.players.remove(&uid) {
            o.retired.push(s.path);
        }
        if let Some(d) = o.dps.remove(&uid) {
            o.retired.push(d.path);
        }
        Ok(())
    }

    fn foreign_pals(&mut self, path: &Path) -> Result<Value> {
        let (raw, ..) = read_sav(path)?;
        let w = World::decode(&raw).context("다른 세이브 디코드 실패")?;
        let names: HashMap<Guid, String> = w
            .players()
            .map(|c| (c.player_uid, c.pal.nickname().to_string()))
            .collect();
        let list: Vec<Value> = w
            .chars
            .iter()
            .filter(|c| !c.pal.is_player())
            .filter_map(|c| {
                let owner = c.pal.owner()?;
                let id = c.pal.character_id();
                Some(json!({
                    "instanceId": c.instance_id.to_string(),
                    "owner": names.get(&owner).cloned().unwrap_or_default(),
                    "name": paldata::pal_name(id).unwrap_or(id),
                    "icon": pal_icon(id),
                    "level": c.pal.level(),
                }))
            })
            .collect();
        self.foreign = Some(w);
        Ok(Value::Array(list))
    }

    /// Copies pals from the world opened with ForeignPals into uid's palbox.
    /// The source file is never written.
    fn import_pals(&mut self, uid: Guid, ids: &[String]) -> Result<usize> {
        let palbox = self.palbox(uid)?;
        let pals: Vec<Pal> = {
            let f = self
                .foreign
                .as_ref()
                .ok_or_else(|| anyhow!("가져올 세이브를 먼저 여세요"))?;
            ids.iter()
                .map(|s| {
                    let id = guid(s)?;
                    let c = f
                        .chars
                        .iter()
                        .find(|c| c.instance_id == id && !c.pal.is_player());
                    Ok(c.ok_or_else(|| anyhow!("팰 {id} 이 없습니다"))?.pal.clone())
                })
                .collect::<Result<_>>()?
        };
        self.need_space(palbox, pals.len())?;
        let w = self.world()?;
        for p in &pals {
            w.adopt(p.clone(), uid, palbox)?;
        }
        Ok(pals.len())
    }

    /// Checked up front so a batch is all-or-nothing rather than half done.
    fn need_space(&self, container: Guid, n: usize) -> Result<()> {
        let free = self
            .open()?
            .world
            .pal_container_space(container)
            .unwrap_or(0)
            .max(0) as usize;
        if free < n {
            bail!("팰박스 빈 칸이 {free}칸뿐입니다 ({n}마리 필요)");
        }
        Ok(())
    }

    /// The numeric, boolean and enum settings of WorldOption.sav.
    fn world_options(&self) -> Result<Value> {
        let Some(s) = &self.open()?.options else {
            return Ok(json!({ "exists": false, "settings": [] }));
        };
        // Korean labels from the game's own UI text (DT_UI_Common_Text).
        let names = option_names();
        let list: Vec<Value> = option_settings(&s.data)
            .map(|p| {
                p.entries
                    .iter()
                    .filter_map(|e| {
                        let key = e.name.value.as_str();
                        let (ty, v, choices) = match &e.value {
                            Property::Int(n) => ("int", json!(n), vec![]),
                            Property::Float(f) => ("float", json!(f), vec![]),
                            Property::Bool(b) => ("bool", json!(b), vec![]),
                            // Only values the game's own text names; anything
                            // else stays free text rather than a guessed list.
                            Property::Enum { ty, value } => (
                                "enum",
                                json!(value.value),
                                names["enums"][key].as_array().map_or(vec![], |m| {
                                    // [name, label] pairs, in the game's own order.
                                    m.iter()
                                        .map(|p| json!({ "value": format!("{}::{}", ty.value, p[0].as_str().unwrap_or("")), "label": p[1] }))
                                        .collect()
                                }),
                            ),
                            _ => return None,
                        };
                        let (min, max) = option_range(&names, key);
                        Some(json!({
                            "key": key, "type": ty, "value": v, "choices": choices,
                            // Game wording when the settings screen has the row;
                            // our own wording for server-only keys.
                            "label": names["labels"][key].as_str().or(names["extra"][key].as_str()).unwrap_or(key),
                            "inGame": names["labels"][key].is_string(),
                            "default": names["defaults"][key],
                            "min": min, "max": max,
                        }))
                    })
                    .collect()
            })
            .unwrap_or_default();
        Ok(json!({ "exists": true, "settings": list }))
    }

    /// Same type in, same type out: Properties::set refuses a shape change.
    /// Every value is checked before any is written.
    fn set_world_options(&mut self, edits: &serde_json::Map<String, Value>) -> Result<()> {
        let s = self
            .open_mut()?
            .options
            .as_mut()
            .ok_or_else(|| anyhow!("WorldOption.sav 가 없습니다"))?;
        let p =
            option_settings_mut(&mut s.data).ok_or_else(|| anyhow!("월드 설정 형식이 다릅니다"))?;
        let names = option_names();
        let mut news = vec![];
        for (key, v) in edits {
            if let Some(n) = v.as_f64() {
                let (min, max) = option_range(&names, key);
                if n < min || max.is_some_and(|m| n > m) {
                    bail!(
                        "{key} 은(는) {min}~{} 사이여야 합니다",
                        max.map_or("".into(), |m| m.to_string())
                    );
                }
            }
            let bad = || anyhow!("{key} 값이 올바르지 않습니다");
            let new = match p.get(key).ok_or_else(|| anyhow!("{key} 설정이 없습니다"))? {
                Property::Int(_) => Property::Int(
                    v.as_i64()
                        .and_then(|n| i32::try_from(n).ok())
                        .ok_or_else(bad)?,
                ),
                Property::Float(_) => Property::Float(
                    v.as_f64()
                        .map(|f| f as f32)
                        .filter(|f| f.is_finite())
                        .ok_or_else(bad)?,
                ),
                Property::Bool(_) => Property::Bool(v.as_bool().ok_or_else(bad)?),
                Property::Enum { ty, .. } => {
                    let val = v.as_str().ok_or_else(bad)?;
                    if !val.starts_with(&format!("{}::", ty.value)) {
                        return Err(bad());
                    }
                    Property::Enum {
                        ty: ty.clone(),
                        value: val.into(),
                    }
                }
                _ => bail!("{key} 은(는) 편집할 수 없는 형식입니다"),
            };
            news.push((key, new));
        }
        for (key, new) in news {
            p.set(key, new)?;
        }
        s.dirty = true;
        Ok(())
    }

    fn save_to_disk(&mut self) -> Result<Value> {
        let o = self.open_mut()?;
        let stamp = chrono::Local::now().format("%Y%m%d-%H%M%S").to_string();
        let raw = o.world.encode();
        let backup = write_sav(&o.path, &raw, o.ty, &stamp)?;
        let size = std::fs::metadata(&o.path).map_or(0, |m| m.len());
        let mut written = 0;
        let side = o
            .players
            .values_mut()
            .filter(|s| s.dirty)
            .map(|s| (&s.path, s.data.file.encode(), &mut s.dirty));
        let side = side.chain(
            o.dps
                .values_mut()
                .filter(|s| s.dirty)
                .map(|s| (&s.path, s.data.file.encode(), &mut s.dirty)),
        );
        let side = side.chain(
            o.options
                .iter_mut()
                .filter(|s| s.dirty)
                .map(|s| (&s.path, s.data.encode(), &mut s.dirty)),
        );
        for (path, raw, dirty) in side {
            // The world is already on disk; say so rather than imply nothing was written.
            write_sav(path, &raw, o.ty, &stamp)
                .context("월드 저장은 끝났지만 플레이어 세이브 저장 실패")?;
            *dirty = false;
            written += 1;
        }
        // A deleted player's save is kept as a backup rather than removed.
        // Popped only once renamed, so a locked file is retried on the next save.
        while let Some(p) = o.retired.last() {
            let to = PathBuf::from(format!("{}.{stamp}.deleted.bak", p.display()));
            std::fs::rename(p, &to).with_context(|| format!("{} 정리 실패", p.display()))?;
            o.retired.pop();
        }
        Ok(json!({
            "backupPath": backup.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default(),
            "sizeBytes": size,
            "playerSaves": written,
        }))
    }
}
