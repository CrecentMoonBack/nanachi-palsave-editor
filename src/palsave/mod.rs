//! Palworld-specific views over decoded GVAS archives.
//!
//! Layouts follow palsav (PalworldSaveTools), the reference known to write
//! saves the game accepts. Compression is not this module's concern.

mod pal;
mod world;

pub use pal::*;
pub use world::*;

use crate::gvas::{self, Guid, Map, MapValue, Properties, Property, StructValue};
use anyhow::{anyhow, bail, Result};

// --- player save ---------------------------------------------------------------

/// A Players/<uid>.sav. It holds container *ids*; the contents live in
/// Level.sav.
pub struct PlayerSave {
    pub file: gvas::File,
}

pub const RELIC_CAPTURE_POWER: &str = "EPalRelicType::CapturePower";
const RELIC_PREFIX: &str = "EPalRelicType::";
/// Not the game's cap (unknown): 38 was observed; this only stops nonsense.
pub const MAX_RELIC: i64 = 999;
/// Not the game's cap either; a sanity bound.
pub const MAX_TECH_POINTS: i64 = 9999;

impl PlayerSave {
    pub fn decode(raw: &[u8]) -> Result<Self> {
        let file = gvas::File::decode(raw)?;
        file.root
            .props("SaveData")
            .ok_or_else(|| anyhow!("플레이어 세이브가 아닙니다 (SaveData 없음)"))?;
        Ok(PlayerSave { file })
    }

    fn data(&self) -> &Properties {
        self.file.root.props("SaveData").expect("checked in decode")
    }

    pub fn uid(&self) -> Option<Guid> {
        self.data().guid("PlayerUId")
    }

    /// The main inventory container.
    pub fn inventory(&self) -> Option<Guid> {
        self.data()
            .props("InventoryInfo")?
            .props("CommonContainerId")?
            .guid("ID")
    }

    pub fn palbox(&self) -> Option<Guid> {
        self.data().props("PalStorageContainerId")?.guid("ID")
    }

    pub fn party(&self) -> Option<Guid> {
        self.data().props("OtomoCharacterContainerId")?.guid("ID")
    }

    /// Every container the player owns (inventory, equipment, palbox, party).
    pub fn containers(&self) -> Vec<Guid> {
        let inv = self.data().props("InventoryInfo");
        let mut out: Vec<Guid> = inv
            .map(|p| {
                p.entries
                    .iter()
                    .filter_map(|e| match &e.value {
                        Property::Struct {
                            value: StructValue::Props(c),
                            ..
                        } => c.guid("ID"),
                        _ => None,
                    })
                    .collect()
            })
            .unwrap_or_default();
        out.extend(self.palbox());
        out.extend(self.party());
        out
    }

    pub fn tech_points(&self) -> (i64, i64) {
        let d = self.data();
        (
            d.int("TechnologyPoint").unwrap_or(0),
            d.int("bossTechnologyPoint").unwrap_or(0),
        )
    }

    pub fn set_tech_points(&mut self, normal: i64, boss: i64) -> Result<()> {
        if let Some(v) = [normal, boss]
            .into_iter()
            .find(|v| !(0..=MAX_TECH_POINTS).contains(v))
        {
            bail!("기술 포인트 {v} 은(는) 범위 0..{MAX_TECH_POINTS} 를 벗어납니다");
        }
        for k in ["TechnologyPoint", "bossTechnologyPoint"] {
            if !matches!(self.data().get(k), None | Some(Property::Int(_))) {
                bail!("{k} 형식이 다릅니다");
            }
        }
        for (k, v) in [("TechnologyPoint", normal), ("bossTechnologyPoint", boss)] {
            self.data_mut().set(k, Property::Int(v as i32))?;
        }
        Ok(())
    }

    pub fn unlocked_tech(&self) -> Vec<String> {
        self.data()
            .strings("UnlockedRecipeTechnologyNames")
            .map_or(vec![], |v| v.iter().map(|s| s.value.clone()).collect())
    }

    /// Unlocking or relocking a recipe edits one name list. Points are left
    /// alone: the game does not refund or recheck them on load.
    pub fn set_tech(&mut self, ids: &[String], on: bool) -> Result<()> {
        let d = self.data_mut();
        if d.get("UnlockedRecipeTechnologyNames").is_none() {
            d.set(
                "UnlockedRecipeTechnologyNames",
                Property::strings("NameProperty", vec![]),
            )?;
        }
        let list = d
            .strings_mut("UnlockedRecipeTechnologyNames")
            .ok_or_else(|| anyhow!("UnlockedRecipeTechnologyNames 형식이 다릅니다"))?;
        // The game's own saves mix case (PalBox vs PALBOX) for the same recipe.
        for id in ids {
            if on {
                if !list.iter().any(|s| s.value.eq_ignore_ascii_case(id)) {
                    list.push(id.as_str().into());
                }
            } else {
                list.retain(|s| !s.value.eq_ignore_ascii_case(id));
            }
        }
        Ok(())
    }

