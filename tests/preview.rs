//! Optional full-scale camera and kinematics tests against the local vehicle install.
use serde_json::json;
use setvar_studio::{Vars, root, vehicle::Vehicle};
use std::{fs, path::Path};

#[test]
#[ignore]
fn preview() {
    let qa = Path::new("target/qa");
    fs::create_dir_all(qa).unwrap();
    for (key, file, paint) in [
        (
            "a20",
            "N_MAN_NL_Enhanced_V4/A20_2D.bus",
            "DB Autokraft (Red)",
        ),
        ("c2", "MB_C2_EN_BVG/MB_C2_E6_Gn_main.bus", "Guenter Anger"),
        ("a21", "NPG_MAN_NLxx3/A21_2D.bus", "MZK Gorzow #613"),
    ] {
        let bus = Vehicle::load(&root(), &format!("Vehicles/{file}")).unwrap();
        let paint = bus.paint(paint).unwrap();
        let base = bus.base(paint, &Vars::new());
        let mut data = json!({"meta":bus.meta,"state":bus.evaluate(&base,0),"variants":{},"defaults":paint.defaults,"tex":bus.sources.iter().map(|x|&x.name).collect::<Vec<_>>(),"boxes":bus.meshes.iter().map(|x|x.bounds).collect::<Vec<_>>()});
        for (k, v) in &bus.catalog.vars {
            if !v.from_paint && v.targets.is_empty() {
                continue;
            }
            let default = *base.get(k).unwrap_or(&0.);
            for n in v.options.keys() {
                let value: f64 = n.parse().unwrap();
                if value == default {
                    continue;
                }
                let mut e = base.clone();
                e.insert(k.to_owned(), value);
                let state = bus.evaluate(&e, 0);
                let changed: Vec<_> = state["visible"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .enumerate()
                    .filter_map(|(i, x)| (x != &data["state"]["visible"][i]).then_some(i))
                    .collect();
                data["variants"][&v.name][n] =
                    json!({"changed":changed,"anchor":state["anchors"][&v.name]});
                if !k.contains("doortype")
                    && !k.contains("ist_sst")
                    && !k.contains("matrix_pos")
                    && !k.contains("wheel_caps")
                    && !k.contains("hide_")
                    && !k.contains("reg_plate_size")
                    && !k.contains("preseries")
                    && !k.contains("mirror_type")
                {
                    break;
                }
            }
        }
        let path = qa.join(format!("{key}.json"));
        fs::write(path, serde_json::to_vec(&data).unwrap()).unwrap();
        fs::write(qa.join(format!("{key}.bin")), &*bus.blob.lock().unwrap()).unwrap();
        println!("{key}: {} meshes", bus.meshes.len());
    }
}
