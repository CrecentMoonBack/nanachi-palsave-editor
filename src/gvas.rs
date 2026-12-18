//! Unreal Engine GVAS archives: a self-describing, little-endian property tree.
//!
//! The rule this module exists for: `File::decode(b)?.encode() == b`, byte for
//! byte. Anything that cannot round-trip is a bug.
//!
//! Properties are a typed enum rather than a dynamic map, because the shapes are
//! irregular (a pal's `Level` is a ByteProperty one level deeper than `Exp`'s
//! Int64Property) and a wrong shape must not be writable at all.

use anyhow::{anyhow, bail, Context, Result};
use serde::Serialize;
use std::fmt;
use std::mem::discriminant;

// --- GUID --------------------------------------------------------------------

/// 16 bytes exactly as on the wire. Unreal writes each 32-bit group
/// little-endian, so the text form is a swizzle of the raw bytes.
#[derive(Clone, Copy, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Guid(pub [u8; 16]);

/// Wire position of each byte in text order.
const TEXT_ORDER: [usize; 16] = [3, 2, 1, 0, 7, 6, 5, 4, 11, 10, 9, 8, 15, 14, 13, 12];

impl Guid {
    pub const ZERO: Guid = Guid([0; 16]);

    pub fn is_zero(&self) -> bool {
        *self == Self::ZERO
    }

    /// A fresh version-4 id, the kind Palworld itself uses.
    pub fn random() -> Guid {
        let mut g = [0u8; 16];
        getrandom::fill(&mut g).expect("OS random source unavailable");
        g[7] = (g[7] & 0x0f) | 0x40;
        g[8] = (g[8] & 0x3f) | 0x80;
        Guid(g)
    }
}

impl fmt::Display for Guid {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        for (i, &p) in TEXT_ORDER.iter().enumerate() {
            if matches!(i, 4 | 6 | 8 | 10) {
                f.write_str("-")?;
            }
            write!(f, "{:02x}", self.0[p])?;
        }
        Ok(())
    }
}

impl fmt::Debug for Guid {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        fmt::Display::fmt(self, f)
    }
}

impl std::str::FromStr for Guid {
    type Err = anyhow::Error;
    fn from_str(s: &str) -> Result<Guid> {
        let hex: Vec<u8> = s.bytes().filter(|&c| c != b'-').collect();
        let bad = || anyhow!("{s:?} 는 GUID 형식이 아닙니다");
        if hex.len() != 32 || !hex.iter().all(u8::is_ascii_hexdigit) {
            return Err(bad());
        }
        let mut g = [0u8; 16];
        for (i, &p) in TEXT_ORDER.iter().enumerate() {
            g[p] = u8::from_str_radix(std::str::from_utf8(&hex[i * 2..i * 2 + 2])?, 16)
                .map_err(|_| bad())?;
        }
        Ok(Guid(g))
    }
}

impl Serialize for Guid {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.collect_str(self)
    }
}

// --- strings -----------------------------------------------------------------

/// A GVAS string plus the encoding it arrived in. A pure-ASCII string the game
/// stored as UTF-16 must go back as UTF-16 or the bytes change.
#[derive(Clone, Default, Debug, PartialEq)]
pub struct FString {
    pub value: String,
    pub wide: bool,
}

impl From<&str> for FString {
    fn from(s: &str) -> Self {
        FString {
            value: s.to_string(),
            wide: false,
        }
    }
}

// --- reader / writer -------------------------------------------------------------

pub struct Reader<'a> {
    buf: &'a [u8],
    pub pos: usize,
}

macro_rules! read_le {
    ($($f:ident: $t:ty),*) => {$(
        pub fn $f(&mut self) -> Result<$t> {
            Ok(<$t>::from_le_bytes(self.take(size_of::<$t>())?.try_into().unwrap()))
        }
    )*};
}

impl<'a> Reader<'a> {
    pub fn new(buf: &'a [u8]) -> Self {
        Reader { buf, pos: 0 }
    }

