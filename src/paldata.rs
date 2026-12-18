//! Offline reference tables: Korean names, search, icon filenames. Embedded,
//! parsed on first use. No artwork ships, only the game's own file naming.

use serde::Deserialize;
use std::collections::HashMap;
use std::sync::OnceLock;

#[derive(Deserialize, Default)]
#[serde(default)]
pub struct Item {
    #[serde(skip)]
    pub id: String,
    pub name_ko: String,
    pub name_en: String,
    pub icon: String,
    /// The category; a weapon's per-instance record has its category's shape.
    pub type_b: String,
    /// weapon | armor | egg: the shape of its per-instance record, if any.
    pub dynamic: String,
    pub durability: f32,
    pub max_stack_count: i64,
    pub sort_id: i64,
}

#[derive(Deserialize, Default)]
#[serde(default)]
pub struct Pal {
    #[serde(skip)]
    pub id: String,
    pub name_ko: String,
    pub name_en: String,
    pub icon: String,
    pub pal_deck_index: i64,
    pub element_types: Vec<String>,
    /// The partner skill's Korean name, from the game's text tables.
    pub partner_ko: String,
    /// False for the human NPCs stored in the same table.
    pub is_pal: bool,
    pub is_tower_boss: bool,
    pub is_raid_boss: bool,
}

#[derive(Deserialize, Default)]
#[serde(default)]
pub struct Passive {
    #[serde(skip)]
    pub id: String,
    pub name_ko: String,
    pub name_en: String,
    pub desc_ko: String,
    /// The game's tier: 1..5 good, negative bad, 0 untiered.
    pub rank: i64,
}

#[derive(Deserialize, Default)]
#[serde(default)]
pub struct Skill {
    #[serde(skip)]
    pub id: String,
    pub name_ko: String,
    pub name_en: String,
    pub element: String,
    #[serde(rename = "type")]
    pub kind: String,
    pub power: i64,
    /// A species' signature move.
    pub unique: bool,
}

struct Tables {
    items: Vec<Item>,
    pals: Vec<Pal>,
    passives: Vec<Passive>,
    skills: Vec<Skill>,
    work: HashMap<String, HashMap<String, i64>>,
    item_ix: HashMap<String, usize>,
    /// Lowercased: saves spell some ids differently ("bone", "GunPowder2").
    item_fold: HashMap<String, usize>,
    passive_ix: HashMap<String, usize>,
    skill_ix: HashMap<String, usize>,
    /// Lowercased id to index: the save and the table disagree on case.
    pal_fold: HashMap<String, usize>,
}

fn table<T: for<'de> Deserialize<'de>>(json: &str, set_id: fn(&mut T, String)) -> Vec<T> {
    let m: HashMap<String, T> = serde_json::from_str(json).expect("embedded table is malformed");
    m.into_iter()
        .map(|(id, mut v)| {
            set_id(&mut v, id);
            v
        })
        .collect()
}

fn index<T>(v: &[T], id: fn(&T) -> String) -> HashMap<String, usize> {
    v.iter().enumerate().map(|(i, x)| (id(x), i)).collect()
}

/// Entries added ahead of a Korean translation carry only an English name;
/// it stands in for the Korean one everywhere (display, sort, search).
fn ko(ko: &mut String, en: &str) {
    if ko.is_empty() {
        *ko = en.to_string();
    }
}

#[derive(Deserialize, Default)]
#[serde(default)]
pub struct Tech {
    #[serde(skip)]
    pub id: String,
    pub name_ko: String,
    pub level_cap: i64,
    pub is_boss: bool,
    pub cost: i64,
}

fn techs_table() -> &'static Vec<Tech> {
    static T: OnceLock<Vec<Tech>> = OnceLock::new();
    T.get_or_init(|| {
        let mut v = table::<Tech>(include_str!("../data/technologies.json"), |x, id| x.id = id);
        v.sort_by(|a, b| (a.level_cap, a.is_boss, &a.id).cmp(&(b.level_cap, b.is_boss, &b.id)));
        v
    })
}

