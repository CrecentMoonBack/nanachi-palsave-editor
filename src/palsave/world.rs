//! Level.sav: characters, item and pal containers, guilds and base camps, and
//! the edits that have to touch several of them at once.

use super::{CharacterRaw, DpsStore, Pal, MAX_PASSIVES, MAX_RANK};
use crate::gvas::{
    self, FString, Guid, Map, MapValue, Properties, Property, Reader, SetValues, StructValue,
    Writer,
};
use crate::paldata;
use anyhow::{anyhow, bail, Context, Result};
use std::collections::HashSet;

/// One ordinary pal's record with everything identifying stripped, so a pal
/// can be added to a save that has none to clone.
const DONOR_TEMPLATE: &[u8] = include_bytes!("../../data/donor_pal.bin");
/// A pal container slot's version stamp, for a box with no slot to copy from.
const SLOT_VERSION_DATA: [u8; 24] = [
    0x01, 0x00, 0x00, 0x00, 0x38, 0x0b, 0x00, 0xde, 0x49, 0x49, 0xd7, 0xce, 0x97, 0xdf, 0x2d, 0x99,
    0xc0, 0xc1, 0xc3, 0x69, 0x01, 0x00, 0x00, 0x00,
];
/// FTransform: a quaternion and two vectors, all doubles.
const TRANSFORM: usize = 80;
const MODULE_ITEM_CONTAINER: &str = "EPalMapObjectConcreteModelModuleType::ItemContainer";

/// A character record. `World::chars[i]` always mirrors entry i of
/// CharacterSaveParameterMap; every add and remove keeps the two in step.
pub struct Char {
    /// The map key's PlayerUId: a player's own id, zero for every pal.
    pub player_uid: Guid,
    pub instance_id: Guid,
    pub pal: Pal,
}

pub struct World {
    pub file: gvas::File,
    pub chars: Vec<Char>,
}

/// One occupied item slot. Slots are sparse: only occupied ones exist.
#[derive(Clone, Debug)]
pub struct ItemSlot {
    pub index: i32,
    pub count: i32,
    pub static_id: FString,
    pub created_world_id: Guid,
    /// Keys the DynamicItemSaveData record of a weapon or armour piece.
    pub local_id: Guid,
    pub trailing: Vec<u8>,
}

impl ItemSlot {
    /// An empty blob is an empty slot.
    fn decode(b: &[u8]) -> Result<Option<Self>> {
        if b.is_empty() {
            return Ok(None);
        }
        let mut r = Reader::new(b);
        Ok(Some(ItemSlot {
            index: r.i32()?,
            count: r.i32()?,
            static_id: r.fstring()?,
            created_world_id: r.guid()?,
            local_id: r.guid()?,
            trailing: r.rest().to_vec(),
        }))
    }

    fn encode(&self) -> Vec<u8> {
        let mut w = Writer::default();
        w.i32(self.index);
        w.i32(self.count);
        w.fstring(&self.static_id);
        w.guid(&self.created_world_id);
        w.guid(&self.local_id);
        w.raw(&self.trailing);
        w.0
    }

    pub fn is_empty(&self) -> bool {
        matches!(self.static_id.value.as_str(), "" | "None") || self.count <= 0
    }
}

/// A slot of a pal container (palbox, party, base roster).
#[derive(Clone, Debug)]
struct PalSlot {
    player_uid: Guid,
    instance: Guid,
    permission: u8,
    unknown: Vec<u8>,
}

impl PalSlot {
    fn decode(b: &[u8]) -> Option<Self> {
        let mut r = Reader::new(b);
        Some(PalSlot {
            player_uid: r.guid().ok()?,
            instance: r.guid().ok()?,
            permission: r.u8().ok()?,
            unknown: r.rest().to_vec(),
        })
    }

    fn encode(&self) -> Vec<u8> {
        let mut w = Writer::default();
        w.guid(&self.player_uid);
        w.guid(&self.instance);
        w.u8(self.permission);
        w.raw(&self.unknown);
        w.0
    }
}

/// The head of a guild blob: group id, a name, then the (owner, instance)
/// handle of every character the guild owns. The tail after it changed shape
/// between game versions and is never parsed.
#[derive(Clone)]
struct Roster {
    group: Guid,
    count_at: usize,
    handles: Vec<(Guid, Guid)>,
    end: usize,
}

fn roster(b: &[u8]) -> Option<Roster> {
    let mut r = Reader::new(b);
    let group = r.guid().ok()?;
    r.fstring().ok()?;
    let count_at = r.pos;
    let n = r.u32().ok()?;
    let handles = (0..n)
        .map(|_| Some((r.guid().ok()?, r.guid().ok()?)))
        .collect::<Option<_>>()?;
    Some(Roster {
        group,
        count_at,
        handles,
        end: r.pos,
    })
}

/// A guild member as the guild blob records it.
#[derive(Clone, Debug)]
pub struct GuildMember {
    pub uid: Guid,
    /// FDateTime ticks of the last login; compare with World::now_ticks.
    pub last_online: i64,
    pub name: String,
    /// EPalGuildRole; 0 in the pre-2026-07 layout, which has none.
    pub role: u8,
}

pub struct Guild {
    pub id: Guid,
    pub name: String,
    pub admin: Guid,
    pub members: Vec<GuildMember>,
}

/// Byte offsets into a guild blob (EPalGroupType::Guild), after palsav's
/// group.py. Two tail layouts exist with no version flag: the 2026-07 one adds
/// chest roles and a per-member role byte; the one that ends exactly at EOF wins.
struct GuildLayout {
    roster: Roster,
    admin_at: usize,
    /// Offset of the member array's u32 count; members follow.
    members_at: usize,
    members_end: usize,
    /// Each member's byte span.
    spans: Vec<(usize, usize)>,
    v2: bool,
}

fn guild_layout(b: &[u8]) -> Option<(Guild, GuildLayout)> {
    let roster = roster(b)?;
    let mut r = Reader::new(b);
    r.take(roster.end).ok()?;
    r.take(1 + 4).ok()?; // org type, leading bytes
    let n = r.u32().ok()? as usize;
    r.take(16 * n).ok()?; // base ids
    r.take(8).ok()?; // unknown, base camp level
    let n = r.u32().ok()? as usize;
    r.take(16 * n).ok()?; // base camp point ids
    let name = r.fstring().ok()?.value;
    r.take(16).ok()?; // last renamer
    let n = r.u32().ok()? as usize;
    r.take(60 * n).ok()?; // map markers
    let tail = r.pos;
    let try_tail = |v2: bool| -> Option<(Guid, Vec<GuildMember>, GuildLayout)> {
        let mut r = Reader::new(b);
        r.take(tail).ok()?;
        if v2 {
            let n = r.u32().ok()? as usize;
            r.take(n + 4).ok()?; // chest roles, unknown i32
        }
        let admin_at = r.pos;
        let admin = r.guid().ok()?;
        let members_at = r.pos;
        let n = r.u32().ok()?;
        let mut members = vec![];
        let mut spans = vec![];
        for _ in 0..n {
            let s = r.pos;
            let uid = r.guid().ok()?;
            let last_online = r.i64().ok()?;
            let name = r.fstring().ok()?.value;
            let role = if v2 { r.u8().ok()? } else { 0 };
            spans.push((s, r.pos));
            members.push(GuildMember {
                uid,
                last_online,
                name,
                role,
            });
        }
        let members_end = r.pos;
        if v2 {
            let n = r.u32().ok()?;
            for _ in 0..n {
                r.take(1).ok()?;
                let k = r.u32().ok()? as usize;
                r.take(k).ok()?;
            }
        }
        r.take(4).ok()?;
        (r.pos == b.len()).then_some((
            admin,
            members,
            GuildLayout {
                roster: roster.clone(),
                admin_at,
                members_at,
                members_end,
                spans,
                v2,
            },
        ))
    };
    let (admin, members, layout) = try_tail(true).or_else(|| try_tail(false))?;
    Some((
        Guild {
            id: roster.group,
            name,
            admin,
            members,
        },
        layout,
    ))
}

