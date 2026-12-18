//! The GUI command surface end to end, on a temp copy of testdata/ so the
//! save-with-backup path runs for real.

use nanachi::app::App;
use serde_json::{json, Value};

fn copy_dir(from: &std::path::Path, to: &std::path::Path) {
    std::fs::create_dir_all(to).unwrap();
    for e in std::fs::read_dir(from).unwrap().flatten() {
        let p = e.path();
        if p.is_dir() {
            copy_dir(&p, &to.join(e.file_name()));
        } else if p.extension().is_some_and(|x| x == "sav") {
            std::fs::copy(&p, to.join(e.file_name())).unwrap();
        }
    }
}

#[test]
fn commands_round_trip_through_disk() {
    let src = std::path::Path::new("testdata");
    if !src.join("Level.sav").exists() || nanachi::oodle::available().is_err() {
        return;
    }
    let dir = std::env::temp_dir().join(format!("nanachi-app-test-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    copy_dir(src, &dir);
    let level = dir.join("Level.sav");

    let mut app = App::default();
    let call = |app: &mut App, m: &str, a: Value| {
        app.call(m, a.as_array().unwrap())
            .unwrap_or_else(|e| panic!("{m}: {e:#}"))
    };
    assert!(app.call("Players", &[]).is_err(), "nothing open yet");

    let info = call(&mut app, "OpenSave", json!([level.to_str().unwrap()]));
    assert!(info["palCount"].as_u64().unwrap() > 0);
    let players = call(&mut app, "Players", json!([]));
    let p = players
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["hasSave"] == true)
        .unwrap()
        .clone();
    let uid = p["uid"].as_str().unwrap();

    for m in [
        "Pals",
        "PalSpecies",
        "BaseCamps",
        "BaseStorages",
        "BasePals",
        "DPSPals",
        "Inventory",
        "Relics",
        "PlayerDetail",
        "PalboxSpace",
        "IllegalPals",
        "Technologies",
    ] {
        call(&mut app, m, json!([uid]));
    }
    for m in ["Guilds", "Diagnose", "WorldOptions"] {
        call(&mut app, m, json!([]));
    }
    call(&mut app, "SetTech", json!([uid, ["AIcore"], true]));
    assert!(app
        .call("SetTech", &[json!(uid), json!(["NoSuchTech"]), json!(true)])
        .is_err());
    // Import from another copy of the same world: the pals arrive as new ones.
    let foreign = call(&mut app, "ForeignPals", json!([level.to_str().unwrap()]));
    let one = foreign[0]["instanceId"].as_str().unwrap().to_string();
    assert_eq!(call(&mut app, "ImportPals", json!([uid, [one]])), json!(1));
    assert!(!call(&mut app, "SearchPals", json!([""]))
        .as_array()
        .unwrap()
        .is_empty());
    assert!(!call(&mut app, "SearchItems", json!(["나무"]))
        .as_array()
        .unwrap()
        .is_empty());

    let id = call(
        &mut app,
        "AddPal",
        json!([uid, "SheepBall", 10, 1, {"Talent_HP": 50}, [], false, "", "양"]),
    );
    let id = id.as_str().unwrap();
    assert_eq!(call(&mut app, "ClonePal", json!([id, 2])), json!(2));
    call(&mut app, "SetPalLevel", json!([id, 55]));
    assert!(app
        .call("SetPalPassives", &[json!(id), json!(["NoSuchPassive"])])
        .is_err());
    call(&mut app, "GiveItem", json!([uid, "Wood", 5]));
    call(
        &mut app,
        "SetRelic",
        json!([uid, "EPalRelicType::CapturePower", 7]),
    );

    let res = call(&mut app, "SaveToDisk", json!([]));
    assert!(
        res["playerSaves"].as_u64().unwrap() >= 1,
        "relic edit marks the player save dirty"
    );
    assert!(std::fs::read_dir(&dir)
        .unwrap()
        .flatten()
        .any(|e| e.file_name().to_string_lossy().ends_with(".bak")));

    let mut again = App::default();
    call(&mut again, "OpenSave", json!([level.to_str().unwrap()]));
    let pals = call(&mut again, "Pals", json!([uid]));
    let added = pals
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["instanceId"] == id)
        .expect("added pal persisted");
    assert_eq!(added["level"], 55);
    let relics = call(&mut again, "Relics", json!([uid]));
    assert_eq!(relics[0]["count"], 7);
    std::fs::remove_dir_all(&dir).unwrap();
}