/// Recipes the technology tree unlocks, by unlock level.
pub fn techs() -> impl Iterator<Item = &'static Tech> {
    techs_table().iter()
}

pub fn tech(id: &str) -> Option<&'static Tech> {
    techs_table().iter().find(|t| t.id == id)
}

fn t() -> &'static Tables {
    static T: OnceLock<Tables> = OnceLock::new();
    T.get_or_init(|| {
        let mut items = table::<Item>(include_str!("../data/items.json"), |x, id| {
            x.id = id;
            ko(&mut x.name_ko, &x.name_en)
        });
        let mut pals = table::<Pal>(include_str!("../data/pals.json"), |x, id| {
            x.id = id;
            ko(&mut x.name_ko, &x.name_en)
        });
        let mut passives = table::<Passive>(include_str!("../data/passives.json"), |x, id| {
            x.id = id;
            ko(&mut x.name_ko, &x.name_en)
        });
        let skills = table::<Skill>(include_str!("../data/skills.json"), |x, id| {
            x.id = id;
            ko(&mut x.name_ko, &x.name_en)
        });
        items.sort_by(|a, b| (a.sort_id, &a.id).cmp(&(b.sort_id, &b.id)));
        // Paldeck order; entries without an index (NPCs, gym pairs at -1/-2) last.
        pals.sort_by_key(|p| (p.pal_deck_index <= 0, p.pal_deck_index, p.id.clone()));
        // Best tier first, detrimental traits last.
        passives.sort_by(|a, b| {
            ((a.rank < 0), -a.rank, &a.name_ko, &a.id).cmp(&(
                (b.rank < 0),
                -b.rank,
                &b.name_ko,
                &b.id,
            ))
        });
        Tables {
            item_ix: index(&items, |x| x.id.clone()),
            item_fold: index(&items, |x| x.id.to_lowercase()),
            passive_ix: index(&passives, |x| x.id.clone()),
            skill_ix: index(&skills, |x| x.id.clone()),
            pal_fold: index(&pals, |x| x.id.to_lowercase()),
            work: serde_json::from_str(include_str!("../data/work_suitability.json"))
                .expect("embedded table is malformed"),
            items,
            pals,
            passives,
            skills,
        }
    })
}

pub fn item(id: &str) -> Option<&'static Item> {
    let t = t();
    let i = t
        .item_ix
        .get(id)
        .or_else(|| t.item_fold.get(&id.to_lowercase()))?;
    Some(&t.items[*i])
}

pub fn passive(id: &str) -> Option<&'static Passive> {
    t().passive_ix.get(id).map(|&i| &t().passives[i])
}

pub fn skill(id: &str) -> Option<&'static Skill> {
    t().skill_ix.get(id).map(|&i| &t().skills[i])
}

fn cut_prefix_fold<'a>(s: &'a str, prefix: &str) -> Option<&'a str> {
    (s.len() >= prefix.len()
        && s.is_char_boundary(prefix.len())
        && s[..prefix.len()].eq_ignore_ascii_case(prefix))
    .then(|| &s[prefix.len()..])
}

fn cut_suffix_fold<'a>(s: &'a str, suffix: &str) -> Option<&'a str> {
    let at = s.len().checked_sub(suffix.len())?;
    (s.is_char_boundary(at) && s[at..].eq_ignore_ascii_case(suffix)).then(|| &s[..at])
}

/// The table entry for a save id. An exact key wins (the table has real BOSS_
/// keys for raid NPCs); otherwise matching is case-insensitive, tries without
/// the alpha BOSS_ prefix, and without a companion _Otomo suffix.
pub fn pal(id: &str) -> Option<&'static Pal> {
    let t = t();
    let find = |s: &str| t.pal_fold.get(&s.to_lowercase()).map(|&i| &t.pals[i]);
    // No two keys collide once lowercased, so trying the id itself first is
    // also the exact match that raid NPCs (real BOSS_ keys) need.
    let rest = cut_prefix_fold(id, "BOSS_");
    [Some(id), rest]
        .into_iter()
        .flatten()
        .find_map(|c| find(c).or_else(|| find(cut_suffix_fold(c, "_Otomo")?)))
}