const ROLE_MASTER: u8 = 1;
const ROLE_MEMBER: u8 = 3;

fn member_bytes(m: &GuildMember, v2: bool) -> Vec<u8> {
    let mut w = Writer::default();
    w.guid(&m.uid);
    w.i64(m.last_online);
    w.fstring(&m.name.as_str().into());
    if v2 {
        w.u8(m.role);
    }
    w.0
}

fn without_member(b: &[u8], l: &GuildLayout, i: usize) -> Vec<u8> {
    let (s, e) = l.spans[i];
    let n = l.spans.len() as u32 - 1;
    [
        &b[..l.members_at],
        &n.to_le_bytes(),
        &b[l.members_at + 4..s],
        &b[e..],
    ]
    .concat()
}

/// Drops the roster handles for the given instances. A handle's first guid is
/// the character's map key PlayerUId (zero for most pals), not its owner.
fn without_handles(b: &[u8], drop: &HashSet<Guid>) -> Vec<u8> {
    let Some(r) = roster(b) else {
        return b.to_vec();
    };
    let keep: Vec<_> = r
        .handles
        .iter()
        .filter(|(_, i)| !drop.contains(i))
        .collect();
    let mut w = Writer::default();
    w.raw(&b[..r.count_at]);
    w.u32(keep.len() as u32);
    for (o, i) in keep {
        w.guid(o);
        w.guid(i);
    }
    w.raw(&b[r.end..]);
    w.0
}

fn with_member_and_handles(
    b: &[u8],
    l: &GuildLayout,
    m: &GuildMember,
    handles: &[(Guid, Guid)],
) -> Vec<u8> {
    let r = &l.roster;
    let n = l.spans.len() as u32 + 1;
    let mut w = Writer::default();
    w.raw(&b[..r.count_at]);
    w.u32((r.handles.len() + handles.len()) as u32);
    w.raw(&b[r.count_at + 4..r.end]);
    for (o, i) in handles {
        w.guid(o);
        w.guid(i);
    }
    w.raw(&b[r.end..l.members_at]);
    w.u32(n);
    w.raw(&b[l.members_at + 4..l.members_end]);
    w.raw(&member_bytes(m, l.v2));
    w.raw(&b[l.members_end..]);
    w.0
}

pub struct BaseCamp {
    pub id: Guid,
    pub name: String,
    pub guild: Guid,
    /// The character container holding the camp's workers.
    pub container: Guid,
}

/// A base camp structure that holds items (chest, furnace, feed bin...).
pub struct CampStorage {
    pub camp: Guid,
    pub container: Guid,
    /// The game's own object name, e.g. "ItemChest_04".
    pub kind: String,
}

/// What a new pal should be.
pub struct NewPal {
    pub species: String,
    pub level: i64,
    pub rank: i64,
    pub talents: Vec<(String, i64)>,
    pub passives: Vec<String>,
    pub alpha: bool,
    /// "Male", "Female", or empty to keep the donor's.
    pub gender: String,
    /// Empty for none.
    pub nickname: String,
    pub owner: Guid,
    pub container: Guid,
}

fn key_guid(k: &MapValue, field: &str) -> Option<Guid> {
    k.props()?.guid(field)
}

impl World {
    pub fn decode(raw: &[u8]) -> Result<World> {
        let file = gvas::File::decode(raw)?;
        let ws = file
            .root
            .props("worldSaveData")
            .ok_or_else(|| anyhow!("Level.sav 가 아닙니다 (worldSaveData 없음)"))?;
        let map = ws
            .map("CharacterSaveParameterMap")
            .ok_or_else(|| anyhow!("CharacterSaveParameterMap 이 없습니다"))?;
        let chars = map
            .entries
            .iter()
            .enumerate()
            .map(|(i, (k, v))| {
                let raw = v
                    .props()
                    .and_then(|p| p.bytes("RawData"))
                    .ok_or_else(|| anyhow!("RawData 없음"));
                let pal = raw
                    .and_then(CharacterRaw::decode)
                    .and_then(Pal::new)
                    .with_context(|| format!("캐릭터 {i}"))?;
                Ok(Char {
                    player_uid: key_guid(k, "PlayerUId").unwrap_or_default(),
                    instance_id: key_guid(k, "InstanceId").unwrap_or_default(),
                    pal,
                })
            })
            .collect::<Result<_>>()?;
        Ok(World { file, chars })
    }

    /// Re-encodes every character blob into the tree, then the whole archive.
    /// Untouched blobs come back byte-identical, so there is nothing to track.
    pub fn encode(&mut self) -> Vec<u8> {
        let ws = self
            .file
            .root
            .props_mut("worldSaveData")
            .expect("checked in decode");
        let map = ws
            .map_mut("CharacterSaveParameterMap")
            .expect("checked in decode");
        for ((_, v), c) in map.entries.iter_mut().zip(&self.chars) {
            if let Some(b) = v.props_mut().and_then(|p| p.bytes_mut("RawData")) {
                *b = c.pal.raw.encode();
            }
        }
        self.file.encode()
    }

    fn ws(&self) -> &Properties {
        self.file
            .root
            .props("worldSaveData")
            .expect("checked in decode")
    }

    fn ws_mut(&mut self) -> &mut Properties {
        self.file
            .root
            .props_mut("worldSaveData")
            .expect("checked in decode")
    }

    fn map_mut(&mut self, name: &str) -> Result<&mut Map> {
        self.ws_mut()
            .map_mut(name)
            .ok_or_else(|| anyhow!("worldSaveData 에 {name} 이 없습니다"))
    }

    fn map_values(&self, name: &str) -> impl Iterator<Item = &Properties> {
        self.ws()
            .map(name)
            .into_iter()
            .flat_map(|m| m.entries.iter().filter_map(|(_, v)| v.props()))
    }

    pub fn players(&self) -> impl Iterator<Item = &Char> {
        self.chars.iter().filter(|c| c.pal.is_player())
    }

    pub fn pals_owned_by(&self, owner: Guid) -> impl Iterator<Item = &Char> {
        self.chars
            .iter()
            .filter(move |c| !c.pal.is_player() && c.pal.owner() == Some(owner))
    }

    pub fn char_mut(&mut self, instance: Guid) -> Result<&mut Char> {
        self.chars
            .iter_mut()
            .find(|c| c.instance_id == instance)
            .ok_or_else(|| anyhow!("팰을 찾을 수 없습니다: {instance}"))
    }

    fn char_index(&self, instance: Guid) -> Result<usize> {
        self.chars
            .iter()
            .position(|c| c.instance_id == instance)
            .ok_or_else(|| anyhow!("팰을 찾을 수 없습니다: {instance}"))
    }

    // --- item containers ---------------------------------------------------------

    fn item_container(&self, id: Guid) -> Option<&Properties> {
        // ponytail: linear scan of ~11k containers per call; index them if it ever shows up in a profile.
        let m = self.ws().map("ItemContainerSaveData")?;
        m.entries
            .iter()
            .find(|(k, _)| key_guid(k, "ID") == Some(id))
            .and_then(|(_, v)| v.props())
    }

    pub fn has_container(&self, id: Guid) -> bool {
        self.item_container(id).is_some()
    }

    /// The occupied slots of an item container, in array order.
    pub fn container_items(&self, id: Guid) -> Vec<ItemSlot> {
        let elems = self.item_container(id).and_then(|c| c.structs("Slots"));
        elems
            .into_iter()
            .flatten()
            .filter_map(|e| {
                ItemSlot::decode(e.props()?.bytes("RawData")?)
                    .ok()
                    .flatten()
            })
            .collect()
    }