    fn data_mut(&mut self) -> &mut Properties {
        self.file
            .root
            .props_mut("SaveData")
            .expect("checked in decode")
    }

    /// Relic counts in save order, keyed by the full enum member.
    pub fn relics(&self) -> Vec<(String, i64)> {
        let m = self
            .data()
            .props("RecordData")
            .and_then(|r| r.map("RelicPossessNumMap"));
        m.map_or(vec![], |m| {
            m.entries
                .iter()
                .filter_map(|(k, v)| {
                    Some((
                        k.str()?.to_string(),
                        if let MapValue::I32(n) = v {
                            *n as i64
                        } else {
                            0
                        },
                    ))
                })
                .collect()
        })
    }

    /// Capture power is mirrored in RelicPossessNum; both are written so they
    /// never disagree. The map may need creating: players who never offered a
    /// relic have none.
    pub fn set_relic(&mut self, ty: &str, count: i64) -> Result<()> {
        if !(0..=MAX_RELIC).contains(&count) {
            bail!("유물 개수 {count} 은(는) 범위 0..{MAX_RELIC} 를 벗어납니다");
        }
        let q = pal::qualify(ty, RELIC_PREFIX);
        let data = self
            .file
            .root
            .props_mut("SaveData")
            .expect("checked in decode");
        let rec = data
            .props_mut("RecordData")
            .ok_or_else(|| anyhow!("RecordData 가 없습니다"))?;
        if rec.get("RelicPossessNumMap").is_none() {
            let map = Map {
                key_type: "EnumProperty".into(),
                value_type: "IntProperty".into(),
                unknown: 0,
                entries: vec![],
            };
            rec.set("RelicPossessNumMap", Property::Map(Box::new(map)))?;
        }
        let m = rec
            .map_mut("RelicPossessNumMap")
            .ok_or_else(|| anyhow!("RelicPossessNumMap 이 맵이 아닙니다"))?;
        match m
            .entries
            .iter_mut()
            .find(|(k, _)| k.str() == Some(q.as_str()))
        {
            Some((_, v)) => *v = MapValue::I32(count as i32),
            None => m.entries.push((
                MapValue::Str(q.as_str().into()),
                MapValue::I32(count as i32),
            )),
        }
        if q == RELIC_CAPTURE_POWER {
            rec.set("RelicPossessNum", Property::Int(count as i32))?;
        }
        Ok(())
    }
}

// --- restoration storage ---------------------------------------------------------

/// Players/<uid>_dps.sav: a fixed array of 9,600 slots, each
/// {SaveParameter, InstanceId}. An empty slot is a full struct whose
/// CharacterID is "None". A pal stored here is *moved* out of Level.sav,
/// leaving only its id in worldSaveData.InLockerCharacterInstanceIDArray.
pub struct DpsStore {
    pub file: gvas::File,
}

pub struct DpsPal {
    pub index: usize,
    pub owner: Guid,
    pub instance: Guid,
    pub pal: Pal,
}

impl DpsStore {
    pub fn decode(raw: &[u8]) -> Result<Self> {
        let file = gvas::File::decode(raw)?;
        file.root
            .structs("SaveParameterArray")
            .ok_or_else(|| anyhow!("DPS 세이브가 아닙니다"))?;
        Ok(DpsStore { file })
    }

    pub(super) fn slots(&self) -> &Vec<StructValue> {
        self.file
            .root
            .structs("SaveParameterArray")
            .expect("checked in decode")
    }

    pub(super) fn slots_mut(&mut self) -> &mut Vec<StructValue> {
        self.file
            .root
            .structs_mut("SaveParameterArray")
            .expect("checked in decode")
    }

    fn view(index: usize, slot: &StructValue) -> Option<DpsPal> {
        let p = slot.props()?;
        let pal = Pal::new(CharacterRaw {
            props: p.clone(),
            unknown: [0; 4],
            group_id: Guid::ZERO,
            tail: vec![],
        })
        .ok()?;
        let id = p.props("InstanceId");
        Some(DpsPal {
            index,
            owner: id.and_then(|i| i.guid("PlayerUId")).unwrap_or_default(),
            instance: id.and_then(|i| i.guid("InstanceId")).unwrap_or_default(),
            pal,
        })
    }

    /// None for a slot with no SaveParameter at all, which is neither.
    pub(super) fn is_empty(slot: &StructValue) -> Option<bool> {
        let id = slot.props()?.props("SaveParameter")?.str("CharacterID");
        Some(matches!(id, None | Some("") | Some("None")))
    }

    pub fn pals(&self) -> Vec<DpsPal> {
        let slots = self.slots().iter().enumerate();
        slots
            .filter(|(_, s)| Self::is_empty(s) == Some(false))
            .filter_map(|(i, s)| Self::view(i, s))
            .collect()
    }
}
