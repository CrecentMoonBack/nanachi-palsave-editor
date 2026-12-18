//! Typed access to one character's save parameters.
//!
//! These exist because reaching into the tree by hand is where edits go wrong.
//! An absent property is the game's default, not zero: a pal with no `Level`
//! is level 1, so setters create the property rather than assume it.

use crate::gvas::{FString, Guid, Properties, Property, Reader, StructValue, Writer};
use anyhow::{anyhow, bail, Result};

pub const MAX_PAL_LEVEL: i64 = 80;
pub const MAX_RANK: i64 = 5;
pub const MAX_TALENT: i64 = 100;
/// Souls per stat. 20 is what the game was observed to show on a fully
/// souled pal; 10 refused real values.
pub const MAX_RANK_BONUS: i64 = 20;
/// The friendship gauge fills at 200,000.
pub const MAX_FRIENDSHIP: i64 = 200_000;
pub const MAX_WORK_RANK: i64 = 10;
pub const MAX_EQUIP_WAZA: usize = 3;
pub const MAX_PASSIVES: usize = 4;
/// Not the game's cap (unknown): a guard against nonsense, deliberately loose.
pub const MAX_STATUS_POINT: i64 = 255;

pub const TALENTS: [&str; 4] = ["Talent_HP", "Talent_Melee", "Talent_Shot", "Talent_Defense"];
pub const RANK_BONUSES: [&str; 4] = ["Rank_Attack", "Rank_Defence", "Rank_CraftSpeed", "Rank_HP"];
pub const STATUS_POINTS: &str = "GotStatusPointList";
pub const EX_STATUS_POINTS: &str = "GotExStatusPointList";

const WORK_LIST: &str = "GotWorkSuitabilityAddRankList";
const WORK_PREFIX: &str = "EPalWorkSuitability::";
const WAZA_PREFIX: &str = "EPalWazaID::";
const GENDER_PREFIX: &str = "EPalGenderType::";
const ALPHA_PREFIX: &str = "BOSS_";

pub fn qualify(id: &str, prefix: &str) -> String {
    if id.starts_with(prefix) {
        id.to_string()
    } else {
        format!("{prefix}{id}")
    }
}

fn check(what: &str, v: i64, lo: i64, hi: i64) -> Result<()> {
    if v < lo || v > hi {
        bail!("{what} {v} 은(는) 범위 {lo}..{hi} 를 벗어납니다");
    }
    Ok(())
}

/// A character's RawData: a property block, then a short fixed tail whose
/// group id names the guild the record belongs to.
#[derive(Clone, Debug)]
pub struct CharacterRaw {
    pub props: Properties,
    pub unknown: [u8; 4],
    pub group_id: Guid,
    pub tail: Vec<u8>,
}

impl CharacterRaw {
    pub fn decode(b: &[u8]) -> Result<Self> {
        let mut r = Reader::new(b);
        let props = crate::gvas::read_props(&mut r, "")?;
        let unknown = r.take(4)?.try_into().unwrap();
        let group_id = r.guid()?;
        Ok(CharacterRaw {
            props,
            unknown,
            group_id,
            tail: r.rest().to_vec(),
        })
    }

    pub fn encode(&self) -> Vec<u8> {
        let mut w = Writer::default();
        crate::gvas::write_props(&mut w, &self.props);
        w.raw(&self.unknown);
        w.guid(&self.group_id);
        w.raw(&self.tail);
        w.0
    }
}

/// A pal or a player: both are stored the same way.
#[derive(Clone, Debug)]
pub struct Pal {
    pub raw: CharacterRaw,
}

impl Pal {
    pub fn new(raw: CharacterRaw) -> Result<Pal> {
        raw.props
            .props("SaveParameter")
            .ok_or_else(|| anyhow!("SaveParameter 가 없습니다"))?;
        Ok(Pal { raw })
    }

    pub fn params(&self) -> &Properties {
        self.raw
            .props
            .props("SaveParameter")
            .expect("checked in Pal::new")
    }

    pub fn params_mut(&mut self) -> &mut Properties {
        self.raw
            .props
            .props_mut("SaveParameter")
            .expect("checked in Pal::new")
    }

    pub fn is_player(&self) -> bool {
        self.params().bool("IsPlayer") == Some(true)
    }