fn non_empty(s: &str) -> Option<&str> {
    (!s.is_empty()).then_some(s)
}

pub fn pal_name(id: &str) -> Option<&'static str> {
    non_empty(&pal(id)?.name_ko)
}

pub fn item_name(id: &str) -> Option<&'static str> {
    non_empty(&item(id)?.name_ko)
}

pub fn passive_name(id: &str) -> Option<&'static str> {
    non_empty(&passive(id)?.name_ko)
}

pub fn item_icon(id: &str) -> Option<String> {
    Some(format!(
        "{}.webp",
        non_empty(&item(id)?.icon)?.to_lowercase()
    ))
}

/// The artwork base name, per palworld-save-pal's cleanseCharacterId: each
/// marker dropped once, in this order.
fn icon_stem(id: &str) -> String {
    let mut s = id.to_lowercase();
    for cut in ["predator_", "_oilrig", "raid_", "summon_", "_max"] {
        s = s.replacen(cut, "", 1);
    }
    if let Some((head, tail)) = s.rsplit_once('_') {
        if !tail.is_empty() && tail.bytes().all(|c| c.is_ascii_digit()) {
            s = head.to_string();
        }
    }
    for cut in ["boss_", "quest_farmer03_", "_otomo"] {
        s = s.replacen(cut, "", 1);
    }
    s
}

/// Artwork filenames to try, best first. The table's icon field is the
/// generic hooded human for 567 of 809 entries, so it is used only when
/// specific, and offered as a last resort only to actual humans.
pub fn pal_icon_candidates(id: &str) -> Vec<String> {
    let Some(p) = pal(id) else { return vec![] };
    let icon = p.icon.to_lowercase();
    let generic = icon == "t_commonhuman_icon_normal";
    let stem = icon_stem(id);
    let mut out = vec![];
    if !icon.is_empty() && !generic {
        out.push(format!("{icon}.webp"));
    }
    out.push(format!("{stem}.webp"));
    // The game's own texture name, as extracted from the pak.
    out.push(format!("t_{stem}_icon_normal.webp"));
    out.push(format!("t_human_{stem}_icon_normal.webp"));
    if generic && !p.is_pal {
        out.push(format!("{icon}.webp"));
    }
    out
}

/// A species' innate job ranks, keyed by bare job name.
pub fn base_work(id: &str) -> Option<&'static HashMap<String, i64>> {
    t().work.get(&pal(id)?.id)
}

/// Case-insensitive substring match, ignoring spaces: the Korean names are
/// inconsistently spaced ("방랑 상인").
fn matches(q: &str, fields: &[&str]) -> bool {
    let q = q.to_lowercase().replace(' ', "");
    q.is_empty()
        || fields
            .iter()
            .any(|f| f.to_lowercase().replace(' ', "").contains(&q))
}

pub fn search_items(q: &str) -> impl Iterator<Item = &'static Item> + '_ {
    t().items
        .iter()
        .filter(move |x| matches(q.trim(), &[&x.id, &x.name_ko, &x.name_en]))
}

pub fn items_of_type(type_b: &str) -> impl Iterator<Item = &'static Item> + '_ {
    t().items.iter().filter(move |x| x.type_b == type_b)
}

pub fn search_pals(q: &str) -> impl Iterator<Item = &'static Pal> + '_ {
    t().pals
        .iter()
        .filter(move |x| matches(q.trim(), &[&x.id, &x.name_ko, &x.name_en]))
}

pub fn search_passives(q: &str) -> impl Iterator<Item = &'static Passive> + '_ {
    t().passives
        .iter()
        .filter(move |x| matches(q.trim(), &[&x.id, &x.name_ko, &x.name_en]))
}

