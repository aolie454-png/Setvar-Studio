#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
use notify::Watcher;
use serde_json::{Value, json};
use setvar_studio::{Result, config, dict, root, storage, vehicle::Vehicle};
use std::{
    sync::{
        Arc, Mutex, RwLock,
        atomic::{AtomicU64, Ordering},
    },
    thread,
    time::Duration,
};
use tauri::{AppHandle, Manager, WebviewUrl, WebviewWindowBuilder, http::Response};
mod companion;
type Shared = Arc<Studio>;
#[derive(Default)]
struct Studio {
    current: RwLock<Option<(u64, Arc<Vehicle>)>>,
    generation: AtomicU64,
    revision: AtomicU64,
    dict_revision: AtomicU64,
    shown: AtomicU64,
    writes: Mutex<()>,
    companion: bool,
}
impl Studio {
    fn get(&self, id: u64) -> Result<Arc<Vehicle>> {
        let lock = self.current.read().unwrap();
        lock.as_ref()
            .filter(|(i, _)| *i == id)
            .map(|(_, v)| v.clone())
            .ok_or_else(|| "车辆已更换".into())
    }
    fn resource(&self, path: &str) -> Option<(Vec<u8>, &'static str)> {
        let mut pieces = path.trim_start_matches('/').split('/');
        let v = self.get(pieces.next()?.parse().ok()?).ok()?;
        match pieces.next()? {
            "mesh" => {
                let mut buf = v.blob.lock().ok()?;
                if buf.is_empty() {
                    return None;
                }
                Some((std::mem::take(&mut *buf), "application/octet-stream"))
            }
            "sample" => Some((
                v.texture_for(
                    pieces.next()?.parse().ok()?,
                    pieces.next()?.parse().ok()?,
                    true,
                )?,
                "image/png",
            )),
            "tex" => Some((
                v.texture(pieces.next()?.parse().ok()?, pieces.next()?.parse().ok()?)?,
                "image/png",
            )),
            _ => None,
        }
    }
    fn run(&self, action: &str, d: &Value, app: AppHandle) -> Result<Value> {
        let text = |k: &str| d[k].as_str().unwrap_or_default();
        match action {
            "boot" => {
                let args: Vec<_> = std::env::args().collect();
                let arg = |s: &str| args.windows(2).find(|w| w[0] == s).map(|w| w[1].clone());
                let dict_file = dict::ensure_file();
                Ok(
                    json!({"companion":self.companion,"bus":arg("--bus"),"paint":arg("--paint"),"duty":storage::duty(),"revision":self.revision.load(Ordering::Relaxed),"dictRevision":self.dict_revision.load(Ordering::Relaxed),"dictPath":dict_file}),
                )
            }
            "pulse" => Ok(json!([
                self.shown.load(Ordering::Relaxed),
                self.revision.load(Ordering::Relaxed),
                self.dict_revision.load(Ordering::Relaxed)
            ])),
            "openDict" => {
                let p = dict::ensure_file();
                storage::open_file_in_editor(&p)?;
                Ok(json!(p))
            }
            "show" => {
                let w = app.get_webview_window("main").ok_or("未找到主窗口")?;
                let _ = w.unminimize();
                w.show().map_err(|e| e.to_string())?;
                let _ = w.set_focus();
                self.shown.fetch_add(1, Ordering::Relaxed);
                Ok(Value::Null)
            }
            "exit" => {
                app.exit(0);
                Ok(Value::Null)
            }
            "scan" => {
                let list = config::scan(&root());
                if list.is_empty() {
                    return Err(format!("未找到车辆，请检查 {}", root().display()));
                }
                Ok(json!(list))
            }
            "duty" => Ok(storage::duty()),
            "load" => {
                let id = self.generation.fetch_add(1, Ordering::SeqCst) + 1;
                let vehicle = Vehicle::load(&root(), text("bus"))?;
                let mut cur = self.current.write().unwrap();
                if self.generation.load(Ordering::SeqCst) != id {
                    return Err("已取消上次加载".into());
                }
                let mut meta = vehicle.meta.clone();
                meta["id"] = json!(id);
                *cur = Some((id, Arc::new(vehicle)));
                Ok(meta)
            }
            _ => {
                let v = self.get(d["id"].as_u64().ok_or("请先选择车辆")?)?;
                match action {
                    "eval" | "screen" | "preview" => {
                        let p = v.paint(text("paint"))?;
                        let vars = storage::variables(&d["setvars"], &v.catalog, false)?;
                        let env = v.base(p, &vars);
                        if action == "eval" {
                            let light = d["light"].as_u64().unwrap_or_default() as u8;
                            if d["quick"].as_bool() == Some(true) {
                                Ok(v.evaluate_quick(&env, light))
                            } else {
                                Ok(v.evaluate(&env, light))
                            }
                        } else {
                            Ok(json!(v.draw_displays(
                                &env,
                                text("line"),
                                text("dest"),
                                action == "preview"
                            )))
                        }
                    }
                    "reloadDict" => Ok(json!(v.reload_dict())),
                    "saveDictEntry" => {
                        let _guard = self.writes.lock().unwrap();
                        let var_name = text("var");
                        if var_name.is_empty() {
                            return Err("变量名无效".into());
                        }
                        let scope = text("scope");
                        let label = text("label").trim().to_string();
                        let description = text("description").trim().to_string();
                        let category = text("category").trim();
                        let side = text("side").trim();
                        let mut dmap = dict::load();
                        let prev = dmap.lookup(&v.bus.file, var_name);
                        let mut entry = dict::VarEntry {
                            label,
                            description,
                            category: (!category.is_empty()).then(|| category.to_string()),
                            side: (!side.is_empty()).then(|| side.to_string()),
                            options: prev.map(|e| e.options).unwrap_or_default(),
                        };
                        if let Some(opts_obj) = d["options"].as_object() {
                            entry.options.clear();
                            for (k, val) in opts_obj {
                                if let Some(s) = val.as_str()
                                    && !s.trim().is_empty()
                                {
                                    entry.options.insert(k.clone(), s.trim().to_string());
                                }
                            }
                        }
                        dmap.upsert(scope, &v.bus.file, var_name, entry);
                        dict::save(&dmap)?;
                        Ok(json!(v.reload_dict()))
                    }
                    "exportDict" => {
                        let _guard = self.writes.lock().unwrap();
                        let p = v.paint(text("paint"))?;
                        let vars = storage::variables(&d["setvars"], &v.catalog, false)?;
                        let env = v.base(p, &vars);
                        let light = d["light"].as_u64().unwrap_or_default() as u8;
                        let (added, path) = v.export_vars_to_dict(&env, light)?;
                        Ok(json!({"added": added, "path": path, "vars": v.vars_list()}))
                    }
                    _ => {
                        let _guard = self.writes.lock().unwrap();
                        storage::action(&v, action, d)
                    }
                }
            }
        }
    }
}
#[tauri::command]
async fn studio(
    action: String,
    data: Value,
    app: AppHandle,
    state: tauri::State<'_, Shared>,
) -> Result<Value> {
    let s = state.inner().clone();
    tauri::async_runtime::spawn_blocking(move || s.run(&action, &data, app))
        .await
        .map_err(|e| e.to_string())?
}
fn main() {
    let companion = std::env::args().any(|a| a == "--companion");
    let shared = Arc::new(Studio {
        companion,
        ..Default::default()
    });
    let resources = shared.clone();
    tauri::Builder::default()
        .manage(shared.clone())
        .register_asynchronous_uri_scheme_protocol("omsi", move |_, req, responder| {
            let s = resources.clone();
            rayon::spawn(move || {
                let (data, mime, status) = match s.resource(req.uri().path()) {
                    Some((b, m)) => (b, m, 200),
                    None => (vec![], "text/plain", 404),
                };
                responder.respond(
                    Response::builder()
                        .status(status)
                        .header("Access-Control-Allow-Origin", "http://tauri.localhost")
                        .header("Content-Type", mime)
                        .header("Cache-Control", "no-store")
                        .body(data)
                        .unwrap(),
                );
            });
        })
        .invoke_handler(tauri::generate_handler![studio])
        .setup(move |app| {
            let main = app.get_webview_window("main").unwrap();
            if companion {
                use tauri::{
                    menu::{Menu, MenuItem},
                    tray::TrayIconBuilder,
                };
                let show = MenuItem::with_id(app, "show", "打开配置器", true, None::<&str>)?;
                let exit = MenuItem::with_id(app, "exit", "退出伴随模式", true, None::<&str>)?;
                let menu = Menu::with_items(app, &[&show, &exit])?;
                let mut tray = TrayIconBuilder::new()
                    .menu(&menu)
                    .tooltip("Setvar 配置器")
                    .show_menu_on_left_click(true);
                if let Some(icon) = app.default_window_icon() {
                    tray = tray.icon(icon.clone())
                }
                let tray = tray
                    .on_menu_event(|app, event| {
                        let action = event.id().as_ref();
                        let state = app.state::<Shared>();
                        if matches!(action, "show" | "exit") {
                            let _ = state.run(action, &Value::Null, app.clone());
                        }
                    })
                    .build(app)?;
                app.manage(tray);
                let overlay = WebviewWindowBuilder::new(
                    app,
                    "companion",
                    WebviewUrl::App("overlay.html".into()),
                )
                .title("Setvar 配置器")
                .visible(false)
                .inner_size(146., 38.)
                .resizable(false)
                .decorations(false)
                .skip_taskbar(true)
                .always_on_top(true)
                .focused(false)
                .focusable(false)
                .build()?;
                companion::follow(overlay);
                let hide = main.clone();
                main.on_window_event(move |ev| {
                    if let tauri::WindowEvent::CloseRequested { api, .. } = ev {
                        api.prevent_close();
                        let _ = hide.hide();
                    }
                });
            } else {
                let monitor = main.current_monitor()?.map(|m| {
                    (
                        m.size().width as f64 / m.scale_factor(),
                        m.size().height as f64 / m.scale_factor(),
                    )
                });
                if let Some((w, h)) = monitor {
                    main.set_size(tauri::LogicalSize::new(
                        (w * 0.9).clamp(1080., 1560.),
                        (h * 0.88).clamp(660., 960.),
                    ))?;
                    main.center()?;
                }
                main.show()?;
            }
            thread::spawn(move || {
                let (tx, rx) = std::sync::mpsc::channel();
                let Ok(mut watcher) = notify::recommended_watcher(tx) else {
                    return;
                };
                if watcher
                    .watch(&setvar_studio::home(), notify::RecursiveMode::NonRecursive)
                    .is_err()
                {
                    return;
                }
                for event in rx.into_iter().flatten() {
                    if event
                        .paths
                        .iter()
                        .any(|p| p.ends_with("launcher-duty.json"))
                    {
                        thread::sleep(Duration::from_millis(120));
                        shared.revision.fetch_add(1, Ordering::Relaxed);
                    }
                    if event
                        .paths
                        .iter()
                        .any(|p| p.ends_with("setvar-dictionary.json"))
                    {
                        thread::sleep(Duration::from_millis(120));
                        shared.dict_revision.fetch_add(1, Ordering::Relaxed);
                    }
                }
            });
            Ok(())
        })
        .run(tauri::generate_context!())
        .expect("无法初始化窗口");
}