    /// The species id as saved, e.g. "BOSS_IceHorse_Dark".
    pub fn character_id(&self) -> &str {
        self.params().str("CharacterID").unwrap_or("")
    }

    /// The species with the alpha prefix stripped.
    pub fn species(&self) -> &str {
        let id = self.character_id();
        id.strip_prefix(ALPHA_PREFIX).unwrap_or(id)
    }

    /// Being an alpha is nothing but the BOSS_ prefix on CharacterID.
    pub fn is_boss(&self) -> bool {
        self.character_id().starts_with(ALPHA_PREFIX)
    }

    pub fn set_alpha(&mut self, alpha: bool) -> Result<()> {
        if self.character_id().is_empty() {
            bail!("이 팰에는 CharacterID 가 없습니다");
        }
        let bare = self.species().to_string();
        let want = if alpha {
            format!("{ALPHA_PREFIX}{bare}")
        } else {
            bare
        };
        self.params_mut().set("CharacterID", Property::name(&want))
    }

    pub fn owner(&self) -> Option<Guid> {
        self.params().guid("OwnerPlayerUId")
    }

    pub fn nickname(&self) -> &str {
        self.params().str("NickName").unwrap_or("")
    }

    pub fn level(&self) -> i64 {
        self.params().int("Level").unwrap_or(1)
    }

    pub fn exp(&self) -> i64 {
        self.params().int("Exp").unwrap_or(0)
    }

    /// Level and Exp together: a pal whose two disagree has one re-derived
    /// from the other by the game, silently undoing the edit.
    pub fn set_level_and_exp(&mut self, level: i64, exp: i64) -> Result<()> {
        check("레벨", level, 1, MAX_PAL_LEVEL)?;
        let p = self.params_mut();
        p.set("Level", Property::byte(level as u8))?;
        p.set("Exp", Property::Int64(exp))
    }

    pub fn rank(&self) -> i64 {
        self.params().int("Rank").unwrap_or(1)
    }

    pub fn set_rank(&mut self, rank: i64) -> Result<()> {
        check("응축 랭크", rank, 1, MAX_RANK)?;
        self.params_mut().set("Rank", Property::byte(rank as u8))
    }

    /// A raw-byte stat (talent or soul count). Absent genuinely means 0 here.
    pub fn stat(&self, name: &str) -> i64 {
        self.params().int(name).unwrap_or(0)
    }

    pub fn set_talent(&mut self, name: &str, v: i64) -> Result<()> {
        if !TALENTS.contains(&name) {
            bail!("알 수 없는 능력치입니다: {name}");
        }
        check(name, v, 0, MAX_TALENT)?;
        self.params_mut().set(name, Property::byte(v as u8))
    }

    pub fn set_rank_bonus(&mut self, name: &str, v: i64) -> Result<()> {
        if !RANK_BONUSES.contains(&name) {
            bail!("알 수 없는 강화 항목입니다: {name}");
        }
        check(name, v, 0, MAX_RANK_BONUS)?;
        self.params_mut().set(name, Property::byte(v as u8))
    }

    pub fn friendship(&self) -> i64 {
        self.params().int("FriendshipPoint").unwrap_or(0)
    }

    pub fn set_friendship(&mut self, v: i64) -> Result<()> {
        check("친밀도", v, 0, MAX_FRIENDSHIP)?;
        self.params_mut()
            .set("FriendshipPoint", Property::Int(v as i32))
    }

    /// Which character container holds this pal: palbox, party or a base.
    /// None for a pal out in the world, which is a normal state.
    pub fn container_id(&self) -> Option<Guid> {
        self.params()
            .props("SlotId")?
            .props("ContainerId")?
            .guid("ID")
    }

    pub fn gender(&self) -> &str {
        let g = self.params().str("Gender").unwrap_or("");
        g.strip_prefix(GENDER_PREFIX).unwrap_or(g)
    }

    pub fn set_gender(&mut self, g: &str) -> Result<()> {
        let bare = g.strip_prefix(GENDER_PREFIX).unwrap_or(g);
        if bare != "Male" && bare != "Female" {
            bail!("성별은 Male 또는 Female 이어야 합니다: {g}");
        }
        self.params_mut().set(
            "Gender",
            Property::enumeration("EPalGenderType", &format!("{GENDER_PREFIX}{bare}")),
        )
    }