/// Ordinary skills before signature moves, then by Korean name.
pub fn search_skills(q: &str) -> Vec<&'static Skill> {
    let mut out: Vec<_> = t()
        .skills
        .iter()
        .filter(|x| matches(q.trim(), &[&x.id, &x.name_ko, &x.name_en]))
        .collect();
    out.sort_by(|a, b| (a.unique, &a.name_ko).cmp(&(b.unique, &b.name_ko)));
    out
}

/// The thirteen jobs, in the game's own order.
pub const WORK: [(&str, &str); 13] = [
    ("EmitFlame", "불 붙이기"),
    ("Watering", "물 주기"),
    ("Seeding", "파종"),
    ("GenerateElectricity", "발전"),
    ("Handcraft", "손재주"),
    ("Collection", "채집"),
    ("Deforest", "벌목"),
    ("Mining", "채굴"),
    ("OilExtraction", "석유 채굴"),
    ("ProductMedicine", "약품 제작"),
    ("Cool", "냉각"),
    ("Transport", "운반"),
    ("MonsterFarm", "목장"),
];

/// Player status keys (Japanese in the save) with our Korean labels.
pub const STATUS_POINTS: [(&str, &str); 11] = [
    ("最大HP", "최대 체력"),
    ("最大SP", "최대 스태미나"),
    ("攻撃力", "공격력"),
    ("所持重量", "소지 중량"),
    ("捕獲率", "포획률"),
    ("作業速度", "작업 속도"),
    ("食料腐敗低減", "음식 부패 감소"),
    ("ジャンプ力", "점프력"),
    ("パルスフィアホーミング", "팰 스피어 유도"),
    ("経験値ボーナス", "경험치 보너스"),
    ("移動速度アップ", "이동 속도"),
];

/// Relic types seen across a live save, capture power first.
pub const RELICS: [(&str, &str); 13] = [
    ("CapturePower", "포획률 (힘의 석상)"),
    ("MoveSpeed", "이동 속도"),
    ("ClimbSpeed", "등반 속도"),
    ("SwimSpeed", "수영 속도"),
    ("GliderSpeed", "글라이더 속도"),
    ("JumpPower", "점프력"),
    ("StaminaReduction", "스태미나 소모 감소"),
    ("HungerReduction", "허기 감소"),
    ("FoodDecayReduction", "음식 부패 감소"),
    ("StatusAilmentResist", "상태이상 저항"),
    ("SphereHoming", "팰 스피어 유도"),
    ("ExpBonus", "경험치 보너스"),
    ("RainbowPassiveRate", "무지개 패시브 확률"),
];

pub fn label(table: &[(&'static str, &'static str)], id: &str) -> Option<&'static str> {
    table.iter().find(|(k, _)| *k == id).map(|(_, v)| *v)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn save_ids_resolve_to_table_entries() {
        assert_eq!(
            pal("BOSS_IceHorse_Dark").map(|p| p.id.as_str()),
            Some("IceHorse_Dark")
        );
        assert_eq!(
            pal("SheepBall").map(|p| p.id.as_str()),
            pal("Sheepball").map(|p| p.id.as_str())
        );
        assert!(pal("KingWhale_Otomo").is_some());
        assert!(pal("NoSuchPal").is_none());
        assert!(item_name("Wood").is_some());
        // 1.1.0 entry, Korean from the game's own text table.
        assert_eq!(
            item_name("PalEgg_WorldTreeDragon_01"),
            Some("제로버스의 알")
        );
        // The game ignores case; saves hold "bone" for the table's "Bone".
        assert_eq!(item("bone").map(|i| i.id.as_str()), Some("Bone"));
    }

    #[test]
    fn icon_stems() {
        assert_eq!(icon_stem("BOSS_IceHorse_Dark"), "icehorse_dark");
        assert_eq!(icon_stem("Raid_Sheepball_2"), "sheepball");
    }

    #[test]
    fn search_ignores_spacing() {
        assert!(matches("방랑상인", &["방랑 상인"]));
        assert!(!matches("xyz", &["abc"]));
    }
}