    pub fn take(&mut self, n: usize) -> Result<&'a [u8]> {
        let end = self
            .pos
            .checked_add(n)
            .filter(|&e| e <= self.buf.len())
            .ok_or_else(|| {
                anyhow!(
                    "unexpected end of data: wanted {n} bytes at {} of {}",
                    self.pos,
                    self.buf.len()
                )
            })?;
        let b = &self.buf[self.pos..end];
        self.pos = end;
        Ok(b)
    }

    /// Everything not yet consumed.
    pub fn rest(&mut self) -> &'a [u8] {
        let b = &self.buf[self.pos..];
        self.pos = self.buf.len();
        b
    }

    read_le!(u8: u8, u16: u16, u32: u32, i32: i32, u64: u64, i64: i64, f32: f32, f64: f64);

    pub fn guid(&mut self) -> Result<Guid> {
        Ok(Guid(self.take(16)?.try_into().unwrap()))
    }

    /// A presence flag, then a GUID when it is set.
    pub fn opt_guid(&mut self) -> Result<Option<Guid>> {
        Ok(if self.u8()? != 0 {
            Some(self.guid()?)
        } else {
            None
        })
    }

    /// Length-prefixed; a negative length means UTF-16 code units. Both
    /// counts include a trailing NUL. Length 0 is the empty string, which is
    /// distinct from a lone NUL.
    pub fn fstring(&mut self) -> Result<FString> {
        let n = self.i32()?;
        if n < 0 {
            let count = n.unsigned_abs() as usize;
            let units: Vec<u16> = self
                .take(count * 2)?
                .chunks_exact(2)
                .map(|c| u16::from_le_bytes([c[0], c[1]]))
                .collect();
            Ok(FString {
                value: String::from_utf16_lossy(&units[..count - 1]),
                wide: true,
            })
        } else if n > 0 {
            // Narrow strings are Latin-1; mapping byte to char keeps them lossless.
            let b = self.take(n as usize)?;
            Ok(FString {
                value: b[..b.len() - 1].iter().map(|&c| c as char).collect(),
                wide: false,
            })
        } else {
            Ok(FString::default())
        }
    }
}

#[derive(Default)]
pub struct Writer(pub Vec<u8>);

macro_rules! write_le {
    ($($f:ident: $t:ty),*) => {$(
        pub fn $f(&mut self, v: $t) { self.0.extend_from_slice(&v.to_le_bytes()) }
    )*};
}

impl Writer {
    write_le!(u8: u8, u16: u16, u32: u32, i32: i32, u64: u64, i64: i64, f32: f32, f64: f64);

    pub fn raw(&mut self, b: &[u8]) {
        self.0.extend_from_slice(b)
    }

    pub fn guid(&mut self, g: &Guid) {
        self.raw(&g.0)
    }

    pub fn opt_guid(&mut self, g: &Option<Guid>) {
        match g {
            Some(g) => {
                self.u8(1);
                self.guid(g)
            }
            None => self.u8(0),
        }
    }

    pub fn fstring(&mut self, s: &FString) {
        if s.value.is_empty() && !s.wide {
            return self.i32(0);
        }
        // A narrow string can only hold Latin-1; anything else goes out wide.
        if !s.wide && s.value.chars().all(|c| (c as u32) < 256) {
            self.i32(s.value.chars().count() as i32 + 1);
            self.0.extend(s.value.chars().map(|c| c as u8));
            self.u8(0);
        } else {
            let units: Vec<u16> = s.value.encode_utf16().collect();
            self.i32(-(units.len() as i32 + 1));
            units.iter().for_each(|&u| self.u16(u));
            self.u16(0);
        }
    }
}

// --- the tree --------------------------------------------------------------------

#[derive(Clone, Debug)]
pub enum Property {
    Int(i32),
    UInt16(u16),
    UInt32(u32),
    UInt64(u64),
    Int64(i64),
    /// Stored as an int32 despite the name.
    FixedPoint64(i32),
    Float(f32),
    Double(f64),
    Str(FString),
    Name(FString),
    Bool(bool),
    Enum {
        ty: FString,
        value: FString,
    },
    /// `ty` "None" means a raw byte; anything else an enum member name.
    Byte {
        ty: FString,
        value: Byte,
    },
    Struct {
        ty: FString,
        guid: Guid,
        value: StructValue,
    },
    Array {
        ty: FString,
        value: Array,
    },
    Map(Box<Map>),
    Set(Box<Set>),
}

#[derive(Clone, Debug)]
pub enum Byte {
    Raw(u8),
    Enum(FString),
}

#[derive(Clone, Debug)]
pub enum StructValue {
    Props(Properties),
    Vector([f64; 3]),
    Quat([f64; 4]),
    DateTime(u64),
    Guid(Guid),
    LinearColor([f32; 4]),
    /// BGRA, as on the wire.
    Color([u8; 4]),
}

#[derive(Clone, Debug)]
pub enum Array {
    Structs(StructArray),
    Bytes(Vec<u8>),
    Strings(Vec<FString>),
    Guids(Vec<Guid>),
}

#[derive(Clone, Debug)]
pub struct StructArray {
    pub prop_name: FString,
    pub prop_type: FString,
    /// A length readers ignore; echoed back rather than recomputed.
    pub byte_size: u64,
    pub type_name: FString,
    pub guid: Guid,
    pub pad: u8,
    pub values: Vec<StructValue>,
}

#[derive(Clone, Debug)]
pub struct Map {
    pub key_type: FString,
    pub value_type: FString,
    pub unknown: u32,
    pub entries: Vec<(MapValue, MapValue)>,
}

/// A map key or value. Unlike a top-level property it has no id or size.
#[derive(Clone, Debug)]
pub enum MapValue {
    Struct(StructValue),
    Str(FString),
    I32(i32),
    I64(i64),
    U32(u32),
    Bool(bool),
}