    /// Awakening Crystal: one boolean. Off removes it, as the game itself
    /// omits the field on an un-awakened pal.
    pub fn is_awakened(&self) -> bool {
        self.params().bool("bIsAwakening") == Some(true)
    }

    pub fn set_awakened(&mut self, on: bool) -> Result<()> {
        let p = self.params_mut();
        if on {
            p.set("bIsAwakening", Property::Bool(true))
        } else {
            p.remove("bIsAwakening");
            Ok(())
        }
    }

    fn strings(&self, name: &str) -> Vec<String> {
        self.params()
            .strings(name)
            .map_or(vec![], |v| v.iter().map(|s| s.value.clone()).collect())
    }

    fn set_strings(&mut self, name: &str, ty: &str, vals: Vec<FString>) -> Result<()> {
        match self.params_mut().strings_mut(name) {
            Some(cur) => *cur = vals,
            None => self.params_mut().set(name, Property::strings(ty, vals))?,
        }
        Ok(())
    }

    pub fn passives(&self) -> Vec<String> {
        self.strings("PassiveSkillList")
    }

    pub fn set_passives(&mut self, ids: &[String]) -> Result<()> {
        if ids.len() > MAX_PASSIVES {
            bail!("패시브는 최대 {MAX_PASSIVES}개까지입니다");
        }
        self.set_strings(
            "PassiveSkillList",
            "NameProperty",
            ids.iter().map(|s| s.as_str().into()).collect(),
        )
    }

    /// Equipped active skills as bare names ("AcidRain").
    pub fn equip_waza(&self) -> Vec<String> {
        self.strings("EquipWaza")
            .into_iter()
            .map(|s| s.trim_start_matches(WAZA_PREFIX).to_string())
            .collect()
    }

    /// Also adds each skill to MasteredWaza: the game equips only what a pal
    /// has learned and drops anything else on load.
    pub fn set_equip_waza(&mut self, ids: &[String]) -> Result<()> {
        if ids.len() > MAX_EQUIP_WAZA {
            bail!("액티브 스킬은 최대 {MAX_EQUIP_WAZA}개까지입니다");
        }
        let q: Vec<String> = ids.iter().map(|i| qualify(i, WAZA_PREFIX)).collect();
        self.set_strings(
            "EquipWaza",
            "EnumProperty",
            q.iter().map(|s| s.as_str().into()).collect(),
        )?;
        let mut mastered = self.strings("MasteredWaza");
        let before = mastered.len();
        for id in q {
            if !mastered.contains(&id) {
                mastered.push(id);
            }
        }
        if mastered.len() > before {
            self.set_strings(
                "MasteredWaza",
                "EnumProperty",
                mastered.iter().map(|s| s.as_str().into()).collect(),
            )?;
        }
        Ok(())
    }

    /// What breaks the game's own limits, in words; empty when the pal is legal.
    /// Unknown ids are reported but never removed by fix_limits: the table can
    /// lag a patch, and stripping a real skill is worse than leaving it.
    pub fn problems(&self) -> Vec<String> {
        let mut out = vec![];
        let mut over = |what: &str, v: i64, lo: i64, hi: i64| {
            if !(lo..=hi).contains(&v) {
                out.push(format!("{what} {v} (허용 {lo}~{hi})"));
            }
        };
        over("레벨", self.level(), 1, MAX_PAL_LEVEL);
        over("응축", self.rank(), 1, MAX_RANK);
        // Not friendship: the game itself writes values past 200,000.
        for t in TALENTS {
            over(t, self.stat(t), 0, MAX_TALENT);
        }
        for t in RANK_BONUSES {
            over(t, self.stat(t), 0, MAX_RANK_BONUS);
        }
        for (job, r) in self.work_bonuses() {
            over(&format!("적성 {job}"), r, 0, MAX_WORK_RANK);
        }
        let p = self.passives();
        if p.len() > MAX_PASSIVES {
            out.push(format!("패시브 {}개 (최대 {MAX_PASSIVES})", p.len()));
        }
        let w = self.equip_waza();
        if w.len() > MAX_EQUIP_WAZA {
            out.push(format!("장착 스킬 {}개 (최대 {MAX_EQUIP_WAZA})", w.len()));
        }
        if crate::paldata::pal(self.character_id()).is_none() {
            out.push(format!("모르는 종족 {}", self.character_id()));
        }
        out.extend(
            p.iter()
                .filter(|x| crate::paldata::passive(x).is_none())
                .map(|x| format!("모르는 패시브 {x}")),
        );
        out.extend(
            w.iter()
                .filter(|x| crate::paldata::skill(x).is_none())
                .map(|x| format!("모르는 스킬 {x}")),
        );
        out
    }

