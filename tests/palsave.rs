//! Edits against the real save in testdata/ (gitignored). Each test re-decodes
//! the encoded result, so it checks what would land on disk, not memory.

use nanachi::oodle;
use nanachi::palsave::{DpsStore, NewPal, PlayerSave, World};
use std::path::Path;

fn load(path: &Path) -> Option<Vec<u8>> {
    let data = std::fs::read(path).ok()?;
    Some(oodle::decompress(&data).unwrap().0)
}

/// The world plus every player save that has a palbox.
fn fixture() -> Option<(Vec<u8>, World, Vec<PlayerSave>)> {
    let raw = load(Path::new("testdata/Level.sav"))?;
    let world = World::decode(&raw).unwrap();
    let players = std::fs::read_dir("testdata/Players")
        .unwrap()
        .filter_map(|e| {
            let p = e.unwrap().path();
            if p.to_string_lossy().ends_with("_dps.sav") {
                return None;
            }
            PlayerSave::decode(&load(&p)?).ok()
        })
        .filter(|p| p.palbox().is_some() && p.uid().is_some())
        .collect();
    Some((raw, world, players))
}

#[test]
fn untouched_world_round_trips() {
    let Some((raw, mut world, _)) = fixture() else {
        return;
    };
    assert!(world.encode() == raw);
}

#[test]
fn camps_and_storages_parse() {
    let Some((_, world, _)) = fixture() else {
        return;
    };
    let camps = world.base_camps();
    assert!(!camps.is_empty());
    let storages = world.camp_storages();
    assert!(storages.iter().any(|s| world.has_container(s.container)));
}

#[test]
fn add_then_delete_pal() {
    let Some((_, mut world, players)) = fixture() else {
        return;
    };
    let p = &players[0];
    let (owner, palbox) = (p.uid().unwrap(), p.palbox().unwrap());
    let chars_before = world.chars.len();
    let space_before = world.pal_container_space(palbox).unwrap();

    let id = world
        .add_pal(&NewPal {
            nickname: String::new(),
            species: "SheepBall".into(),
            level: 30,
            rank: 3,
            talents: vec![("Talent_HP".into(), 100)],
            passives: vec![],
            alpha: true,
            gender: "Female".into(),
            owner,
            container: palbox,
        })
        .unwrap();

    let mut again = World::decode(&world.encode()).unwrap();
    let c = again
        .chars
        .iter()
        .find(|c| c.instance_id == id)
        .expect("added pal is in the map");
    assert_eq!(c.pal.character_id(), "BOSS_SheepBall");
    assert_eq!(
        (c.pal.level(), c.pal.exp()),
        (30, nanachi::palsave::pal_exp(30).unwrap())
    );
    assert_eq!(c.pal.rank(), 3);
    assert_eq!(c.pal.stat("Talent_HP"), 100);
    assert_eq!(c.pal.gender(), "Female");
    assert_eq!(c.pal.owner(), Some(owner));
    assert_eq!(c.pal.container_id(), Some(palbox));
    assert_eq!(Some(c.pal.raw.group_id), again.guild_of(owner));
    assert!(c.player_uid.is_zero());
    assert_eq!(again.chars.len(), chars_before + 1);
    assert_eq!(again.pal_container_space(palbox).unwrap(), space_before - 1);

    again.delete_pal(id).unwrap();
    let back = World::decode(&again.encode()).unwrap();
    assert_eq!(back.chars.len(), chars_before);
    assert_eq!(back.pal_container_space(palbox).unwrap(), space_before);
}

#[test]
fn level_edit_creates_absent_level() {
    let Some((_, mut world, _)) = fixture() else {
        return;
    };
    let c = world
        .chars
        .iter_mut()
        .find(|c| !c.pal.is_player() && c.pal.params().get("Level").is_none());
    let Some(c) = c else { return };
    let id = c.instance_id;
    c.pal
        .set_level_and_exp(42, nanachi::palsave::pal_exp(42).unwrap())
        .unwrap();
    assert!(c.pal.set_level_and_exp(81, 0).is_err());
    let again = World::decode(&world.encode()).unwrap();
    assert_eq!(
        again
            .chars
            .iter()
            .find(|c| c.instance_id == id)
            .unwrap()
            .pal
            .level(),
        42
    );
}

#[test]
fn give_items_stack_and_spill() {
    let Some((_, mut world, players)) = fixture() else {
        return;
    };
    let inv = players.iter().find_map(|p| p.inventory()).unwrap();
    let before: i32 = world
        .container_items(inv)
        .iter()
        .filter(|s| s.static_id.value == "Wood")
        .map(|s| s.count)
        .sum();
    world.give_item(inv, "Wood", 25, 9999).unwrap();
    let again = World::decode(&world.encode()).unwrap();
    let after: i32 = again
        .container_items(inv)
        .iter()
        .filter(|s| s.static_id.value == "Wood")
        .map(|s| s.count)
        .sum();
    assert_eq!(after, before + 25);
}

#[test]
fn fresh_weapon_without_donor() {
    let Some((_, mut world, players)) = fixture() else {
        return;
    };
    // The fixture inventory is full: the failed give must leave no record.
    let inv = players.iter().find_map(|p| p.inventory()).unwrap();
    if world
        .give_instanced_item(inv, "LaserRifle_5", None)
        .is_err()
    {
        assert!(!world.has_dynamic_item("LaserRifle_5"));
    }
    let chests: Vec<_> = world
        .camp_storages()
        .into_iter()
        .map(|s| s.container)
        .collect();
    let mut chest = None;
    for item in ["LaserRifle_5", "Shield_05"] {
        chest = chests
            .iter()
            .copied()
            .find(|&c| world.give_instanced_item(c, item, None).is_ok());
        assert!(chest.is_some(), "no chest with room for {item}");
    }
    let chest = chest.unwrap();
    let again = World::decode(&world.encode()).unwrap();
    assert!(again.has_dynamic_item("LaserRifle_5") && again.has_dynamic_item("Shield_05"));
    assert!(again
        .container_items(chest)
        .iter()
        .any(|s| s.static_id.value == "Shield_05"));
}