#[derive(Clone, Debug)]
pub struct Set {
    pub ty: FString,
    pub unknown: u32,
    pub values: SetValues,
}

#[derive(Clone, Debug)]
pub enum SetValues {
    Structs(Vec<StructValue>),
    Props(Vec<Properties>),
}

#[derive(Clone, Debug)]
pub struct Entry {
    pub name: FString,
    /// The type name exactly as read, so it is written back the same way.
    pub ty: FString,
    pub id: Option<Guid>,
    pub value: Property,
}

/// An ordered property block. Order matters: it is part of the bytes.
#[derive(Clone, Debug, Default)]
pub struct Properties {
    pub entries: Vec<Entry>,
    /// The "None" that closed the block, kept for its encoding.
    terminator: FString,
}

impl Property {
    pub fn type_name(&self) -> &'static str {
        use Property as P;
        match self {
            P::Int(_) => "IntProperty",
            P::UInt16(_) => "UInt16Property",
            P::UInt32(_) => "UInt32Property",
            P::UInt64(_) => "UInt64Property",
            P::Int64(_) => "Int64Property",
            P::FixedPoint64(_) => "FixedPoint64Property",
            P::Float(_) => "FloatProperty",
            P::Double(_) => "DoubleProperty",
            P::Str(_) => "StrProperty",
            P::Name(_) => "NameProperty",
            P::Bool(_) => "BoolProperty",
            P::Enum { .. } => "EnumProperty",
            P::Byte { .. } => "ByteProperty",
            P::Struct { .. } => "StructProperty",
            P::Array { .. } => "ArrayProperty",
            P::Map(_) => "MapProperty",
            P::Set(_) => "SetProperty",
        }
    }

    fn same_kind(&self, o: &Property) -> bool {
        match (self, o) {
            (Property::Byte { value: a, .. }, Property::Byte { value: b, .. }) => {
                discriminant(a) == discriminant(b)
            }
            _ => discriminant(self) == discriminant(o),
        }
    }

    // Constructors for the shapes the editor creates.

    pub fn byte(v: u8) -> Self {
        Property::Byte {
            ty: "None".into(),
            value: Byte::Raw(v),
        }
    }
    pub fn name(s: &str) -> Self {
        Property::Name(s.into())
    }
    pub fn enumeration(ty: &str, value: &str) -> Self {
        Property::Enum {
            ty: ty.into(),
            value: value.into(),
        }
    }
    pub fn guid(g: Guid) -> Self {
        Property::Struct {
            ty: "Guid".into(),
            guid: Guid::ZERO,
            value: StructValue::Guid(g),
        }
    }
    pub fn strukt(ty: &str, p: Properties) -> Self {
        Property::Struct {
            ty: ty.into(),
            guid: Guid::ZERO,
            value: StructValue::Props(p),
        }
    }
    pub fn bytes(v: Vec<u8>) -> Self {
        Property::Array {
            ty: "ByteProperty".into(),
            value: Array::Bytes(v),
        }
    }
    pub fn strings(ty: &str, v: Vec<FString>) -> Self {
        Property::Array {
            ty: ty.into(),
            value: Array::Strings(v),
        }
    }
    pub fn struct_array(prop_name: &str, type_name: &str) -> Self {
        Property::Array {
            ty: "StructProperty".into(),
            value: Array::Structs(StructArray {
                prop_name: prop_name.into(),
                prop_type: "StructProperty".into(),
                byte_size: 0,
                type_name: type_name.into(),
                guid: Guid::ZERO,
                pad: 0,
                values: vec![],
            }),
        }
    }
}

impl StructValue {
    pub fn props(&self) -> Option<&Properties> {
        match self {
            StructValue::Props(p) => Some(p),
            _ => None,
        }
    }
    pub fn props_mut(&mut self) -> Option<&mut Properties> {
        match self {
            StructValue::Props(p) => Some(p),
            _ => None,
        }
    }
}

impl MapValue {
    pub fn props(&self) -> Option<&Properties> {
        match self {
            MapValue::Struct(s) => s.props(),
            _ => None,
        }
    }
    pub fn props_mut(&mut self) -> Option<&mut Properties> {
        match self {
            MapValue::Struct(s) => s.props_mut(),
            _ => None,
        }
    }
    pub fn str(&self) -> Option<&str> {
        match self {
            MapValue::Str(s) => Some(&s.value),
            _ => None,
        }
    }
}

impl Properties {
    pub fn get(&self, name: &str) -> Option<&Property> {
        self.entries
            .iter()
            .find(|e| e.name.value == name)
            .map(|e| &e.value)
    }

    pub fn get_mut(&mut self, name: &str) -> Option<&mut Property> {
        self.entries
            .iter_mut()
            .find(|e| e.name.value == name)
            .map(|e| &mut e.value)
    }