    /// Clamps every out-of-range number into range and trims over-long
    /// passive and skill lists. Returns whether anything changed.
    pub fn fix_limits(&mut self) -> Result<bool> {
        let before = self.problems().len();
        let lv = self.level().clamp(1, MAX_PAL_LEVEL);
        if lv != self.level() {
            self.set_level_and_exp(lv, pal_exp(lv).unwrap_or(0))?;
        }
        if !(1..=MAX_RANK).contains(&self.rank()) {
            self.set_rank(self.rank().clamp(1, MAX_RANK))?;
        }
        for t in TALENTS {
            if !(0..=MAX_TALENT).contains(&self.stat(t)) {
                self.set_talent(t, self.stat(t).clamp(0, MAX_TALENT))?;
            }
        }
        for t in RANK_BONUSES {
            if !(0..=MAX_RANK_BONUS).contains(&self.stat(t)) {
                self.set_rank_bonus(t, self.stat(t).clamp(0, MAX_RANK_BONUS))?;
            }
        }
        for (job, r) in self.work_bonuses() {
            if !(0..=MAX_WORK_RANK).contains(&r) {
                self.set_work_suitability(&job, r.clamp(0, MAX_WORK_RANK))?;
            }
        }
        let p = self.passives();
        if p.len() > MAX_PASSIVES {
            self.set_passives(&p[..MAX_PASSIVES])?;
        }
        let w = self.equip_waza();
        if w.len() > MAX_EQUIP_WAZA {
            self.set_equip_waza(&w[..MAX_EQUIP_WAZA])?;
        }
        Ok(self.problems().len() != before)
    }

    /// Book-granted work ranks, keyed by bare job name.
    pub fn work_bonuses(&self) -> Vec<(String, i64)> {
        self.params().structs(WORK_LIST).map_or(vec![], |list| {
            list.iter()
                .filter_map(|s| {
                    let p = s.props()?;
                    let job = p.str("WorkSuitability")?;
                    Some((
                        job.trim_start_matches(WORK_PREFIX).to_string(),
                        p.int("Rank").unwrap_or(0),
                    ))
                })
                .collect()
        })
    }

    /// Rank 0 removes the job: the game omits a job no book was used on.
    pub fn set_work_suitability(&mut self, job: &str, rank: i64) -> Result<()> {
        check("노동 적성", rank, 0, MAX_WORK_RANK)?;
        let q = qualify(job, WORK_PREFIX);
        let p = self.params_mut();
        if p.get(WORK_LIST).is_none() {
            if rank == 0 {
                return Ok(());
            }
            p.set(
                WORK_LIST,
                Property::struct_array(WORK_LIST, "PalWorkSuitabilityInfo"),
            )?;
        }
        let list = p
            .structs_mut(WORK_LIST)
            .ok_or_else(|| anyhow!("{WORK_LIST} 가 struct 배열이 아닙니다"))?;
        let at = list
            .iter()
            .position(|s| s.props().and_then(|p| p.str("WorkSuitability")) == Some(q.as_str()));
        match at {
            Some(i) if rank == 0 => {
                list.remove(i);
            }
            Some(i) => list[i]
                .props_mut()
                .unwrap()
                .set("Rank", Property::Int(rank as i32))?,
            None if rank > 0 => list.push(StructValue::Props(
                Properties::default()
                    .with(
                        "WorkSuitability",
                        Property::enumeration("EPalWorkSuitability", &q),
                    )
                    .with("Rank", Property::Int(rank as i32)),
            )),
            None => {}
        }
        Ok(())
    }

    // --- player-only fields ---

    pub fn unused_status_point(&self) -> i64 {
        self.params().int("UnusedStatusPoint").unwrap_or(0)
    }

    pub fn set_unused_status_point(&mut self, n: i64) -> Result<()> {
        check("미사용 포인트", n, 0, u16::MAX as i64)?;
        self.params_mut()
            .set("UnusedStatusPoint", Property::UInt16(n as u16))
    }