    /// How many item slots the save holds, for the summary line.
    pub fn item_slot_count(&self) -> usize {
        self.map_values("ItemContainerSaveData")
            .filter_map(|c| c.structs("Slots"))
            .map(Vec::len)
            .sum()
    }

    /// Decodes a container's slots, lets `f` edit them, and writes them back.
    /// Slots `f` appends become new array elements shaped like the last one.
    /// Nothing is written if `f` fails.
    fn edit_container<R>(
        &mut self,
        id: Guid,
        f: impl FnOnce(&mut Vec<ItemSlot>, i32) -> Result<R>,
    ) -> Result<R> {
        let m = self.map_mut("ItemContainerSaveData")?;
        let c = m
            .entries
            .iter_mut()
            .find(|(k, _)| key_guid(k, "ID") == Some(id))
            .and_then(|(_, v)| v.props_mut());
        let c = c.ok_or_else(|| anyhow!("보관함 {id} 이 없습니다"))?;
        let declared = c.int("SlotNum").unwrap_or(0) as i32;
        let elems = c
            .structs_mut("Slots")
            .ok_or_else(|| anyhow!("보관함 {id} 에 슬롯 배열이 없습니다"))?;

        let mut slots = vec![];
        let mut at = vec![];
        for (i, e) in elems.iter().enumerate() {
            if let Some(Ok(Some(s))) = e
                .props()
                .and_then(|p| p.bytes("RawData"))
                .map(ItemSlot::decode)
            {
                slots.push(s);
                at.push(i);
            }
        }
        let existing = slots.len();
        // SlotNum is occasionally absent; never hand out fewer than exist.
        let r = f(&mut slots, declared.max(elems.len() as i32))?;

        for (s, &i) in slots.iter().zip(&at) {
            if let Some(b) = elems[i].props_mut().and_then(|p| p.bytes_mut("RawData")) {
                *b = s.encode();
            }
        }
        if slots.len() > existing {
            let template = elems
                .last()
                .and_then(StructValue::props)
                .ok_or_else(|| anyhow!("보관함 {id} 에 본뜰 슬롯이 없습니다"))?;
            let cvd = template.get("CustomVersionData").cloned();
            for s in &slots[existing..] {
                let mut p = Properties::default().with("RawData", Property::bytes(s.encode()));
                if let Some(cv) = cvd.clone() {
                    p = p.with("CustomVersionData", cv);
                }
                elems.push(StructValue::Props(p));
            }
        }
        Ok(r)
    }

    /// Sets every stack of an item; never creates one.
    pub fn set_item_count(&mut self, id: Guid, item: &str, count: i32) -> Result<()> {
        if count < 0 {
            bail!("개수는 음수일 수 없습니다");
        }
        self.edit_container(id, |slots, _| {
            let mut hit = false;
            for s in slots.iter_mut().filter(|s| s.static_id.value == item) {
                s.count = count;
                hit = true;
            }
            if !hit {
                bail!("보관함에 {item} 이 없습니다");
            }
            Ok(())
        })
    }

    /// Sets one stack, addressed by slot. A container can hold the same item
    /// twice, so anything driven by clicking a stack must come through here.
    /// Zero empties the slot.
    pub fn set_slot_count(&mut self, id: Guid, slot: i32, count: i32) -> Result<()> {
        if count < 0 {
            bail!("개수는 음수일 수 없습니다");
        }
        self.edit_container(id, |slots, _| {
            let s = slots
                .iter_mut()
                .find(|s| s.index == slot)
                .ok_or_else(|| anyhow!("{slot}번 슬롯이 없습니다"))?;
            s.count = count;
            Ok(())
        })
    }

    /// Adds a stackable item: tops up existing stacks to `max_stack`, then
    /// fills empty or new slots. Returns the last slot touched. `max_stack`
    /// 0 means unknown: one stack, no cap.
    pub fn give_item(&mut self, id: Guid, item: &str, count: i32, max_stack: i32) -> Result<i32> {
        if count <= 0 {
            bail!("개수는 1 이상이어야 합니다");
        }
        let cap = if max_stack > 0 { max_stack } else { i32::MAX };
        self.edit_container(id, |slots, capacity| {
            let mut remaining = count;
            let mut last = None;
            for s in slots.iter_mut().filter(|s| s.static_id.value == item) {
                let add = (cap - s.count).clamp(0, remaining);
                if add > 0 {
                    s.count += add;
                    remaining -= add;
                    last = Some(s.index);
                }
            }
            while remaining > 0 {
                let put = remaining.min(cap);
                match place(slots, capacity, item, put, Guid::ZERO) {
                    Some(i) => last = Some(i),
                    None => break,
                }
                remaining -= put;
            }
            // Partial success (some placed) is still success.
            last.ok_or_else(|| anyhow!("보관함이 가득 찼습니다 (용량 {capacity})"))
        })
    }

    /// Adds one weapon, tool or armour piece. These are objects, not stacks:
    /// each needs its own DynamicItemSaveData record (durability, ammo, shield
    /// charge), cloned from `donor`, an item of the same category the save
    /// already holds. Without it a weapon cannot reload.
    /// `donor`: an item of the same category already in the save whose record
    /// tail is copied; None builds a fresh one from the item table.
    pub fn give_instanced_item(
        &mut self,
        id: Guid,
        item: &str,
        donor: Option<&str>,
    ) -> Result<i32> {
        if !self.has_container(id) {
            bail!("보관함 {id} 이 없습니다");
        }
        // Tail first, slot second, record last: a failure at any step leaves
        // no orphan record and no slot pointing at a missing one.
        let tail = match donor {
            None => self.fresh_tail(item)?,
            Some(d) => self
                .dynamic_tail(d)
                .ok_or_else(|| anyhow!("세이브에 {d} 이 없어 {item} 을 만들 수 없습니다"))?,
        };
        if self.ws().structs("DynamicItemSaveData").is_none() {
            bail!("DynamicItemSaveData 가 없습니다");
        }
        let local = Guid::random();
        let slot = self.edit_container(id, |slots, capacity| {
            place(slots, capacity, item, 1, local)
                .ok_or_else(|| anyhow!("보관함이 가득 찼습니다 (용량 {capacity})"))
        })?;
        self.push_dynamic(item, local, &tail)?;
        Ok(slot)
    }

    // --- dynamic (per-instance) items ------------------------------------------------

    /// Each record is [16 zero bytes][LocalID][FString item id][category-specific tail].
    fn dynamic_record_id(b: &[u8]) -> Option<(String, &[u8])> {
        let mut r = Reader::new(b);
        r.take(32).ok()?;
        let id = r.fstring().ok()?.value;
        Some((id, r.rest()))
    }

    pub fn has_dynamic_item(&self, item: &str) -> bool {
        let list = self.ws().structs("DynamicItemSaveData");
        list.into_iter().flatten().any(|e| {
            e.props()
                .and_then(|p| p.bytes("RawData"))
                .and_then(Self::dynamic_record_id)
                .is_some_and(|(id, _)| id == item)
        })
    }