    /// Replaces a property in place, or appends it. Replacing with a different
    /// kind is refused: that is how a save gets a shape the game cannot read.
    pub fn set(&mut self, name: &str, value: Property) -> Result<()> {
        match self.entries.iter_mut().find(|e| e.name.value == name) {
            Some(e) if !e.value.same_kind(&value) => {
                bail!(
                    "{name} 은(는) {} 입니다 ({} 로 바꿀 수 없음)",
                    e.ty.value,
                    value.type_name()
                )
            }
            Some(e) => e.value = value,
            None => self.entries.push(Entry {
                name: name.into(),
                ty: value.type_name().into(),
                id: None,
                value,
            }),
        }
        Ok(())
    }

    /// Builder form of `set` for a block being made from scratch.
    pub fn with(mut self, name: &str, value: Property) -> Self {
        self.entries.push(Entry {
            name: name.into(),
            ty: value.type_name().into(),
            id: None,
            value,
        });
        self
    }

    pub fn remove(&mut self, name: &str) {
        self.entries.retain(|e| e.name.value != name)
    }

    // Typed reads. Each is None when absent *or* of another shape.

    pub fn props(&self, name: &str) -> Option<&Properties> {
        match self.get(name)? {
            Property::Struct { value, .. } => value.props(),
            _ => None,
        }
    }
    pub fn props_mut(&mut self, name: &str) -> Option<&mut Properties> {
        match self.get_mut(name)? {
            Property::Struct { value, .. } => value.props_mut(),
            _ => None,
        }
    }
    /// A struct holding a bare Guid.
    pub fn guid(&self, name: &str) -> Option<Guid> {
        match self.get(name)? {
            Property::Struct {
                value: StructValue::Guid(g),
                ..
            } => Some(*g),
            _ => None,
        }
    }
    /// Any integer property, including a raw ByteProperty.
    pub fn int(&self, name: &str) -> Option<i64> {
        use Property as P;
        Some(match self.get(name)? {
            P::Int(v) => *v as i64,
            P::Int64(v) => *v,
            P::UInt16(v) => *v as i64,
            P::UInt32(v) => *v as i64,
            P::Byte {
                value: Byte::Raw(v),
                ..
            } => *v as i64,
            _ => return None,
        })
    }
    /// Str, Name or Enum text.
    pub fn str(&self, name: &str) -> Option<&str> {
        match self.get(name)? {
            Property::Str(s) | Property::Name(s) | Property::Enum { value: s, .. } => {
                Some(&s.value)
            }
            _ => None,
        }
    }
    pub fn bool(&self, name: &str) -> Option<bool> {
        match self.get(name)? {
            Property::Bool(b) => Some(*b),
            _ => None,
        }
    }
    pub fn bytes(&self, name: &str) -> Option<&[u8]> {
        match self.get(name)? {
            Property::Array {
                value: Array::Bytes(b),
                ..
            } => Some(b),
            _ => None,
        }
    }
    pub fn bytes_mut(&mut self, name: &str) -> Option<&mut Vec<u8>> {
        match self.get_mut(name)? {
            Property::Array {
                value: Array::Bytes(b),
                ..
            } => Some(b),
            _ => None,
        }
    }
    pub fn strings(&self, name: &str) -> Option<&Vec<FString>> {
        match self.get(name)? {
            Property::Array {
                value: Array::Strings(s),
                ..
            } => Some(s),
            _ => None,
        }
    }
    pub fn strings_mut(&mut self, name: &str) -> Option<&mut Vec<FString>> {
        match self.get_mut(name)? {
            Property::Array {
                value: Array::Strings(s),
                ..
            } => Some(s),
            _ => None,
        }
    }
    /// The elements of a struct array.
    pub fn structs(&self, name: &str) -> Option<&Vec<StructValue>> {
        match self.get(name)? {
            Property::Array {
                value: Array::Structs(a),
                ..
            } => Some(&a.values),
            _ => None,
        }
    }
    pub fn structs_mut(&mut self, name: &str) -> Option<&mut Vec<StructValue>> {
        match self.get_mut(name)? {
            Property::Array {
                value: Array::Structs(a),
                ..
            } => Some(&mut a.values),
            _ => None,
        }
    }
    pub fn map(&self, name: &str) -> Option<&Map> {
        match self.get(name)? {
            Property::Map(m) => Some(m),
            _ => None,
        }
    }
    pub fn map_mut(&mut self, name: &str) -> Option<&mut Map> {
        match self.get_mut(name)? {
            Property::Map(m) => Some(m),
            _ => None,
        }
    }
    pub fn set_mut(&mut self, name: &str) -> Option<&mut Set> {
        match self.get_mut(name)? {
            Property::Set(s) => Some(s),
            _ => None,
        }
    }
}

// --- archive ---------------------------------------------------------------------

pub struct File {
    /// The preamble, kept verbatim: nothing edits it.
    header: Vec<u8>,
    pub engine: String,
    pub root: Properties,
    /// Whatever follows the root block, normally four zero bytes.
    trailer: Vec<u8>,
}