#[test]
fn dps_round_trip_keeps_the_pal() {
    let Some((_, mut world, players)) = fixture() else {
        return;
    };
    let Some(raw) = load(Path::new("testdata/dps.sav")) else {
        return;
    };
    let mut dps = DpsStore::decode(&raw).unwrap();
    let p = &players[0];
    let owner = p.uid().unwrap();
    let Some(pal) = world.pals_owned_by(owner).next() else {
        return;
    };
    let (id, species) = (pal.instance_id, pal.pal.character_id().to_string());

    world.move_to_dps(&mut dps, id).unwrap();
    assert!(world.chars.iter().all(|c| c.instance_id != id));
    assert!(dps.pals().iter().any(|d| d.instance == id));

    world
        .move_from_dps(&mut dps, id, p.palbox().unwrap())
        .unwrap();
    let again = World::decode(&world.encode()).unwrap();
    let back = again
        .chars
        .iter()
        .find(|c| c.instance_id == id)
        .expect("restored");
    assert_eq!(back.pal.character_id(), species);
    let dps_again = DpsStore::decode(&dps.file.encode()).unwrap();
    assert!(dps_again.pals().iter().all(|d| d.instance != id));
}

#[test]
fn guild_admin_move_rename_delete() {
    let Some((_, mut world, _)) = fixture() else {
        return;
    };
    let baseline = world.diagnose().len();
    let gs = world.guilds();
    let big = gs
        .iter()
        .find(|g| g.members.len() >= 2)
        .expect("a shared guild");
    let solo = gs
        .iter()
        .find(|g| g.members.len() == 1)
        .expect("a solo guild");
    let (big_id, solo_id) = (big.id, solo.id);
    let mover = big.members.iter().find(|m| m.uid != big.admin).unwrap().uid;

    world.set_guild_admin(big_id, mover).unwrap();
    let w = World::decode(&world.encode()).unwrap();
    assert_eq!(
        w.guilds().iter().find(|g| g.id == big_id).unwrap().admin,
        mover
    );

    world.move_to_guild(mover, solo_id).unwrap();
    world.rename_player(mover, "옮긴사람").unwrap();
    let w = World::decode(&world.encode()).unwrap();
    assert_eq!(w.guild_of(mover), Some(solo_id));
    let big = w.guilds().into_iter().find(|g| g.id == big_id).unwrap();
    assert!(big.members.iter().all(|m| m.uid != mover));
    assert_ne!(big.admin, mover, "the old guild needs a new master");
    let solo = w.guilds().into_iter().find(|g| g.id == solo_id).unwrap();
    assert!(solo
        .members
        .iter()
        .any(|m| m.uid == mover && m.name == "옮긴사람"));
    assert!(w
        .chars
        .iter()
        .filter(|c| c.player_uid == mover || c.pal.owner() == Some(mover))
        .all(|c| c.pal.raw.group_id == solo_id));
    assert_eq!(w.diagnose().len(), baseline);

    world.delete_player(mover, &[]).unwrap();
    let w = World::decode(&world.encode()).unwrap();
    assert_eq!(w.guild_of(mover), None);
    assert_eq!(w.pals_owned_by(mover).count(), 0);
    assert!(w.players().all(|c| c.player_uid != mover));
    assert_eq!(w.diagnose().len(), baseline);
}

#[test]
fn clone_and_fix_limits() {
    let Some((_, mut world, players)) = fixture() else {
        return;
    };
    let p = players.iter().find(|p| p.palbox().is_some()).unwrap();
    let (uid, palbox) = (p.uid().unwrap(), p.palbox().unwrap());
    let src = world.pals_owned_by(uid).next().unwrap().instance_id;
    let before = world.pals_owned_by(uid).count();
    let copy = world.clone_pal(src, palbox).unwrap();
    let w = World::decode(&world.encode()).unwrap();
    assert_eq!(w.pals_owned_by(uid).count(), before + 1);
    assert!(w.chars.iter().any(|c| c.instance_id == copy));

    let c = world.char_mut(copy).unwrap();
    c.pal.set_level_and_exp(1, 0).unwrap();
    c.pal
        .params_mut()
        .set("Talent_HP", nanachi::gvas::Property::byte(250))
        .unwrap();
    assert!(!c.pal.problems().is_empty());
    assert!(c.pal.fix_limits().unwrap());
    assert!(c.pal.problems().iter().all(|p| p.starts_with("모르는")));
}

#[test]
fn tech_unlock_round_trips() {
    let Some((_, _, mut players)) = fixture() else {
        return;
    };
    let p = &mut players[0];
    let id = "AIcore".to_string();
    let had = p.unlocked_tech().contains(&id);
    p.set_tech(&[id.clone()], !had).unwrap();
    p.set_tech_points(12, 3).unwrap();
    let again = PlayerSave::decode(&p.file.encode()).unwrap();
    assert_eq!(again.unlocked_tech().contains(&id), !had);
    assert_eq!(again.tech_points(), (12, 3));
}