    /// A record tail for a category the save has no example of, in the
    /// current (1.x) layout: weapon = [0;4] durability bullets [passives]
    /// FString("None") [0;4]; armor = [0;4] durability [0;4].
    fn fresh_tail(&self, item: &str) -> Result<Vec<u8>> {
        let info = paldata::item(item).ok_or_else(|| anyhow!("모르는 아이템 {item}"))?;
        // A pre-1.0 save stores 12-byte weapon tails; writing the new layout
        // into it would corrupt the item. ponytail: checks weapons only.
        let legacy = self
            .ws()
            .structs("DynamicItemSaveData")
            .into_iter()
            .flatten()
            .any(|e| {
                e.props()
                    .and_then(|p| p.bytes("RawData"))
                    .and_then(Self::dynamic_record_id)
                    .is_some_and(|(id, t)| {
                        paldata::item(&id).is_some_and(|i| i.dynamic == "weapon") && t.len() != 29
                    })
            });
        let mut w = Writer::default();
        match info.dynamic.as_str() {
            _ if legacy => bail!("구버전 세이브라 {item} 을(를) 새로 만들 수 없습니다. 같은 계열 아이템을 게임에서 하나 얻은 뒤 다시 시도하세요"),
            "weapon" => {
                w.raw(&[0; 4]);
                w.f32(info.durability);
                w.i32(0);
                w.u32(0);
                w.fstring(&"None".into());
                w.raw(&[0; 4]);
            }
            "armor" => {
                w.raw(&[0; 4]);
                w.f32(info.durability);
                w.raw(&[0; 4]);
            }
            _ => bail!("{item} 은(는) 세이브에 같은 계열 아이템이 있어야 만들 수 있습니다 (알 등). 게임에서 하나 얻은 뒤 다시 시도하세요"),
        }
        Ok(w.0)
    }

    fn dynamic_tail(&self, donor: &str) -> Option<Vec<u8>> {
        self.ws()
            .structs("DynamicItemSaveData")?
            .iter()
            .filter_map(|e| Self::dynamic_record_id(e.props()?.bytes("RawData")?))
            .find(|(id, _)| id == donor)
            .map(|(_, tail)| tail.to_vec())
    }

    fn push_dynamic(&mut self, item: &str, local: Guid, tail: &[u8]) -> Result<()> {
        let list = self
            .ws_mut()
            .structs_mut("DynamicItemSaveData")
            .ok_or_else(|| anyhow!("DynamicItemSaveData 가 없습니다"))?;
        let cvd = list
            .first()
            .and_then(|e| e.props()?.get("CustomVersionData").cloned());
        let mut w = Writer::default();
        w.raw(&[0; 16]);
        w.guid(&local);
        w.fstring(&item.into());
        w.raw(tail);
        let mut p = Properties::default().with("RawData", Property::bytes(w.0));
        if let Some(cv) = cvd {
            p = p.with("CustomVersionData", cv);
        }
        list.push(StructValue::Props(p));
        Ok(())
    }

    // --- pal containers -----------------------------------------------------------

    fn pal_container_mut(&mut self, id: Guid) -> Result<&mut Properties> {
        let m = self.map_mut("CharacterContainerSaveData")?;
        let c = m
            .entries
            .iter_mut()
            .find(|(k, _)| key_guid(k, "ID") == Some(id))
            .and_then(|(_, v)| v.props_mut());
        c.ok_or_else(|| anyhow!("팰 컨테이너 {id} 가 없습니다"))
    }

    /// (capacity, used slot indices). The index is the slot's own SlotIndex,
    /// never its array position, which in a real save disagree.
    fn pal_container(&self, id: Guid) -> Option<(i32, Vec<i32>)> {
        let m = self.ws().map("CharacterContainerSaveData")?;
        let c = m
            .entries
            .iter()
            .find(|(k, _)| key_guid(k, "ID") == Some(id))
            .and_then(|(_, v)| v.props())?;
        let used = c
            .structs("Slots")?
            .iter()
            .filter_map(|e| e.props()?.int("SlotIndex"))
            .map(|i| i as i32)
            .collect();
        Some((c.int("SlotNum").unwrap_or(0) as i32, used))
    }

    /// Free slots in a pal container.
    pub fn pal_container_space(&self, id: Guid) -> Option<i32> {
        self.pal_container(id)
            .map(|(cap, used)| cap - used.len() as i32)
    }

    fn free_pal_slot(&self, id: Guid) -> Result<i32> {
        let (cap, used) = self
            .pal_container(id)
            .ok_or_else(|| anyhow!("팰 컨테이너 {id} 가 없습니다"))?;
        (0..cap)
            .find(|i| !used.contains(i))
            .ok_or_else(|| anyhow!("팰박스가 가득 찼습니다 ({cap}칸)"))
    }

    /// The container's pointer at a pal. Its SlotIndex must equal the pal's own
    /// SlotId index, or every added pal claims the same slot and the game
    /// deletes all but one on load. PlayerUId stays zero, as on every real
    /// pal slot; writing the owner here gets the pal culled.
    fn append_pal_slot(&mut self, container: Guid, index: i32, instance: Guid) -> Result<()> {
        let c = self.pal_container_mut(container)?;
        let elems = c
            .structs_mut("Slots")
            .ok_or_else(|| anyhow!("팰 컨테이너에 슬롯 배열이 없습니다"))?;
        // Permission and trailer copied from an occupied slot: their meaning is
        // unknown, and an occupied slot is a working example.
        let model = elems
            .iter()
            .filter_map(|e| PalSlot::decode(e.props()?.bytes("RawData")?))
            .find(|s| !s.instance.is_zero());
        let slot = PalSlot {
            player_uid: Guid::ZERO,
            instance,
            permission: model.as_ref().map_or(0, |s| s.permission),
            unknown: model.map_or(vec![0; 5], |s| s.unknown),
        };
        let cvd = elems
            .first()
            .and_then(|e| e.props()?.get("CustomVersionData").cloned());
        elems.push(StructValue::Props(
            Properties::default()
                .with("SlotIndex", Property::Int(index))
                .with("RawData", Property::bytes(slot.encode()))
                .with(
                    "CustomVersionData",
                    cvd.unwrap_or_else(|| Property::bytes(SLOT_VERSION_DATA.to_vec())),
                ),
        ));
        Ok(())
    }

    fn remove_pal_slot(&mut self, instance: Guid) {
        let Some(m) = self.ws_mut().map_mut("CharacterContainerSaveData") else {
            return;
        };
        for (_, v) in &mut m.entries {
            let Some(elems) = v.props_mut().and_then(|p| p.structs_mut("Slots")) else {
                continue;
            };
            let hit = elems.iter().position(|e| {
                e.props()
                    .and_then(|p| p.bytes("RawData"))
                    .and_then(PalSlot::decode)
                    .is_some_and(|s| s.instance == instance)
            });
            if let Some(i) = hit {
                elems.remove(i);
                return;
            }
        }
    }

    // --- guilds and camps ------------------------------------------------------------

    pub fn guilds(&self) -> Vec<Guild> {
        self.map_values("GroupSaveDataMap")
            .filter(|p| p.str("GroupType") == Some("EPalGroupType::Guild"))
            .filter_map(|p| guild_layout(p.bytes("RawData")?).map(|(g, _)| g))
            .collect()
    }

    /// Rewrites guild `id`'s blob with `f`, which sees it parsed.
    fn edit_guild(
        &mut self,
        id: Guid,
        f: impl FnOnce(&Guild, &GuildLayout, &[u8]) -> Result<Vec<u8>>,
    ) -> Result<()> {
        let m = self.map_mut("GroupSaveDataMap")?;
        for (_, v) in &mut m.entries {
            let Some(b) = v.props_mut().and_then(|p| p.bytes_mut("RawData")) else {
                continue;
            };
            if let Some((g, l)) = guild_layout(b).filter(|(g, _)| g.id == id) {
                *b = f(&g, &l, b)?;
                return Ok(());
            }
        }
        bail!("길드 {id} 가 없습니다")
    }

    /// Makes `uid` the guild master; the old master becomes a member.
    pub fn set_guild_admin(&mut self, guild: Guid, uid: Guid) -> Result<()> {
        self.edit_guild(guild, |g, l, b| {
            if !g.members.iter().any(|m| m.uid == uid) {
                bail!("{uid} 는 이 길드원이 아닙니다");
            }
            let mut out = b.to_vec();
            out[l.admin_at..l.admin_at + 16].copy_from_slice(&uid.0);
            if l.v2 {
                for (m, (_, end)) in g.members.iter().zip(&l.spans) {
                    if m.uid == uid {
                        out[end - 1] = ROLE_MASTER;
                    } else if m.uid == g.admin {
                        out[end - 1] = ROLE_MEMBER;
                    }
                }
            }
            Ok(out)
        })
    }

