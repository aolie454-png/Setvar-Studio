//! Run with a private profile so this test cannot write the player's launcher state.
use serde_json::json;
use setvar_studio::{root, storage, vehicle::Vehicle};
use std::{env, fs, process::Command};
#[test]
#[ignore]
fn profile() {
    if env::var_os("SETVAR_PRIVATE_PROFILE").is_none() {
        let dir = env::temp_dir().join(format!("setvar-profile-{}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        let status = Command::new(env::current_exe().unwrap())
            .env("USERPROFILE", &dir)
            .env_remove("SETVAR_DICT_PATH")
            .env("SETVAR_PRIVATE_PROFILE", &dir)
            .args(["--ignored", "--exact", "profile"])
            .status()
            .unwrap();
        assert!(status.success());
        let home = dir.join(".openomsi");
        assert!(home.join("setvar-dictionary.json").is_file());
        fs::remove_file(home.join("setvar-dictionary.json")).unwrap();
        fs::remove_file(home.join("launcher-duty.json")).unwrap();
        fs::remove_file(home.join("setvar-presets/a21_2d-a80426ff6a165e79.json")).unwrap();
        fs::remove_dir(home.join("setvar-presets")).unwrap();
        fs::remove_dir(home).unwrap();
        fs::remove_dir(dir).unwrap();
        return;
    }
    let dir = env::var_os("SETVAR_PRIVATE_PROFILE").unwrap();
    assert_eq!(Some(dir.clone()), env::var_os("USERPROFILE"));
    assert!(storage::duty_path().starts_with(&dir));
    assert!(!storage::duty_path().exists());
    let file = "Vehicles/NPG_MAN_NLxx3/A21_2D.bus";
    let vehicle = Vehicle::load(&root(), file).unwrap();
    let d = json!({"name":"样车","paint":"MZK Gorzow #613","setvars":{"vis_doortype_1":"1"}});
    let s = storage::action(&vehicle, "save", &d).unwrap();
    assert_eq!(s[0]["setvars"], d["setvars"]);
    assert_eq!(storage::presets(file).unwrap(), s);
    let mut other = d.clone();
    other["setvars"]["unrecognized"] = json!("0");
    assert_eq!(
        storage::variables(&other["setvars"], &vehicle.catalog, true)
            .unwrap()
            .len(),
        1
    );
    assert!(storage::variables(&other["setvars"], &vehicle.catalog, false).is_err());
    let mut duty = json!({"bus":"Vehicles/Other/Old.bus","paint":"Other","map":"maps/Test/global.cfg","traffic":12,"arbitrary":{"test":42},"setvars":{}});
    fs::write(storage::duty_path(), duty.to_string()).unwrap();
    storage::action(&vehicle, "sync", &d).unwrap();
    duty["bus"] = json!(file);
    duty["paint"] = d["paint"].clone();
    duty["setvars"] = d["setvars"].clone();
    assert_eq!(
        serde_json::from_slice::<serde_json::Value>(&fs::read(storage::duty_path()).unwrap())
            .unwrap(),
        duty
    );
    assert_eq!(storage::action(&vehicle, "delete", &d).unwrap(), json!([]));
}