impl File {
    pub fn decode(data: &[u8]) -> Result<File> {
        let mut r = Reader::new(data);
        if r.u32()? != 0x5341_5647 {
            bail!("GVAS 파일이 아닙니다");
        }
        if r.i32()? != 3 {
            bail!("지원하지 않는 세이브 버전입니다");
        }
        r.take(8)?; // package file versions UE4, UE5
        let (major, minor, patch, cl) = (r.u16()?, r.u16()?, r.u16()?, r.u32()?);
        let branch = r.fstring()?;
        if r.i32()? != 3 {
            bail!("지원하지 않는 custom version 형식입니다");
        }
        let n = r.u32()? as usize;
        r.take(n * 20)?; // custom versions: guid + i32 each
        r.fstring()?; // save game class name
        let header = data[..r.pos].to_vec();
        let root = read_props(&mut r, "")?;
        Ok(File {
            header,
            engine: format!("{major}.{minor}.{patch}-{cl} ({})", branch.value),
            root,
            trailer: r.rest().to_vec(),
        })
    }

    pub fn encode(&self) -> Vec<u8> {
        let mut w = Writer(Vec::with_capacity(64 << 20));
        w.raw(&self.header);
        write_props(&mut w, &self.root);
        w.raw(&self.trailer);
        w.0
    }
}

/// Struct types the archive does not name at these paths. Without them the
/// decoder guesses Guid for keys and StructProperty for values, which is right
/// often enough to be dangerous. From palsav (PalworldSaveTools).
const TYPE_HINTS: &[(&str, &str)] = &[
    (".worldSaveData.CharacterContainerSaveData.Key", "StructProperty"),
    (".worldSaveData.CharacterContainerSaveData.Value", "StructProperty"),
    (".worldSaveData.CharacterSaveParameterMap.Key", "StructProperty"),
    (".worldSaveData.CharacterSaveParameterMap.Value", "StructProperty"),
    (".worldSaveData.ItemContainerSaveData.Key", "StructProperty"),
    (".worldSaveData.ItemContainerSaveData.Value", "StructProperty"),
    (".worldSaveData.FoliageGridSaveDataMap.Key", "StructProperty"),
    (".worldSaveData.FoliageGridSaveDataMap.Value", "StructProperty"),
    (".worldSaveData.FoliageGridSaveDataMap.Value.ModelMap.Value", "StructProperty"),
    (".worldSaveData.FoliageGridSaveDataMap.Value.ModelMap.Value.InstanceDataMap.Key", "StructProperty"),
    (".worldSaveData.FoliageGridSaveDataMap.Value.ModelMap.Value.InstanceDataMap.Value", "StructProperty"),
    (".worldSaveData.MapObjectSaveData.MapObjectSaveData.ConcreteModel.ModuleMap.Value", "StructProperty"),
    (".worldSaveData.MapObjectSaveData.MapObjectSaveData.Model.EffectMap.Value", "StructProperty"),
    (".worldSaveData.MapObjectSpawnerInStageSaveData.Key", "StructProperty"),
    (".worldSaveData.MapObjectSpawnerInStageSaveData.Value", "StructProperty"),
    (".worldSaveData.MapObjectSpawnerInStageSaveData.Value.SpawnerDataMapByLevelObjectInstanceId.Key", "Guid"),
    (".worldSaveData.MapObjectSpawnerInStageSaveData.Value.SpawnerDataMapByLevelObjectInstanceId.Value", "StructProperty"),
    (".worldSaveData.MapObjectSpawnerInStageSaveData.Value.SpawnerDataMapByLevelObjectInstanceId.Value.ItemMap.Value", "StructProperty"),
    (".worldSaveData.WorkSaveData.WorkSaveData.WorkAssignMap.Value", "StructProperty"),
    (".worldSaveData.BaseCampSaveData.Key", "Guid"),
    (".worldSaveData.BaseCampSaveData.Value", "StructProperty"),
    (".worldSaveData.BaseCampSaveData.Value.ModuleMap.Value", "StructProperty"),
    (".worldSaveData.GroupSaveDataMap.Key", "Guid"),
    (".worldSaveData.GroupSaveDataMap.Value", "StructProperty"),
    (".worldSaveData.EnemyCampSaveData.EnemyCampStatusMap.Value", "StructProperty"),
    (".worldSaveData.EnemyCampSaveData.EnemyCampStatusMap.Value.TreasureBoxInfoMapBySpawnerName.Value", "StructProperty"),
    (".worldSaveData.DungeonSaveData.DungeonSaveData.MapObjectSaveData.MapObjectSaveData.Model.EffectMap.Value", "StructProperty"),
    (".worldSaveData.DungeonSaveData.DungeonSaveData.MapObjectSaveData.MapObjectSaveData.ConcreteModel.ModuleMap.Value", "StructProperty"),
    (".worldSaveData.DungeonSaveData.DungeonSaveData.RewardSaveDataMap.Key", "Guid"),
    (".worldSaveData.DungeonSaveData.DungeonSaveData.RewardSaveDataMap.Value", "StructProperty"),
    (".worldSaveData.InvaderSaveData.Key", "Guid"),
    (".worldSaveData.InvaderSaveData.Value", "StructProperty"),
    (".worldSaveData.InvaderDeclarationSaveData.ValidatedStartPointIds.StructProperty", "Guid"),
    (".worldSaveData.OilrigSaveData.OilrigMap.Value", "StructProperty"),
    (".worldSaveData.SupplySaveData.SupplyInfos.Key", "Guid"),
    (".worldSaveData.SupplySaveData.SupplyInfos.Value", "StructProperty"),
    (".worldSaveData.GuildExtraSaveDataMap.Key", "Guid"),
    (".worldSaveData.GuildExtraSaveDataMap.Value", "StructProperty"),
    (".SaveData.Local_MaxFriendshipPalIds.Key", "StructProperty"),
    (".SaveData.Local_MaxFriendshipPalIds.Value", "StructProperty"),
];