    /// Moves a player, with every pal they own, into another guild. The
    /// roster handles, member entry and each record's group id all move: the
    /// game culls a character whose group disagrees with its owner's.
    pub fn move_to_guild(&mut self, player: Guid, to: Guid) -> Result<()> {
        let from = self
            .guild_of(player)
            .ok_or_else(|| anyhow!("플레이어 {player} 가 길드에 없습니다"))?;
        if from == to {
            bail!("이미 그 길드 소속입니다");
        }
        let guilds = self.guilds();
        if !guilds.iter().any(|g| g.id == to) {
            bail!("길드 {to} 가 없습니다");
        }
        if guilds.iter().any(|g| g.id == from && g.members.len() < 2) {
            bail!("길드에 혼자뿐이라 옮기면 빈 길드가 남습니다. 옮기지 않았습니다");
        }
        let ids = self.player_and_pals(player);
        let keys: std::collections::HashMap<Guid, Guid> = self
            .chars
            .iter()
            .map(|c| (c.instance_id, c.player_uid))
            .collect();
        let mut member = None;
        let mut handles = vec![];
        self.edit_guild(from, |g, l, b| {
            let i = g.members.iter().position(|m| m.uid == player);
            let i = i.ok_or_else(|| anyhow!("길드원 목록에 {player} 가 없습니다"))?;
            member = Some(g.members[i].clone());
            // Every moved character gets a handle in the new guild, including
            // any whose handle was already missing in the old one.
            handles = ids
                .iter()
                .map(|i| {
                    l.roster
                        .handles
                        .iter()
                        .find(|(_, h)| h == i)
                        .copied()
                        // A handle mirrors the character's map key: the
                        // player's uid for a player, zero for a pal.
                        .unwrap_or((keys.get(i).copied().unwrap_or(Guid::ZERO), *i))
                })
                .collect();
            let mut out = without_member(b, l, i);
            if g.admin == player {
                // Someone has to lead what is left: the first remaining member.
                if let Some((g2, l2)) = guild_layout(&out).filter(|(g2, _)| !g2.members.is_empty())
                {
                    out[l2.admin_at..l2.admin_at + 16].copy_from_slice(&g2.members[0].uid.0);
                    if l2.v2 {
                        out[l2.spans[0].1 - 1] = ROLE_MASTER;
                    }
                }
            }
            Ok(without_handles(&out, &ids))
        })?;
        let mut m = member.expect("set above");
        m.role = ROLE_MEMBER;
        self.edit_guild(to, |_, l, b| {
            Ok(with_member_and_handles(b, l, &m, &handles))
        })?;
        for c in &mut self.chars {
            if ids.contains(&c.instance_id) {
                c.pal.raw.group_id = to;
            }
        }
        Ok(())
    }

    /// The player's own character, never a pal (whose map key PlayerUId is zero).
    fn player_char(&self, uid: Guid) -> Option<&Char> {
        self.chars
            .iter()
            .find(|c| !uid.is_zero() && c.player_uid == uid && c.pal.is_player())
    }

    /// Instance ids of the player's character and every pal they own.
    fn player_and_pals(&self, uid: Guid) -> HashSet<Guid> {
        self.player_char(uid)
            .map(|c| c.instance_id)
            .into_iter()
            .chain(self.pals_owned_by(uid).map(|c| c.instance_id))
            .collect()
    }

    /// The name shows in two places: the character and the guild roster.
    pub fn rename_player(&mut self, uid: Guid, name: &str) -> Result<()> {
        let name = name.trim();
        if name.is_empty() || name.chars().count() > 24 {
            bail!("이름은 1~24자여야 합니다");
        }
        let i = self
            .player_char(uid)
            .map(|c| c.instance_id)
            .ok_or_else(|| anyhow!("플레이어 {uid} 가 없습니다"))?;
        let p = self.chars[self.char_index(i)?].pal.params();
        for f in ["NickName", "FilteredNickName"] {
            if !matches!(p.get(f), None | Some(Property::Str(_))) {
                bail!("{f} 형식이 다릅니다");
            }
        }
        // Guild first: it is the step that can refuse.
        if let Some(g) = self.guild_of(uid) {
            self.edit_guild(g, |g, l, b| {
                let i = g
                    .members
                    .iter()
                    .position(|m| m.uid == uid)
                    .ok_or_else(|| anyhow!("길드원이 아닙니다"))?;
                let (s, e) = l.spans[i];
                let m = GuildMember {
                    name: name.into(),
                    ..g.members[i].clone()
                };
                Ok([&b[..s], &member_bytes(&m, l.v2), &b[e..]].concat())
            })?;
        }
        let i = self.char_index(i)?;
        let p = self.chars[i].pal.params_mut();
        p.set("NickName", Property::Str(name.into()))?;
        if p.get("FilteredNickName").is_some() {
            p.set("FilteredNickName", Property::Str(name.into()))?;
        }
        Ok(())
    }

    /// Removes a player and everything that is theirs in Level.sav: owned
    /// pals, the character, guild membership, and the given containers (from
    /// their Players/<uid>.sav). A player alone in a guild takes the guild
    /// along, unless it still has camps.
    /// ponytail: per-instance item records in the dropped containers stay as
    /// unreferenced leftovers; harmless, sweep them if size ever matters.
    pub fn delete_player(&mut self, uid: Guid, containers: &[Guid]) -> Result<()> {
        if self.player_char(uid).is_none() {
            bail!("플레이어 {uid} 가 없습니다");
        }
        for map in ["ItemContainerSaveData", "CharacterContainerSaveData"] {
            if self.ws().map(map).is_none() {
                bail!("{map} 가 없습니다");
            }
        }
        let guild = self.guild_of(uid);
        // A guild we cannot read is not a guild we may skip: its camps stay.
        if guild.is_none()
            && !self
                .player_char(uid)
                .is_some_and(|c| c.pal.raw.group_id.is_zero())
        {
            bail!("이 플레이어의 길드 정보를 읽을 수 없어 삭제하지 않습니다");
        }
        let alone = guild
            .and_then(|g| self.guilds().into_iter().find(|x| x.id == g))
            .is_some_and(|g| g.members.len() == 1);
        if alone && self.base_camps().iter().any(|c| Some(c.guild) == guild) {
            bail!("혼자 있는 길드에 거점이 남아 있어 삭제할 수 없습니다. 거점을 먼저 정리하세요");
        }
        // Guild first: it is the step that can refuse, before anything is gone.
        let ids = self.player_and_pals(uid);
        if let Some(g) = guild {
            if alone {
                let m = self.map_mut("GroupSaveDataMap")?;
                m.entries.retain(|(_, v)| {
                    v.props()
                        .and_then(|p| p.bytes("RawData"))
                        .and_then(roster)
                        .map(|r| r.group)
                        != Some(g)
                });
            } else {
                self.edit_guild(g, |gd, l, b| {
                    let j = gd
                        .members
                        .iter()
                        .position(|m| m.uid == uid)
                        .ok_or_else(|| anyhow!("길드원이 아닙니다"))?;
                    let mut out = without_member(b, l, j);
                    if gd.admin == uid {
                        if let Some((g2, l2)) = guild_layout(&out) {
                            out[l2.admin_at..l2.admin_at + 16]
                                .copy_from_slice(&g2.members[0].uid.0);
                            if l2.v2 {
                                out[l2.spans[0].1 - 1] = ROLE_MASTER;
                            }
                        }
                    }
                    Ok(without_handles(&out, &ids))
                })?;
            }
        }
        let pals: Vec<Guid> = self.pals_owned_by(uid).map(|c| c.instance_id).collect();
        for p in pals {
            self.delete_pal(p)?;
        }
        // Looked up only now: deleting the pals shifted every index.
        let i = self.char_index(self.player_char(uid).expect("checked above").instance_id)?;
        self.remove_char(i)?;
        for map in ["ItemContainerSaveData", "CharacterContainerSaveData"] {
            let m = self.map_mut(map)?;
            m.entries
                .retain(|(k, _)| !key_guid(k, "ID").is_some_and(|id| containers.contains(&id)));
        }
        Ok(())
    }