    /// One status track in save order, keyed by the game's Japanese names.
    pub fn status_points(&self, list: &str) -> Vec<(String, i64)> {
        self.params().structs(list).map_or(vec![], |l| {
            l.iter()
                .filter_map(|s| {
                    let p = s.props()?;
                    Some((
                        p.str("StatusName")?.to_string(),
                        p.int("StatusPoint").unwrap_or(0),
                    ))
                })
                .collect()
        })
    }

    /// Unlike work suitability, zero is kept: the save lists spent-nothing
    /// stats at 0, so absent and zero differ here.
    pub fn set_status_point(&mut self, list: &str, status: &str, value: i64) -> Result<()> {
        check("스테이터스", value, 0, MAX_STATUS_POINT)?;
        let p = self.params_mut();
        if p.get(list).is_none() {
            p.set(
                list,
                Property::struct_array(list, "PalPlayerDataStatusPoint"),
            )?;
        }
        let l = p
            .structs_mut(list)
            .ok_or_else(|| anyhow!("{list} 가 struct 배열이 아닙니다"))?;
        match l
            .iter_mut()
            .filter_map(StructValue::props_mut)
            .find(|p| p.str("StatusName") == Some(status))
        {
            Some(e) => e.set("StatusPoint", Property::Int(value as i32)),
            None => {
                l.push(StructValue::Props(
                    Properties::default()
                        .with("StatusName", Property::name(status))
                        .with("StatusPoint", Property::Int(value as i32)),
                ));
                Ok(())
            }
        }
    }
}

/// Cumulative experience at each pal level (index = level - 1).
const PAL_EXP: [i64; 100] = [
    0, 25, 56, 93, 138, 207, 306, 440, 616, 843, 1131, 1492, 1941, 2495, 3175, 4007, 5021, 6253,
    7747, 9555, 11740, 14378, 17559, 21392, 26007, 31561, 38241, 46272, 55925, 67524, 81458, 98195,
    118294, 142429, 171406, 206194, 247955, 298084, 358255, 430475, 517155, 621186, 746039, 895878,
    1075701, 1291504, 1550483, 1861273, 2234236, 2681807, 3218908, 3863445, 4636905, 5565072,
    6678888, 8015483, 9619412, 11544143, 13853835, 16625481, 19951472, 23942677, 28732138,
    34479507, 41376365, 48273223, 55170081, 62066939, 68963797, 75860655, 82757513, 89654371,
    96551229, 103448087, 110344945, 117241803, 124138661, 131035519, 137932377, 144829235,
    151726093, 158622951, 165519809, 172416667, 179313525, 186210383, 193107241, 200004099,
    206900957, 213797815, 220694673, 227591531, 234488389, 241385247, 248282105, 255178963,
    262075821, 268972679, 275869537, 282766395,
];

/// Players are on a different curve entirely: writing the pal figure onto a
/// player leaves them far above their level, and the game snaps it back on
/// the next exp gain.
const PLAYER_EXP: [i64; 100] = [
    0, 50, 200, 400, 740, 1260, 1960, 2860, 4010, 5510, 7410, 9810, 12810, 16610, 21287, 26640,
    32500, 38867, 47431, 56840, 68784, 81573, 97404, 115094, 136164, 158924, 185064, 212894,
    242414, 273624, 308170, 346399, 388694, 435477, 487215, 544422, 607667, 677577, 754844, 840233,
    934588, 1038842, 1154024, 1281269, 1421830, 1577090, 1748577, 1937977, 2147151, 2378134,
    2633193, 2914828, 3225800, 3569156, 3947260, 4364833, 4824976, 5331215, 5887550, 6498533,
    7169350, 7905913, 8714987, 9604263, 10582213, 11658031, 12845734, 14156947, 15604507, 17202587,
    18966831, 20914510, 23064692, 25438426, 28058950, 30951910, 34145608, 37671270, 41563358,
    45859908, 47456958, 49389388, 51727629, 54556901, 57980320, 62122657, 67134884, 73199679,
    80538080, 89417545, 100161699, 113162125, 128892641, 147926565, 170957613, 198825181,
    232544939, 273345845, 322714941, 382451548,
];

pub fn pal_exp(level: i64) -> Option<i64> {
    PAL_EXP.get(usize::try_from(level - 1).ok()?).copied()
}

pub fn player_exp(level: i64) -> Option<i64> {
    PLAYER_EXP.get(usize::try_from(level - 1).ok()?).copied()
}
