use setvar_studio::{Vars, config, root, texture, vehicle::Vehicle};
#[test]
#[ignore]
fn fleet() {
    let root = root();
    let list = config::scan(&root);
    println!("车型 {}", list.len());
    assert!(
        !list
            .iter()
            .any(|b| b.file.ends_with("MB_C2_E6_Gn_trail.bus"))
    );
    for file in [
        "NPG_MAN_NLxx3/A21_2D.bus",
        "MB_C2_EN_BVG/MB_C2_E6_Gn_main.bus",
        "N_MAN_NL_Enhanced_V4/A21_2D.bus",
        "BRT_C2-Solo/C2_2T.bus",
        "[Public]SWB6128V8/SWB6128V8_SC9DF260Q5_QJ6MT_2018.bus",
        "TH_Ueberlandbus/O550_Euro2.bus",
        "CW_IVECOBUS_LOWENTRY_FAMILY/cw_12m_classic.bus",
    ] {
        let now = std::time::Instant::now();
        let bus = Vehicle::load(&root, &format!("Vehicles/{file}")).unwrap();
        let p = bus
            .paint("MZK Gorzow #613")
            .or_else(|_| bus.paint("Mueller (LIT-YP 22)"))
            .or_else(|_| bus.paint("Predvadeci_vuz"))
            .or_else(|_| bus.paint(&bus.bus.paint))
            .unwrap_or(&bus.catalog.paints[0]);
        println!(
            "{file} in {:?} · {} parts {} meshes {}ms {} vars {} paints · {} · {:?} · {} MB · warnings {} {:?}",
            now.elapsed(),
            bus.parts.len(),
            bus.meshes.len(),
            bus.mesh_ms,
            bus.catalog.vars.len(),
            bus.catalog.paints.len(),
            p.name,
            bus.bounds,
            bus.blob.lock().unwrap().len() / 1000000,
            bus.warnings.len(),
            bus.warnings.iter().take(3).collect::<Vec<_>>()
        );
        let base = bus.base(p, &Vars::new());
        let out = bus.evaluate(&base, 0);
        assert!(!bus.blob.lock().unwrap().is_empty());
        assert_eq!(out["visible"].as_array().unwrap().len(), bus.meshes.len());
        assert!(
            bus.warnings.iter().all(|w| w.starts_with("缺少模型")),
            "{:?}",
            bus.warnings
        );
        assert!(bus.meshes.iter().any(|m| !m.motions.is_empty()));
        if file.contains("NPG") {
            assert_eq!(p.name, "MZK Gorzow #613");
            assert_eq!(out["anchors"]["vis_doortype_1"]["inside"], false);
            assert_eq!(out["anchors"]["vis_front_window_splitted"]["inside"], false);
            assert!(bus.bus.driver_view.is_some());
            // Pax camera must skip exterior spotter cameras (-15m away) and stay inside cabin
            assert!(bus.bus.pax.unwrap()[0].abs() < 1.35);
            let mut e = base.clone();
            e.insert("vis_doortype_1".into(), 1.);
            assert_ne!(bus.evaluate(&e, 0)["visible"], out["visible"]);
            assert!(
                bus.catalog
                    .vars
                    .keys()
                    .filter(|k| k.starts_with("vis_"))
                    .count()
                    >= 191
            );
        }
        if file.contains("BVG") {
            assert_eq!(bus.parts.len(), 2);
            assert!((18.0..19.0).contains(&(bus.bounds[1][2] - bus.bounds[0][2])));
            assert!(
                bus.meshes
                    .iter()
                    .flat_map(|m| &m.motions)
                    .any(|a| !a.curve.is_empty())
            );
            assert_eq!(bus.catalog.vars["matrix_variante"].options.len(), 3);
            let glass = bus.resolve(0, "Scheinwerfer_Glas.tga", p).unwrap();
            assert_eq!(texture::load(&glass).unwrap().dimensions(), (1, 1));
            assert_eq!(out["anchors"]["Tuer2_IST_SST"]["inside"], false);
            assert!(out["anchors"]["ALMEX_Input_Linie"].is_null());
        }
        if file.contains("BRT") {
            assert!(
                bus.meta["meshes"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .flat_map(|m| m["subs"].as_array().unwrap())
                    .filter(|s| s["tex"].is_number())
                    .any(|s| s["color"] == serde_json::json!([1.0, 1.0, 1.0, 1.0]))
            );
        }

        if file.contains("TH_Ueberlandbus") {
            let opts = out["options"].as_object().unwrap();
            // Derived script vis_* outputs and manual-bus dead Setvars must be hidden
            for hidden in [
                "vis_eluke_vorne",
                "vis_mluke_vorne",
                "vis_dachluke_vorne",
                "vis_felge",
                "vis_automatic_123",
            ] {
                assert!(!opts.contains_key(hidden), "should hide {hidden}");
            }
            // Dependent Setvar: vis_fahrgastpendel_off active when begleitersitz=0, hidden when begleitersitz=3
            assert!(opts.contains_key("vis_fahrgastpendel_off"));
            let mut gated = base.clone();
            gated.insert("vis_begleitersitz".into(), 3.);
            let gated_out = bus.evaluate(&gated, 0);
            assert!(
                !gated_out["options"]
                    .as_object()
                    .unwrap()
                    .contains_key("vis_fahrgastpendel_off"),
                "vis_fahrgastpendel_off must hide when vis_begleitersitz=3"
            );
            // Main body & front door submesh 0 must remain opaque (not clobbered by instance 1 or Envir_Brightness)
            let meshes_meta = bus.meta["meshes"].as_array().unwrap();
            for target_file in ["O550_Aussenmesh_E2.o3d", "O550_Tuer_01_ext.o3d"] {
                let m = meshes_meta
                    .iter()
                    .find(|m| m["file"].as_str().unwrap_or("").ends_with(target_file))
                    .unwrap();
                let sub0 = &m["subs"].as_array().unwrap()[0];
                assert_eq!(sub0["blend"], false, "{target_file} sub0 must be opaque");
                assert_eq!(sub0["scale"], "", "{target_file} sub0 must ignore Envir_Brightness");
            }
            // Transmap O550_Trans.dds must punch transparent window holes (alpha == 0)
            let trans_src = bus
                .sources
                .iter()
                .position(|s| s.trans.to_lowercase().contains("o550_trans"))
                .unwrap();
            let paint_idx = bus.catalog.paints.iter().position(|x| x.name == p.name).unwrap();
            let png = bus.texture(trans_src, paint_idx).unwrap();
            let decoded = image::load_from_memory(&png).unwrap().into_rgba8();
            assert!(
                decoded.pixels().any(|px| px[3] == 0),
                "O550_Trans.dds must preserve alpha cutout holes"
            );
            println!(
                "TH_Ueberlandbus active vars: {} / {}",
                opts.len(),
                bus.catalog.vars.len()
            );
            assert_eq!(out["anchors"]["vis_piktogramm_kinderwagen"]["inside"], false);
        }

        if file.contains("CW_IVECOBUS") {
            // Standalone `#` separator lines in Predvadeci_vuz.cti must never become variable labels
            assert!(
                bus.catalog.vars.values().all(|v| v.label != "#"),
                "no variable label may be literal '#'"
            );
            // Exterior accessories must stay outside (inside == false)
            for ext_var in [
                "sv_front_lights_req",
                "sv_wheels",
                "sv_display_front",
                "sv_display_front_extCover",
                "sv_display_side_L",
                "sv_display_side_R",
                "sv_display_back",
                "sv_doors_cover",
                "sv_side_speaker",
                "sv_windows",
            ] {
                assert_eq!(
                    out["anchors"][ext_var]["inside"], false,
                    "{ext_var} must be exterior"
                );
            }
            // True interior accessories must stay inside (inside == true)
            for int_var in [
                "sv_display_front_intCover",
                "sv_door_plastic_req",
                "sv_doors_toplights_c",
                "sv_curtains_req",
                "sv_carpets",
                "sv_dash_alarm",
                "sv_radio",
                "sv_usb_req",
            ] {
                assert_eq!(
                    out["anchors"][int_var]["inside"], true,
                    "{int_var} must be interior"
                );
            }
            let dv = bus.bus.driver_view.expect("CW 12m driver_view must be parsed");
            assert!((dv.fov - 60.0).abs() < 1.0);
            assert!((dv.pitch + 13.0).abs() < 1.0);
        }

        let mut counts = [0; 4];
        for v in bus.catalog.vars.values() {
            counts[v.category as usize] += 1
        }
        println!(
            "categories {:?} visible {} anchors {} door1 {:?} lights {} anim {} curves {}",
            counts,
            out["visible"]
                .as_array()
                .unwrap()
                .iter()
                .filter(|v| v.as_bool() == Some(true))
                .count(),
            out["anchors"].as_object().unwrap().len(),
            out["anchors"]["vis_doortype_1"]["p"],
            bus.meta["lights"].as_array().unwrap().len(),
            bus.meshes.iter().filter(|m| !m.motions.is_empty()).count(),
            bus.meshes
                .iter()
                .flat_map(|m| &m.motions)
                .filter(|a| !a.curve.is_empty())
                .count()
        );
        let mut samples = std::collections::HashSet::new();
        let choices = if file.contains("Enhanced") {
            (0..=14).chain(50..=62).chain([90]).collect::<Vec<_>>()
        } else if file.contains("BVG") {
            vec![0, 1, 2]
        } else {
            vec![0]
        };
        for x in choices {
            let mut e = base.clone();
            if file.contains("BVG") {
                e.insert("matrix_variante".into(), x as f64);
            }
            if file.contains("Enhanced") {
                e.insert("vis_matrix_font_set".into(), x as f64);
            }
            let fonts = bus.screen(&e, "613", "GRUNDORF");
            let pixels = bus.screen_stats();
            println!("variant {x} fonts {:?} pixels {:?}", fonts.first(), pixels);
            assert!(!fonts.is_empty());
            samples.insert(pixels[0][1]);
            assert!(pixels[0][1] > 0, "{file} variant {x} blank");
        }
        if file.contains("BVG") {
            assert_eq!(samples.len(), 3)
        }
        if file.contains("Enhanced") {
            assert!(samples.len() >= 12)
        }
        let mut missed = vec![];
        let mut bad = vec![];
        for s in &bus.sources {
            if s.script.is_some() {
                continue;
            }
            if let Some(f) = bus.resolve(s.part, &s.name, p) {
                if texture::load(&f).is_none() {
                    bad.push(s.name.clone())
                }
            } else {
                missed.push(s.name.clone())
            }
        }
        assert!(bad.is_empty(), "{bad:?}");
        assert!(
            missed.iter().all(|s| {
                let l = s.to_lowercase();
                l == "registration_plate_finland.png"
                    || file.contains("TH_Ueberlandbus")
                    || file.contains("CW_IVECOBUS")
            }),
            "{missed:?}"
        );
        println!(
            "{} tex · missing {} {:?} · decode {} {:?}",
            bus.sources.len(),
            missed.len(),
            missed.iter().take(12).collect::<Vec<_>>(),
            bad.len(),
            bad.iter().take(6).collect::<Vec<_>>()
        );
    }
}