    /// Broken references, in words. Empty when the save is consistent.
    /// Read-only: it reports, the user decides.
    pub fn diagnose(&self) -> Vec<String> {
        let mut out = vec![];
        // Pals moved to restoration storage keep their handles and slots.
        let locker = match self.ws().get("InLockerCharacterInstanceIDArray") {
            Some(Property::Set(s)) => Some(s),
            _ => None,
        };
        let stored = match locker.map(|s| &s.values) {
            Some(SetValues::Structs(v)) => v
                .iter()
                .filter_map(|s| s.props()?.guid("InstanceId"))
                .collect(),
            _ => vec![],
        };
        let live: HashSet<Guid> = self
            .chars
            .iter()
            .map(|c| c.instance_id)
            .chain(stored)
            .collect();
        let pal_containers: HashSet<Guid> =
            self.ws()
                .map("CharacterContainerSaveData")
                .map_or(HashSet::new(), |m| {
                    m.entries
                        .iter()
                        .filter_map(|(k, _)| key_guid(k, "ID"))
                        .collect()
                });
        // Slots naming a character that does not exist.
        let mut slotted = std::collections::HashMap::new();
        for (k, v) in self
            .ws()
            .map("CharacterContainerSaveData")
            .into_iter()
            .flat_map(|m| &m.entries)
        {
            for s in v
                .props()
                .and_then(|p| p.structs("Slots"))
                .into_iter()
                .flatten()
            {
                let Some(slot) = s
                    .props()
                    .and_then(|p| p.bytes("RawData"))
                    .and_then(PalSlot::decode)
                else {
                    continue;
                };
                if slot.instance.is_zero() {
                    continue;
                }
                let index = s.props().and_then(|p| p.int("SlotIndex"));
                slotted.insert(slot.instance, (key_guid(k, "ID"), index));
                if !live.contains(&slot.instance) {
                    let c = key_guid(k, "ID").map(|g| g.to_string()).unwrap_or_default();
                    out.push(format!(
                        "팰 보관함 {c} 의 칸이 없는 팰 {} 을 가리킵니다",
                        slot.instance
                    ));
                }
            }
        }
        // Pals whose container is gone or whose container does not list them.
        for c in self.chars.iter().filter(|c| !c.pal.is_player()) {
            let name =
                crate::paldata::pal_name(c.pal.character_id()).unwrap_or(c.pal.character_id());
            match c.pal.container_id() {
                Some(id) if !pal_containers.contains(&id) => out.push(format!(
                    "{name} ({}) 의 보관함 {id} 이 없습니다",
                    c.instance_id
                )),
                Some(id) => match slotted.get(&c.instance_id) {
                    None => out.push(format!(
                        "{name} ({}) 이 보관함 칸에 없습니다",
                        c.instance_id
                    )),
                    Some(&(cid, index)) => {
                        let own = c
                            .pal
                            .params()
                            .props("SlotId")
                            .and_then(|p| p.int("SlotIndex"));
                        if cid != Some(id) || index != own {
                            out.push(format!(
                                "{name} ({}) 의 자리 정보가 보관함 칸과 다릅니다",
                                c.instance_id
                            ));
                        }
                    }
                },
                _ => {}
            }
        }
        let groups: std::collections::HashMap<Guid, Guid> = self
            .chars
            .iter()
            .map(|c| (c.instance_id, c.pal.raw.group_id))
            .collect();
        // Guild handles naming a character that does not exist.
        for p in self
            .map_values("GroupSaveDataMap")
            .filter(|p| p.str("GroupType") == Some("EPalGroupType::Guild"))
        {
            if let Some(r) = p.bytes("RawData").and_then(roster) {
                let dead = r.handles.iter().filter(|(_, i)| !live.contains(i)).count();
                if dead > 0 {
                    out.push(format!(
                        "길드 {} 에 없는 캐릭터를 가리키는 항목 {dead}개",
                        r.group
                    ));
                }
                // The game culls a character whose group disagrees with its guild.
                let other = r
                    .handles
                    .iter()
                    .filter(|(_, i)| groups.get(i).is_some_and(|g| *g != r.group))
                    .count();
                if other > 0 {
                    out.push(format!(
                        "길드 {} 에 다른 그룹 id 를 가진 캐릭터 {other}개",
                        r.group
                    ));
                }
                // And the reverse: characters naming this guild that it does not list.
                let listed: HashSet<Guid> = r.handles.iter().map(|(_, i)| *i).collect();
                let unlisted = groups
                    .iter()
                    .filter(|(i, g)| **g == r.group && !listed.contains(i))
                    .count();
                if unlisted > 0 {
                    out.push(format!(
                        "길드 {} 소속인데 길드 목록에 없는 캐릭터 {unlisted}개",
                        r.group
                    ));
                }
            }
        }
        // Weapon/armour slots whose per-instance record is missing.
        let records: HashSet<Guid> = self
            .ws()
            .structs("DynamicItemSaveData")
            .into_iter()
            .flatten()
            .filter_map(|e| {
                let b = e.props()?.bytes("RawData")?;
                let mut r = Reader::new(b);
                r.take(16).ok()?;
                r.guid().ok()
            })
            .collect();
        for (k, v) in self
            .ws()
            .map("ItemContainerSaveData")
            .into_iter()
            .flat_map(|m| &m.entries)
        {
            for s in v
                .props()
                .and_then(|p| p.structs("Slots"))
                .into_iter()
                .flatten()
            {
                let Some(slot) = s
                    .props()
                    .and_then(|p| p.bytes("RawData"))
                    .and_then(|b| ItemSlot::decode(b).ok().flatten())
                else {
                    continue;
                };
                // A weapon or armour with no id at all has no record either.
                let dynamic = crate::paldata::item(&slot.static_id.value)
                    .is_some_and(|i| i.dynamic == "weapon" || i.dynamic == "armor");
                if !slot.is_empty()
                    && (dynamic || !slot.local_id.is_zero())
                    && !records.contains(&slot.local_id)
                {
                    let c = key_guid(k, "ID").map(|g| g.to_string()).unwrap_or_default();
                    out.push(format!(
                        "보관함 {c} 의 {} 에 개체 데이터가 없습니다",
                        slot.static_id.value
                    ));
                }
            }
        }
        out
    }

    /// The world clock last-online times are measured against.
    pub fn now_ticks(&self) -> Option<i64> {
        self.ws()
            .props("GameTimeSaveData")?
            .int("RealDateTimeTicks")
    }

    /// The guild (group id) a player belongs to.
    pub fn guild_of(&self, player: Guid) -> Option<Guid> {
        let me = self.player_char(player)?.instance_id;
        self.map_values("GroupSaveDataMap")
            .filter_map(|p| roster(p.bytes("RawData")?))
            .find(|r| r.handles.iter().any(|(_, i)| *i == me))
            .map(|r| r.group)
            // A member whose own handle went missing still belongs to the guild.
            .or_else(|| {
                self.guilds()
                    .into_iter()
                    .find(|g| g.members.iter().any(|m| m.uid == player))
                    .map(|g| g.id)
            })
    }