fn hint(path: &str, fallback: &'static str) -> &'static str {
    TYPE_HINTS
        .iter()
        .find(|(p, _)| *p == path)
        .map_or(fallback, |(_, t)| t)
}

/// Reads named properties up to the "None" terminator. Public because several
/// Palworld blobs are themselves property blocks wrapped in a byte array.
pub fn read_props(r: &mut Reader, path: &str) -> Result<Properties> {
    let mut props = Properties::default();
    loop {
        let name = r
            .fstring()
            .with_context(|| format!("{path}: property name"))?;
        if name.value == "None" {
            props.terminator = name;
            return Ok(props);
        }
        let ty = r.fstring()?;
        let size = r.u64()?;
        let child = format!("{path}.{}", name.value);
        let (id, value) = read_value(r, &ty.value, size, &child).with_context(|| child.clone())?;
        props.entries.push(Entry {
            name,
            ty,
            id,
            value,
        });
    }
}

fn read_value(r: &mut Reader, ty: &str, size: u64, path: &str) -> Result<(Option<Guid>, Property)> {
    use Property as P;
    // Scalars: the optional id, then the value.
    macro_rules! scalar {
        ($v:ident, $read:ident) => {{
            let id = r.opt_guid()?;
            Ok((id, P::$v(r.$read()?)))
        }};
    }
    match ty {
        "IntProperty" => scalar!(Int, i32),
        "UInt16Property" => scalar!(UInt16, u16),
        "UInt32Property" => scalar!(UInt32, u32),
        "UInt64Property" => scalar!(UInt64, u64),
        "Int64Property" => scalar!(Int64, i64),
        "FixedPoint64Property" => scalar!(FixedPoint64, i32),
        "FloatProperty" => scalar!(Float, f32),
        "DoubleProperty" => scalar!(Double, f64),
        "StrProperty" => scalar!(Str, fstring),
        "NameProperty" => scalar!(Name, fstring),
        // Value before id, the reverse of everything else.
        "BoolProperty" => {
            let v = r.u8()? != 0;
            Ok((r.opt_guid()?, P::Bool(v)))
        }
        "EnumProperty" => {
            let ety = r.fstring()?;
            let id = r.opt_guid()?;
            Ok((
                id,
                P::Enum {
                    ty: ety,
                    value: r.fstring()?,
                },
            ))
        }
        "ByteProperty" => {
            let ety = r.fstring()?;
            let id = r.opt_guid()?;
            let value = if ety.value == "None" {
                Byte::Raw(r.u8()?)
            } else {
                Byte::Enum(r.fstring()?)
            };
            Ok((id, P::Byte { ty: ety, value }))
        }
        "StructProperty" => {
            let sty = r.fstring()?;
            let guid = r.guid()?;
            let id = r.opt_guid()?;
            let value = read_struct(r, &sty.value, path)?;
            Ok((
                id,
                P::Struct {
                    ty: sty,
                    guid,
                    value,
                },
            ))
        }
        "ArrayProperty" => {
            let aty = r.fstring()?;
            let id = r.opt_guid()?;
            let count = r.u32()? as usize;
            let value = match aty.value.as_str() {
                "StructProperty" => {
                    let (prop_name, prop_type, byte_size) = (r.fstring()?, r.fstring()?, r.u64()?);
                    let (type_name, guid, pad) = (r.fstring()?, r.guid()?, r.u8()?);
                    let elem_path = format!("{path}.{}", prop_name.value);
                    let values = (0..count)
                        .map(|_| read_struct(r, &type_name.value, &elem_path))
                        .collect::<Result<_>>()?;
                    Array::Structs(StructArray {
                        prop_name,
                        prop_type,
                        byte_size,
                        type_name,
                        guid,
                        pad,
                        values,
                    })
                }
                "ByteProperty" if size == count as u64 + 4 => Array::Bytes(r.take(count)?.to_vec()),
                "ByteProperty" => bail!("labelled ByteProperty array is not supported"),
                "EnumProperty" | "NameProperty" | "StrProperty" => {
                    Array::Strings((0..count).map(|_| r.fstring()).collect::<Result<_>>()?)
                }
                "Guid" => Array::Guids((0..count).map(|_| r.guid()).collect::<Result<_>>()?),
                other => bail!("unknown array element type {other:?}"),
            };
            Ok((id, P::Array { ty: aty, value }))
        }
        "MapProperty" => {
            let (key_type, value_type) = (r.fstring()?, r.fstring()?);
            let id = r.opt_guid()?;
            let unknown = r.u32()?;
            let count = r.u32()? as usize;
            let (kp, vp) = (format!("{path}.Key"), format!("{path}.Value"));
            let (ks, vs) = (hint(&kp, "Guid"), hint(&vp, "StructProperty"));
            let entries = (0..count)
                .map(|_| {
                    Ok((
                        read_map_value(r, &key_type.value, ks, &kp)?,
                        read_map_value(r, &value_type.value, vs, &vp)?,
                    ))
                })
                .collect::<Result<_>>()?;
            Ok((
                id,
                P::Map(Box::new(Map {
                    key_type,
                    value_type,
                    unknown,
                    entries,
                })),
            ))
        }
        "SetProperty" => {
            let sty = r.fstring()?;
            let id = r.opt_guid()?;
            let unknown = r.u32()?;
            let count = r.u32()? as usize;
            let values = if sty.value == "StructProperty" {
                let ep = format!("{path}.StructProperty");
                let st = hint(&ep, "StructProperty");
                SetValues::Structs(
                    (0..count)
                        .map(|_| read_struct(r, st, &ep))
                        .collect::<Result<_>>()?,
                )
            } else {
                SetValues::Props(
                    (0..count)
                        .map(|_| read_props(r, path))
                        .collect::<Result<_>>()?,
                )
            };
            Ok((
                id,
                P::Set(Box::new(Set {
                    ty: sty,
                    unknown,
                    values,
                })),
            ))
        }
        _ => bail!("unknown property type {ty:?}"),
    }
}

/// A handful of struct types have fixed layouts; everything else is a block.
fn read_struct(r: &mut Reader, ty: &str, path: &str) -> Result<StructValue> {
    Ok(match ty {
        "Vector" => StructValue::Vector([r.f64()?, r.f64()?, r.f64()?]),
        "Quat" => StructValue::Quat([r.f64()?, r.f64()?, r.f64()?, r.f64()?]),
        "DateTime" => StructValue::DateTime(r.u64()?),
        "Guid" => StructValue::Guid(r.guid()?),
        "LinearColor" => StructValue::LinearColor([r.f32()?, r.f32()?, r.f32()?, r.f32()?]),
        "Color" => StructValue::Color(r.take(4)?.try_into().unwrap()),
        _ => StructValue::Props(read_props(r, path)?),
    })
}

fn read_map_value(r: &mut Reader, ty: &str, struct_ty: &str, path: &str) -> Result<MapValue> {
    Ok(match ty {
        "StructProperty" => MapValue::Struct(read_struct(r, struct_ty, path)?),
        "EnumProperty" | "NameProperty" | "StrProperty" => MapValue::Str(r.fstring()?),
        "IntProperty" => MapValue::I32(r.i32()?),
        "Int64Property" => MapValue::I64(r.i64()?),
        "UInt32Property" => MapValue::U32(r.u32()?),
        "BoolProperty" => MapValue::Bool(r.u8()? != 0),
        _ => bail!("{path}: unsupported map value type {ty:?}"),
    })
}

pub fn write_props(w: &mut Writer, p: &Properties) {
    for e in &p.entries {
        w.fstring(&e.name);
        w.fstring(&e.ty);
        // The size counts from just past each type's own header, so a Bool
        // reports 0 and an Int with an id reports 4, not 5.
        let at = w.0.len();
        w.u64(0);
        let start = write_value(w, &e.id, &e.value);
        let size = (w.0.len() - start) as u64;
        w.0[at..at + 8].copy_from_slice(&size.to_le_bytes());
    }
    if p.terminator.value.is_empty() {
        w.fstring(&"None".into());
    } else {
        w.fstring(&p.terminator);
    }
}

/// Writes one property and returns the offset its size field counts from.
fn write_value(w: &mut Writer, id: &Option<Guid>, v: &Property) -> usize {
    use Property as P;
    let header = |w: &mut Writer| {
        w.opt_guid(id);
        w.0.len()
    };
    match v {
        P::Int(x) | P::FixedPoint64(x) => {
            let at = header(w);
            w.i32(*x);
            at
        }
        P::UInt16(x) => {
            let at = header(w);
            w.u16(*x);
            at
        }
        P::UInt32(x) => {
            let at = header(w);
            w.u32(*x);
            at
        }
        P::UInt64(x) => {
            let at = header(w);
            w.u64(*x);
            at
        }
        P::Int64(x) => {
            let at = header(w);
            w.i64(*x);
            at
        }
        P::Float(x) => {
            let at = header(w);
            w.f32(*x);
            at
        }
        P::Double(x) => {
            let at = header(w);
            w.f64(*x);
            at
        }
        P::Str(s) | P::Name(s) => {
            let at = header(w);
            w.fstring(s);
            at
        }
        P::Bool(b) => {
            w.u8(*b as u8);
            header(w)
        }
        P::Enum { ty, value } => {
            w.fstring(ty);
            let at = header(w);
            w.fstring(value);
            at
        }
        P::Byte { ty, value } => {
            w.fstring(ty);
            let at = header(w);
            match value {
                Byte::Raw(b) => w.u8(*b),
                Byte::Enum(s) => w.fstring(s),
            }
            at
        }
        P::Struct { ty, guid, value } => {
            w.fstring(ty);
            w.guid(guid);
            let at = header(w);
            write_struct(w, value);
            at
        }
        P::Array { ty, value } => {
            w.fstring(ty);
            let at = header(w);
            match value {
                Array::Structs(a) => {
                    w.u32(a.values.len() as u32);
                    w.fstring(&a.prop_name);
                    w.fstring(&a.prop_type);
                    w.u64(a.byte_size);
                    w.fstring(&a.type_name);
                    w.guid(&a.guid);
                    w.u8(a.pad);
                    a.values.iter().for_each(|s| write_struct(w, s));
                }
                Array::Bytes(b) => {
                    w.u32(b.len() as u32);
                    w.raw(b);
                }
                Array::Strings(v) => {
                    w.u32(v.len() as u32);
                    v.iter().for_each(|s| w.fstring(s));
                }
                Array::Guids(v) => {
                    w.u32(v.len() as u32);
                    v.iter().for_each(|g| w.guid(g));
                }
            }
            at
        }
        P::Map(m) => {
            w.fstring(&m.key_type);
            w.fstring(&m.value_type);
            let at = header(w);
            w.u32(m.unknown);
            w.u32(m.entries.len() as u32);
            for (k, v) in &m.entries {
                write_map_value(w, k);
                write_map_value(w, v);
            }
            at
        }
        P::Set(s) => {
            w.fstring(&s.ty);
            let at = header(w);
            w.u32(s.unknown);
            match &s.values {
                SetValues::Structs(v) => {
                    w.u32(v.len() as u32);
                    v.iter().for_each(|x| write_struct(w, x));
                }
                SetValues::Props(v) => {
                    w.u32(v.len() as u32);
                    v.iter().for_each(|p| write_props(w, p));
                }
            }
            at
        }
    }
}

fn write_struct(w: &mut Writer, v: &StructValue) {
    match v {
        StructValue::Props(p) => write_props(w, p),
        StructValue::Vector(a) => a.iter().for_each(|&x| w.f64(x)),
        StructValue::Quat(a) => a.iter().for_each(|&x| w.f64(x)),
        StructValue::DateTime(t) => w.u64(*t),
        StructValue::Guid(g) => w.guid(g),
        StructValue::LinearColor(a) => a.iter().for_each(|&x| w.f32(x)),
        StructValue::Color(c) => w.raw(c),
    }
}

fn write_map_value(w: &mut Writer, v: &MapValue) {
    match v {
        MapValue::Struct(s) => write_struct(w, s),
        MapValue::Str(s) => w.fstring(s),
        MapValue::I32(x) => w.i32(*x),
        MapValue::I64(x) => w.i64(*x),
        MapValue::U32(x) => w.u32(*x),
        MapValue::Bool(b) => w.u8(*b as u8),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn guid_text_round_trips() {
        let g: Guid = "00112233-4455-6677-8899-aabbccddeeff".parse().unwrap();
        assert_eq!(g.to_string(), "00112233-4455-6677-8899-aabbccddeeff");
        assert_eq!(g.0[0], 0x33); // first group is stored little-endian
        assert!("not-a-guid".parse::<Guid>().is_err());
    }

    #[test]
    fn set_refuses_a_different_shape() {
        let mut p = Properties::default().with("Level", Property::byte(5));
        assert!(p.set("Level", Property::Int(80)).is_err());
        assert!(p.set("Level", Property::byte(80)).is_ok());
        assert_eq!(p.int("Level"), Some(80));
    }

    #[test]
    fn strings_keep_their_encoding() {
        for s in [
            FString::from("abc"),
            FString {
                value: "abc".into(),
                wide: true,
            },
            FString::default(),
            "팰".into(),
        ] {
            let mut w = Writer::default();
            w.fstring(&s);
            let back = Reader::new(&w.0).fstring().unwrap();
            assert_eq!(back.value, s.value);
        }
    }
}