    /// Rewrites the roster head of the first guild blob `f` accepts.
    fn edit_roster(&mut self, f: impl Fn(&Roster, &[u8]) -> Option<Vec<u8>>) -> bool {
        let Some(m) = self.ws_mut().map_mut("GroupSaveDataMap") else {
            return false;
        };
        for (_, v) in &mut m.entries {
            let Some(b) = v.props_mut().and_then(|p| p.bytes_mut("RawData")) else {
                continue;
            };
            if let Some(out) = roster(b).and_then(|r| f(&r, b)) {
                *b = out;
                return true;
            }
        }
        false
    }

    /// Without a roster handle the game does not consider the pal anyone's.
    /// Keyed like the pal's map entry: (zero PlayerUId, instance).
    fn register_in_guild(&mut self, guild: Guid, instance: Guid) -> Result<()> {
        let done = self.edit_roster(|r, b| {
            (r.group == guild).then(|| {
                let n = r.handles.len() as u32 + 1;
                [
                    &b[..r.count_at],
                    &n.to_le_bytes(),
                    &b[r.count_at + 4..r.end],
                    &Guid::ZERO.0,
                    &instance.0,
                    &b[r.end..],
                ]
                .concat()
            })
        });
        if !done {
            bail!("길드 {guild} 가 없습니다");
        }
        Ok(())
    }

    /// A handle left behind would point the guild at a pal that is gone.
    fn unregister_from_guild(&mut self, instance: Guid) {
        self.edit_roster(|r, b| {
            let j = r.handles.iter().position(|(_, i)| *i == instance)?;
            let at = r.count_at + 4 + j * 32;
            let n = r.handles.len() as u32 - 1;
            Some(
                [
                    &b[..r.count_at],
                    &n.to_le_bytes(),
                    &b[r.count_at + 4..at],
                    &b[at + 32..],
                ]
                .concat(),
            )
        });
    }

    /// Every camp in the save, of every guild, read from BaseCampSaveData so a
    /// camp with no workers still appears.
    pub fn base_camps(&self) -> Vec<BaseCamp> {
        let read = |p: &Properties| -> Option<BaseCamp> {
            let mut r = Reader::new(p.bytes("RawData")?);
            let id = r.guid().ok()?;
            let name = r.fstring().ok()?.value;
            r.take(1 + TRANSFORM + 4).ok()?; // state, transform, area range
            let guild = r.guid().ok()?;
            let mut w = Reader::new(p.props("WorkerDirector")?.bytes("RawData")?);
            w.take(16 + TRANSFORM + 2).ok()?; // id, spawn transform, order and battle type
            Some(BaseCamp {
                id,
                name,
                guild,
                container: w.guid().ok()?,
            })
        };
        self.map_values("BaseCampSaveData")
            .filter_map(read)
            .collect()
    }

    /// Camp structures that own an item container. Model.RawData+32 is the
    /// owning camp (zero for world loot chests); the ItemContainer module's
    /// RawData starts with the container id.
    pub fn camp_storages(&self) -> Vec<CampStorage> {
        let containers: HashSet<Guid> =
            self.ws()
                .map("ItemContainerSaveData")
                .map_or(HashSet::new(), |m| {
                    m.entries
                        .iter()
                        .filter_map(|(k, _)| key_guid(k, "ID"))
                        .collect()
                });
        let objects = self.ws().structs("MapObjectSaveData").into_iter().flatten();
        objects
            .filter_map(|o| {
                let p = o.props()?;
                let camp = Guid(
                    p.props("Model")?
                        .bytes("RawData")?
                        .get(32..48)?
                        .try_into()
                        .ok()?,
                );
                let modules = p.props("ConcreteModel")?.map("ModuleMap")?;
                let (_, module) = modules
                    .entries
                    .iter()
                    .find(|(k, _)| k.str() == Some(MODULE_ITEM_CONTAINER))?;
                let container = Guid(
                    module
                        .props()?
                        .bytes("RawData")?
                        .get(..16)?
                        .try_into()
                        .ok()?,
                );
                // Some structures name a container the save does not hold: not storage.
                (!camp.is_zero() && containers.contains(&container)).then(|| CampStorage {
                    camp,
                    container,
                    kind: p.str("MapObjectId").unwrap_or("").to_string(),
                })
            })
            .collect()
    }

    // --- adding, deleting, moving pals -------------------------------------------------

    /// A record to clone: an ordinary pal from this save when there is one
    /// (it carries this save's exact version stamp), else the template.
    fn donor(&self) -> Result<Pal> {
        let ordinary = self.chars.iter().find(|c| {
            !c.pal.is_player() && !c.pal.is_boss() && c.pal.params().get("SlotId").is_some()
        });
        match ordinary {
            Some(c) => Ok(c.pal.clone()),
            None => Pal::new(CharacterRaw::decode(DONOR_TEMPLATE)?),
        }
    }

    /// A pal's map key has a zero PlayerUId, as all ~1,800 in a live save do;
    /// the owner lives in the record and the guild roster.
    fn push_char(&mut self, pal: Pal, instance: Guid) -> Result<()> {
        let m = self.map_mut("CharacterSaveParameterMap")?;
        let cvd = m
            .entries
            .first()
            .and_then(|(_, v)| v.props()?.get("CustomVersionData").cloned());
        let key = Properties::default()
            .with("PlayerUId", Property::guid(Guid::ZERO))
            .with("InstanceId", Property::guid(instance))
            .with("DebugName", Property::Str(FString::default()));
        let mut value = Properties::default().with("RawData", Property::bytes(pal.raw.encode()));
        if let Some(cv) = cvd {
            value = value.with("CustomVersionData", cv);
        }
        m.entries.push((
            MapValue::Struct(StructValue::Props(key)),
            MapValue::Struct(StructValue::Props(value)),
        ));
        self.chars.push(Char {
            player_uid: Guid::ZERO,
            instance_id: instance,
            pal,
        });
        Ok(())
    }

    fn remove_char(&mut self, i: usize) -> Result<()> {
        self.map_mut("CharacterSaveParameterMap")?.entries.remove(i);
        self.chars.remove(i);
        Ok(())
    }

    /// Adding a pal writes three places, and the save will not say if one is
    /// missed: the character record, a container slot, and a guild handle.
    pub fn add_pal(&mut self, spec: &NewPal) -> Result<Guid> {
        if spec.species.is_empty() {
            bail!("팰 종류가 비어 있습니다");
        }
        if !(1..=MAX_RANK).contains(&spec.rank) {
            bail!(
                "응축 랭크 {} 은(는) 범위 1..{MAX_RANK} 를 벗어납니다",
                spec.rank
            );
        }
        if spec.passives.len() > MAX_PASSIVES {
            bail!("패시브는 최대 {MAX_PASSIVES}개까지입니다");
        }
        let mut pal = self.donor()?;
        let species = spec.species.strip_prefix("BOSS_").unwrap_or(&spec.species);
        let species = if spec.alpha {
            format!("BOSS_{species}")
        } else {
            species.to_string()
        };
        let p = pal.params_mut();
        p.set("CharacterID", Property::name(&species))?;
        // Not a field real pals have, plus the donor's own history. Its moves
        // stay: a pal with none is a broken record the game drops.
        for f in [
            "OldOwnerPlayerUId",
            "NickName",
            "FilteredNickName",
            "PassiveSkillList",
            "CharacterMakeInfo",
        ] {
            p.remove(f);
        }
        if !spec.nickname.trim().is_empty() {
            p.set("NickName", Property::Str(spec.nickname.trim().into()))?;
        }
        let exp = super::pal_exp(spec.level).unwrap_or(0);
        pal.set_level_and_exp(spec.level, exp)?;
        pal.set_rank(spec.rank)?;
        for (name, v) in &spec.talents {
            pal.set_talent(name, *v)?;
        }
        if !spec.gender.is_empty() {
            pal.set_gender(&spec.gender)?;
        }
        if !spec.passives.is_empty() {
            pal.set_passives(&spec.passives)?;
        }
        self.adopt(pal, spec.owner, spec.container)
    }

    /// A copy of one of the save's pals, same owner, into `container`.
    pub fn clone_pal(&mut self, instance: Guid, container: Guid) -> Result<Guid> {
        let c = &self.chars[self.char_index(instance)?];
        if c.pal.is_player() {
            bail!("플레이어 캐릭터는 복제할 수 없습니다");
        }
        let owner = c
            .pal
            .owner()
            .ok_or_else(|| anyhow!("주인이 없는 팰은 복제할 수 없습니다"))?;
        self.adopt(c.pal.clone(), owner, container)
    }

    /// Makes `pal` (a donor, a copy, or one from another save) `owner`'s, in a
    /// free slot of `container`. Three places, and the save will not say if
    /// one is missed: the character record, a container slot, a guild handle.
    pub fn adopt(&mut self, mut pal: Pal, owner: Guid, container: Guid) -> Result<Guid> {
        let slot = self.free_pal_slot(container)?;
        // The record's group id must be the owner's guild: the game culls a
        // pal whose record names a guild its owner is not in.
        let guild = self
            .guild_of(owner)
            .ok_or_else(|| anyhow!("소유자 {owner} 가 길드에 없습니다"))?;
        let p = pal.params_mut();
        p.set("OwnerPlayerUId", Property::guid(owner))?;
        // Every player reference must name the owner: the game culls a pal that
        // names some other player on the owner's next login.
        p.set("LastNickNameModifierPlayerUid", Property::guid(owner))?;
        if let Some(old) = p.structs_mut("OldOwnerPlayerUIds") {
            old.iter_mut().for_each(|v| *v = StructValue::Guid(owner));
        }
        set_slot_id(pal.params_mut(), container, slot)?;
        pal.raw.group_id = guild;
        let instance = Guid::random();
        self.push_char(pal, instance)?;
        self.append_pal_slot(container, slot, instance)?;
        self.register_in_guild(guild, instance)?;
        Ok(instance)
    }

    /// Removes record, container slot and guild handle together; any one left
    /// behind is a dangling reference.
    pub fn delete_pal(&mut self, instance: Guid) -> Result<()> {
        let i = self.char_index(instance)?;
        if self.chars[i].pal.is_player() {
            bail!("플레이어 캐릭터는 삭제할 수 없습니다");
        }
        self.remove_char(i)?;
        self.remove_pal_slot(instance);
        self.unregister_from_guild(instance);
        Ok(())
    }

    fn locker_mut(&mut self) -> Result<&mut Vec<StructValue>> {
        let set = self.ws_mut().set_mut("InLockerCharacterInstanceIDArray");
        match set.map(|s| &mut s.values) {
            Some(SetValues::Structs(v)) => Ok(v),
            _ => bail!("InLockerCharacterInstanceIDArray 가 없습니다"),
        }
    }

    /// Restores a stored pal into a palbox, keeping its instance id. Both files
    /// change: a live record appears here, its DPS slot empties, and its
    /// InLocker note goes.
    pub fn move_from_dps(
        &mut self,
        d: &mut DpsStore,
        instance: Guid,
        container: Guid,
    ) -> Result<()> {
        let dp = d
            .pals()
            .into_iter()
            .find(|p| p.instance == instance)
            .ok_or_else(|| anyhow!("복원 스토리지에 {instance} 팰이 없습니다"))?;
        if self.chars.iter().any(|c| c.instance_id == instance) {
            bail!("{instance} 팰이 이미 세이브에 있습니다");
        }
        let empty = d
            .slots()
            .iter()
            .find(|s| DpsStore::is_empty(s) == Some(true))
            .cloned();
        let empty = empty.ok_or_else(|| anyhow!("DPS에 빈 슬롯 견본이 없습니다"))?;
        let slot = self.free_pal_slot(container)?;
        let guild = self
            .guild_of(dp.owner)
            .ok_or_else(|| anyhow!("소유자 {} 가 길드에 없습니다", dp.owner))?;

        // A real pal's shell supplies the bytes around the parameters.
        let mut pal = self.donor()?;
        pal.raw.props.set(
            "SaveParameter",
            dp.pal
                .raw
                .props
                .get("SaveParameter")
                .cloned()
                .expect("checked by Pal::new"),
        )?;
        pal.raw.group_id = guild;
        pal.params_mut()
            .set("OwnerPlayerUId", Property::guid(dp.owner))?;
        set_slot_id(pal.params_mut(), container, slot)?;

        self.push_char(pal, instance)?;
        self.append_pal_slot(container, slot, instance)?;
        self.register_in_guild(guild, instance)?;
        d.slots_mut()[dp.index] = empty;
        if let Ok(locker) = self.locker_mut() {
            locker.retain(|e| e.props().and_then(|p| p.guid("InstanceId")) != Some(instance));
        }
        Ok(())
    }

    /// Moves a pal into restoration storage, keeping its instance id.
    pub fn move_to_dps(&mut self, d: &mut DpsStore, instance: Guid) -> Result<()> {
        let i = self.char_index(instance)?;
        let pal = &self.chars[i].pal;
        if pal.is_player() {
            bail!("플레이어 캐릭터는 보관할 수 없습니다");
        }
        let owner = pal.owner().unwrap_or_default();
        let stored = pal
            .raw
            .props
            .get("SaveParameter")
            .cloned()
            .expect("checked by Pal::new");
        let free = d
            .slots()
            .iter()
            .position(|s| DpsStore::is_empty(s) == Some(true));
        let free = free.ok_or_else(|| anyhow!("복원 스토리지가 가득 찼습니다"))?;

        // Storage side first, so a failure never loses the pal from both.
        self.locker_mut()?.push(StructValue::Props(
            Properties::default()
                .with("PlayerUId", Property::guid(owner))
                .with("InstanceId", Property::guid(instance))
                .with("DebugName", Property::Str(FString::default())),
        ));
        let id = Properties::default()
            .with("PlayerUId", Property::guid(owner))
            .with("InstanceId", Property::guid(instance));
        d.slots_mut()[free] = StructValue::Props(
            Properties::default()
                .with("SaveParameter", stored)
                .with("InstanceId", Property::strukt("PalInstanceID", id)),
        );
        self.remove_char(i)?;
        self.remove_pal_slot(instance);
        self.unregister_from_guild(instance);
        Ok(())
    }
}

/// The pal's own view of where it lives; must agree with the slot's SlotIndex.
fn set_slot_id(params: &mut Properties, container: Guid, index: i32) -> Result<()> {
    let cid = Properties::default().with("ID", Property::guid(container));
    let slot = Properties::default()
        .with("ContainerId", Property::strukt("PalContainerId", cid))
        .with("SlotIndex", Property::Int(index));
    params.set("SlotId", Property::strukt("PalCharacterSlotId", slot))
}

/// Puts an item into a reusable empty slot or a fresh index below capacity.
fn place(
    slots: &mut Vec<ItemSlot>,
    capacity: i32,
    item: &str,
    count: i32,
    local: Guid,
) -> Option<i32> {
    if let Some(s) = slots.iter_mut().find(|s| s.is_empty()) {
        s.static_id = item.into();
        s.count = count;
        s.local_id = local;
        return Some(s.index);
    }
    let used: HashSet<i32> = slots.iter().map(|s| s.index).collect();
    let index = (0..capacity).find(|i| !used.contains(i))?;
    let trailing = slots
        .iter()
        .find(|s| !s.trailing.is_empty())
        .map(|s| s.trailing.clone())
        .unwrap_or_default();
    slots.push(ItemSlot {
        index,
        count,
        static_id: item.into(),
        created_world_id: Guid::ZERO,
        local_id: local,
        trailing,
    });
    Some(index)
}
