use super::*;
use crate::{
    cti::{Catalog, Paint},
    vehicle::Vehicle,
};
use std::{
    fs::OpenOptions,
    io::Write,
    time::{SystemTime, UNIX_EPOCH},
};
fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}
fn normalize(bus: &str) -> String {
    let s = bus.trim().replace('\\', "/").to_lowercase();
    s.rfind("vehicles/").map(|i| s[i..].into()).unwrap_or(s)
}
pub fn preset_file(bus: &str) -> PathBuf {
    let s = normalize(bus);
    let slug: String = Path::new(&s)
        .file_stem()
        .unwrap_or_default()
        .to_string_lossy()
        .chars()
        .map(|c| if c.is_alphanumeric() { c } else { '_' })
        .take(32)
        .collect();
    let hash = s.bytes().fold(0xcbf29ce484222325u64, |h, b| {
        (h ^ b as u64).wrapping_mul(0x100000001b3)
    });
    home()
        .join("setvar-presets")
        .join(format!("{slug}-{hash:012x}.json"))
}
fn load_json(p: &Path) -> Result<Value> {
    serde_json::from_str(&read(p)?).map_err(|e| format!("无法读取 {} · {e}", p.display()))
}
fn create(p: &Path, data: &[u8]) -> Result<()> {
    let mut f = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(p)
        .map_err(|e| {
            if e.kind() == std::io::ErrorKind::AlreadyExists {
                "同名文件已存在，请换名".into()
            } else {
                e.to_string()
            }
        })?;
    f.write_all(data)
        .and_then(|_| f.sync_all())
        .map_err(|e| e.to_string())
}
fn replace_json(p: &Path, val: &Value, old: Option<&Value>) -> Result<()> {
    let bytes = serde_json::to_vec_pretty(val).map_err(|e| e.to_string())?;
    if old.is_none() {
        return create(p, &bytes);
    }
    let tmp = p.with_extension(format!("{}.{}.tmp", std::process::id(), now()));
    create(&tmp, &bytes)?;
    let r = if load_json(p).ok().as_ref() != old {
        Err("文件已被其他程序更新，请重新读取".into())
    } else {
        fs::rename(&tmp, p).map_err(|e| e.to_string())
    };
    if r.is_err() {
        let _ = fs::remove_file(tmp);
    }
    r
}
fn string<'a>(obj: &'a Value, key: &str) -> &'a str {
    obj[key].as_str().unwrap_or("").trim()
}
fn validate_name(s: &str) -> Result<()> {
    if s.is_empty()
        || s.len() > 180
        || s.contains(['[', ']', '\n', '\r', '\0'])
        || s.chars().any(char::is_control)
    {
        return Err("请输入有效名称".into());
    }
    Ok(())
}
pub fn variables(obj: &Value, cat: &Catalog, intersection: bool) -> Result<Vars> {
    let mut result = Vars::new();
    let vars = obj.as_object().ok_or("预设变量格式无效")?;
    for (k, v) in vars {
        if let Some(item) = cat.vars.get(&k.to_lowercase()) {
            let num = v
                .as_f64()
                .or_else(|| v.as_str().and_then(|s| s.trim().parse().ok()))
                .filter(|n| n.is_finite())
                .ok_or_else(|| format!("{} 不是有效数值", item.name))?;
            if item.name.contains([',', '=', '\r', '\n', '\0']) {
                return Err("变量名包含无效字符".into());
            }
            result.insert(item.name.clone(), num.to_string());
        } else if !intersection {
            return Err(format!("未知变量 {k}"));
        }
    }
    Ok(result)
}
pub fn presets(bus: &str) -> Result<Value> {
    let p = preset_file(bus);
    if !p.exists() {
        return Ok(json!([]));
    }
    let v = load_json(&p)?;
    if !v.is_array() {
        return Err("个人预设文件格式无效，已保留原文件".into());
    }
    Ok(v)
}
fn save(bus: &str, name: &str, paint: &str, vars: &Vars, delete: bool) -> Result<Value> {
    validate_name(name)?;
    let path = preset_file(bus);
    fs::create_dir_all(path.parent().unwrap()).map_err(|e| e.to_string())?;
    let old = if path.exists() {
        Some(presets(bus)?)
    } else {
        None
    };
    let mut entries = old.clone().unwrap_or(json!([]));
    let list = entries.as_array_mut().unwrap();
    list.retain(|v| string(v, "name").to_lowercase() != name.to_lowercase());
    if !delete {
        list.push(json!({"name":name,"paint":paint,"setvars":vars,"updated_at":now()}))
    }
    list.sort_by_key(|v| string(v, "name").to_lowercase());
    replace_json(&path, &entries, old.as_ref())?;
    Ok(entries)
}
fn cti_bytes(source: &Path, body: &str) -> Result<Vec<u8>> {
    let data = fs::read(source).map_err(|e| e.to_string())?;
    if data.starts_with(&[255, 254]) || data.get(1) == Some(&0) {
        return Ok([255, 254]
            .into_iter()
            .chain(body.encode_utf16().flat_map(u16::to_le_bytes))
            .collect());
    }
    if data.starts_with(&[239, 187, 191]) {
        return Ok(format!("\u{feff}{body}").into_bytes());
    }
    if std::str::from_utf8(&data).is_ok() && !data.is_ascii() {
        return Ok(body.as_bytes().to_vec());
    }
    let (bytes, _, bad) = encoding_rs::WINDOWS_1252.encode(body);
    if bad {
        return Err("原车使用西欧编码，请使用该编码支持的涂装名".into());
    }
    Ok(bytes.into_owned())
}
fn new_paint(cat: &Catalog, p: &Paint, name: &str, filename: &str, vars: &Vars) -> Result<PathBuf> {
    validate_name(name)?;
    validate_name(filename)?;
    let file = if filename.to_lowercase().ends_with(".cti") {
        filename.to_string()
    } else {
        format!("{filename}.cti")
    };
    let stem = file[..file.len() - 4]
        .trim_matches([' ', '.'])
        .to_uppercase();
    if stem.is_empty()
        || file.contains(['/', '\\', ':', '*', '?', '"', '<', '>', '|'])
        || file.starts_with('.')
        || matches!(stem.as_str(), "CON" | "AUX" | "PRN" | "NUL")
        || stem.starts_with("COM") && stem[3..].parse::<u8>().is_ok()
        || stem.starts_with("LPT") && stem[3..].parse::<u8>().is_ok()
    {
        return Err("文件名无效，请只填文件名".into());
    }
    if p.items.is_empty() || !cat.dirs.contains(&p.dir) {
        return Err("当前涂装没有可复制的贴图映射".into());
    }
    for dir in &cat.dirs {
        for e in fs::read_dir(dir).map_err(|e| e.to_string())? {
            let f = e.map_err(|e| e.to_string())?.path();
            if ext(&f) != "cti" {
                continue;
            }
            if f.file_name().unwrap().to_string_lossy().to_lowercase() == file.to_lowercase() {
                return Err("同名文件已存在，请换名".into());
            }
            let contents = read(&f)?;
            let mut lines = contents.lines();
            while let Some(line) = lines.next() {
                if line.trim().eq_ignore_ascii_case("[item]")
                    && lines.next().unwrap_or("").trim().to_lowercase() == name.to_lowercase()
                {
                    return Err("同车已存在此涂装名".into());
                }
            }
        }
    }
    let mut body = String::new();
    for (k, t) in &p.items {
        body += &format!("[item]\r\n{name}\r\n{k}\r\n{t}\r\n\r\n")
    }
    let mut all = p.defaults.clone();
    all.extend(vars.clone());
    for (k, v) in all {
        body += &format!("[setvar]\r\n{k}\r\n{v}\r\n\r\n")
    }
    let dst = p.dir.join(&file);
    create(&dst, &cti_bytes(&p.source, &body)?)?;
    Ok(dst)
}
pub fn duty_path() -> PathBuf {
    home().join("launcher-duty.json")
}
pub fn openomsi_dir() -> PathBuf {
    if let Some(p) = std::env::var_os("OPENOMSI_EXE")
        && let Some(dir) = PathBuf::from(p).parent()
    {
        return dir.to_path_buf();
    }
    if let Ok(cfg) = load_json(&home().join("launcher.json")) {
        let g = string(&cfg, "game");
        if !g.is_empty()
            && let Some(dir) = Path::new(g).parent()
            && dir.is_dir()
        {
            return dir.to_path_buf();
        }
    }
    if let Some(local) = std::env::var_os("LOCALAPPDATA") {
        let p = PathBuf::from(local).join("Programs").join("openOMSI");
        if p.is_dir() {
            return p;
        }
    }
    for cand in [r"C:\openOMSI", r"D:\openOMSI", r"E:\openOMSI"] {
        let p = PathBuf::from(cand);
        if p.is_dir() {
            return p;
        }
    }
    PathBuf::from("openOMSI")
}
pub fn openomsi_launcher_exe() -> PathBuf {
    if let Some(p) = std::env::var_os("OPENOMSI_LAUNCHER_EXE") {
        return PathBuf::from(p);
    }
    let dir = openomsi_dir();
    for name in [
        "openomsi-launcher-app.exe",
        "openomsi-launcher.exe",
        "openomsi.exe",
    ] {
        let p = dir.join(name);
        if p.is_file() {
            return p;
        }
    }
    dir.join("openomsi-launcher-app.exe")
}
fn find_openomsi_launcher_windows() -> Vec<(isize, u32)> {
    use windows_sys::{
        Win32::{
            Foundation::{CloseHandle, HWND, LPARAM},
            System::Threading::{
                OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
            },
            UI::WindowsAndMessaging::{EnumWindows, GetWindowThreadProcessId, IsWindowVisible},
        },
        core::BOOL,
    };
    unsafe extern "system" fn cb(hwnd: HWND, lparam: LPARAM) -> BOOL {
        unsafe {
            if IsWindowVisible(hwnd) == 0 {
                return 1;
            }
            let mut pid = 0u32;
            GetWindowThreadProcessId(hwnd, &mut pid);
            if pid == 0 {
                return 1;
            }
            let proc = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
            if proc.is_null() {
                return 1;
            }
            let mut buf = [0u16; 1024];
            let mut len = buf.len() as u32;
            let ok = QueryFullProcessImageNameW(proc, 0, buf.as_mut_ptr(), &mut len);
            CloseHandle(proc);
            if ok != 0 {
                let path = String::from_utf16_lossy(&buf[..len as usize]).to_lowercase();
                if path.ends_with("\\openomsi-launcher-app.exe")
                    || path.ends_with("\\openomsi-launcher.exe")
                {
                    let list = &mut *(lparam as *mut Vec<(isize, u32)>);
                    list.push((hwnd as isize, pid));
                }
            }
            1
        }
    }
    let mut found: Vec<(isize, u32)> = Vec::new();
    unsafe {
        EnumWindows(Some(cb), &mut found as *mut _ as LPARAM);
    }
    found
}
fn close_launcher_windows(wins: &[(isize, u32)]) -> bool {
    use windows_sys::Win32::{
        Foundation::{CloseHandle, HWND, WAIT_OBJECT_0},
        System::Threading::{OpenProcess, PROCESS_SYNCHRONIZE, WaitForSingleObject},
        UI::WindowsAndMessaging::{PostMessageW, WM_CLOSE},
    };
    let mut pids: Vec<u32> = wins.iter().map(|&(_, p)| p).collect();
    pids.sort_unstable();
    pids.dedup();
    for &(hwnd, _) in wins {
        unsafe {
            PostMessageW(hwnd as HWND, WM_CLOSE, 0, 0);
        }
    }
    let mut all_closed = true;
    for pid in pids {
        unsafe {
            let h = OpenProcess(PROCESS_SYNCHRONIZE, 0, pid);
            if !h.is_null() {
                let w = WaitForSingleObject(h, 2800);
                CloseHandle(h);
                if w != WAIT_OBJECT_0 {
                    all_closed = false;
                }
            }
        }
    }
    all_closed
}
fn focus_drive_page_async(pid: u32) {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    std::thread::spawn(move || {
        // Non-invasive Windows UI Automation: waits up to 10s for the newly launched openOMSI
        // window (exact PID) to render its navigation bar, then invokes the "Drive" / "驾驶" tab.
        let script = format!(
            r#"
$ErrorActionPreference = 'SilentlyContinue'
Add-Type -AssemblyName UIAutomationClient, UIAutomationTypes
$root = [System.Windows.Automation.AutomationElement]::RootElement
$pidCond = New-Object System.Windows.Automation.PropertyCondition([System.Windows.Automation.AutomationElement]::ProcessIdProperty, {pid})
$btnCond = New-Object System.Windows.Automation.PropertyCondition([System.Windows.Automation.AutomationElement]::ControlTypeProperty, [System.Windows.Automation.ControlType]::Button)
$targets = @('驾驶', 'Drive', '駕駛', 'Fahren', 'Conduire')
for ($i = 0; $i -lt 32; $i++) {{
  Start-Sleep -Milliseconds 320
  $win = $root.FindFirst([System.Windows.Automation.TreeScope]::Children, $pidCond)
  if (-not $win) {{ continue }}
  $btns = $win.FindAll([System.Windows.Automation.TreeScope]::Descendants, $btnCond)
  if (-not $btns -or $btns.Count -lt 3) {{ continue }}
  foreach ($b in $btns) {{
    $n = $b.Current.Name
    if ($n -and ($targets -contains $n.Trim())) {{
      $pat = $null
      if ($b.TryGetCurrentPattern([System.Windows.Automation.InvokePattern]::Pattern, [ref]$pat)) {{
        $pat.Invoke()
        exit 0
      }}
    }}
  }}
}}
"#
        );
        let _ = std::process::Command::new("powershell.exe")
            .args([
                "-NoProfile",
                "-NonInteractive",
                "-WindowStyle",
                "Hidden",
                "-Command",
                &script,
            ])
            .creation_flags(CREATE_NO_WINDOW)
            .status();
    });
}
pub fn open_file_in_editor(path: &Path) -> Result<()> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::UI::{Shell::ShellExecuteW, WindowsAndMessaging::SW_SHOWNORMAL};
    let verb: Vec<u16> = "open\0".encode_utf16().collect();
    let file: Vec<u16> = path
        .as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    let res = unsafe {
        ShellExecuteW(
            std::ptr::null_mut(),
            verb.as_ptr(),
            file.as_ptr(),
            std::ptr::null(),
            std::ptr::null(),
            SW_SHOWNORMAL,
        ) as isize
    };
    if res <= 32 {
        std::process::Command::new("notepad.exe")
            .arg(path)
            .spawn()
            .map_err(|e| format!("无法打开文件 · {e}"))?;
    }
    Ok(())
}
fn write_launcher_duty(bus: &str, paint: &str, vars: &Vars) -> Result<()> {
    let path = duty_path();
    fs::create_dir_all(path.parent().unwrap()).map_err(|e| e.to_string())?;
    let old = if path.exists() {
        Some(load_json(&path)?)
    } else {
        None
    };
    let mut next = old.clone().unwrap_or_else(|| {
        json!({
            "autostart": false,
            "bus": "",
            "comfortable_cabin_on_start": false,
            "date": "1989-05-30",
            "entry": -1,
            "free": false,
            "hof": "",
            "hof_manual": false,
            "line": null,
            "map": "maps/Grundorf/global.cfg",
            "number": "",
            "on_foot": false,
            "paint": "",
            "passengers": true,
            "phase": "mid",
            "plate": "",
            "schedule": true,
            "season": "auto",
            "setvars": {},
            "time": 540,
            "tour": null,
            "traffic": 30,
            "version": 2,
            "weather": ""
        })
    });
    next["bus"] = json!(bus);
    next["paint"] = json!(paint);
    next["setvars"] = json!(vars);
    replace_json(&path, &next, old.as_ref())
}
pub fn duty() -> Value {
    let d = load_json(&duty_path()).unwrap_or_default();
    let mut out = json!({});
    for key in [
        "bus",
        "paint",
        "map",
        "time",
        "traffic",
        "line",
        "number",
        "setvars",
        "passengers",
        "tour",
        "start_trip",
    ] {
        out[key] = d[key].clone()
    }
    out
}
pub fn launch_args(bus: &str, paint: &str, vars: &Vars, d: &Value) -> Vec<String> {
    let minutes = d["time"].as_u64().unwrap_or(720) % 1440;
    let map = string(d, "map");
    let map = if map.is_empty() {
        "maps/Grundorf/global.cfg"
    } else {
        map
    };
    let mut args = vec![
        "--root".into(),
        root().display().to_string(),
        "--no-menu".into(),
        "--map".into(),
        map.into(),
        "--bus".into(),
        bus.into(),
        "--time".into(),
        format!("{:02}:{:02}", minutes / 60, minutes % 60),
        "--traffic".into(),
        d["traffic"].as_u64().unwrap_or(30).to_string(),
    ];
    for (flag, val) in [
        ("--paint", paint),
        ("--number", string(d, "number")),
        ("--hof", string(d, "hof")),
        ("--date", string(d, "date")),
        ("--weather", string(d, "weather")),
        ("--plate", string(d, "plate")),
    ] {
        if !val.is_empty() {
            args.extend([flag.into(), val.into()])
        }
    }
    if d["passengers"].as_bool().unwrap_or(true) {
        args.push("--passengers".into())
    }
    if d["comfortable_cabin_on_start"] == true {
        args.push("--comfortable-cabin-on-start".into())
    }
    if d["entry"].as_i64().unwrap_or(-1) < 0 {
        args.push("--auto-entry".into())
    } else {
        args.extend(["--entry".into(), d["entry"].to_string()])
    }
    if d["schedule"] == true {
        args.push("--schedule".into());
        let line = string(d, "line");
        if !line.is_empty() {
            args.extend(["--line".into(), line.into()])
        }
        let t = string(d, "tour");
        let parsed = serde_json::from_str::<Value>(t).unwrap_or_default();
        let tour = parsed[1].as_str().unwrap_or(t);
        if !tour.is_empty() {
            args.extend(["--tour".into(), tour.into()])
        }
        if let Some(n) = d["start_trip"][2].as_u64() {
            args.extend(["--trip".into(), n.to_string(), "--whole-tour".into()])
        }
    }
    if !vars.is_empty() {
        args.extend([
            "--setvar".into(),
            vars.iter()
                .map(|(k, v)| format!("{k}={v}"))
                .collect::<Vec<_>>()
                .join(","),
        ])
    }
    args
}
pub fn action(v: &Vehicle, action: &str, d: &Value) -> Result<Value> {
    let name = string(d, "name");
    let bus = &v.bus.file;
    let p = v.paint(string(d, "paint"))?;
    let vars = variables(&d["setvars"], &v.catalog, false)?;
    match action {
        "presets" => presets(bus),
        "save" | "delete" => save(bus, name, &p.name, &vars, action == "delete"),
        "newPaint" => {
            let path = new_paint(&v.catalog, p, name, string(d, "filename"), &vars)?;
            Ok(json!(path))
        }
        "export" => {
            validate_name(name)?;
            let Some(path) = rfd::FileDialog::new()
                .add_filter("JSON", &["json"])
                .set_file_name("Setvar.json")
                .save_file()
            else {
                return Ok(Value::Null);
            };
            if ext(&path) != "json" {
                return Err("请选择新的 .json 文件".into());
            }
            let dir = path.parent().ok_or("导出目录无效")?;
            let game = std::env::var_os("OPENOMSI_EXE")
                .map(PathBuf::from)
                .unwrap_or_else(|| openomsi_dir().join("openomsi.exe"));
            if inside(&root(), dir).is_some()
                || game
                    .parent()
                    .is_some_and(|base| inside(base, dir).is_some())
                || inside(&home(), dir).is_some()
            {
                return Err("请选择游戏和启动器目录以外的位置导出".into());
            }
            let value = json!({"bus":bus,"paint":p.name,"preset_name":name,"setvars":vars,"created_at":now()});
            create(&path, &serde_json::to_vec_pretty(&value).unwrap())?;
            Ok(json!(path))
        }
        "import" => {
            let Some(path) = rfd::FileDialog::new()
                .add_filter("JSON", &["json"])
                .pick_file()
            else {
                return Ok(Value::Null);
            };
            if fs::metadata(&path).map_err(|e| e.to_string())?.len() > 2_000_000 {
                return Err("预设文件过大".into());
            }
            let item = load_json(&path)?;
            let src = normalize(string(&item, "bus"));
            let target = normalize(bus);
            if src.is_empty() || Path::new(&src).parent() != Path::new(&target).parent() {
                return Err("预设与当前车辆不属于同一车系目录".into());
            }
            let matched = variables(&item["setvars"], &v.catalog, true)?;
            let total = item["setvars"].as_object().unwrap().len();
            if total > 0 && matched.is_empty() {
                return Err("没有匹配当前车型的变量".into());
            }
            Ok(
                json!({"name":item["preset_name"],"paint":if src==target{string(&item,"paint")}else{&p.name},"setvars":matched,"total":total,"same":src==target}),
            )
        }
        "sync" => {
            save(
                bus,
                if name.is_empty() {
                    "启动器配置"
                } else {
                    name
                },
                &p.name,
                &vars,
                false,
            )?;
            write_launcher_duty(bus, &p.name, &vars)?;
            Ok(json!(true))
        }
        "configure" => {
            save(bus, "启动器配置", &p.name, &vars, false)?;
            let wins = find_openomsi_launcher_windows();
            let was_running = !wins.is_empty();
            if was_running {
                let closed = close_launcher_windows(&wins);
                write_launcher_duty(bus, &p.name, &vars)?;
                if !closed {
                    return Ok(json!({"status": "busy"}));
                }
            } else {
                write_launcher_duty(bus, &p.name, &vars)?;
            }
            let launcher = openomsi_launcher_exe();
            let child = std::process::Command::new(&launcher)
                .current_dir(launcher.parent().ok_or("openOMSI 路径无效")?)
                .spawn()
                .map_err(|e| format!("无法启动 openOMSI · {e}"))?;
            focus_drive_page_async(child.id());
            Ok(json!({
                "status": if was_running { "updated" } else { "launched" },
                "launcher": launcher
            }))
        }
        "launch" => {
            let exe = std::env::var_os("OPENOMSI_EXE")
                .map(PathBuf::from)
                .unwrap_or_else(|| openomsi_dir().join("openomsi.exe"));
            let duty = if duty_path().exists() {
                load_json(&duty_path())?
            } else {
                Value::Null
            };
            let args = launch_args(bus, &p.name, &vars, &duty);
            std::process::Command::new(&exe)
                .args(args)
                .current_dir(exe.parent().ok_or("程序路径无效")?)
                .spawn()
                .map_err(|e| format!("无法启动 openOMSI · {e}"))?;
            Ok(json!(true))
        }
        _ => Err("操作无效".into()),
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn compat() {
        assert_eq!(
            preset_file("Vehicles/NPG_MAN_NLxx3/A21_2D.bus")
                .file_name()
                .unwrap(),
            "a21_2d-a80426ff6a165e79.json"
        );
    }
    #[test]
    fn args() {
        let d = json!({"time":661,"traffic":40,"number":"0081","schedule":true,"tour":"[0,\"01\",\"Linie 100\",\"799\"]","start_trip":["100","01",21,661],"line":"100"});
        let a = launch_args(
            "a.bus",
            "red",
            &Vars::from([("vis".into(), "3".into())]),
            &d,
        );
        assert!(a.windows(2).any(|w| w == ["--time", "11:01"]));
        assert!(a.windows(2).any(|w| w == ["--tour", "01"]));
        assert_eq!(a.last().unwrap(), "vis=3");
    }
    #[test]
    fn no_overwrite() {
        let dir = std::env::temp_dir().join(format!("studio-cti-{}-{}", now(), std::process::id()));
        fs::create_dir(&dir).unwrap();
        let src = dir.join("original.cti");
        let old = "[item]\nRed\nbody\nred.tga\n[setvar]\nvis_a\n1\n[setvar]\nvis_b\n5\n";
        fs::write(&src, old).unwrap();
        let mut c = Catalog::default();
        c.scan(&dir);
        let p = &c.paints[0];
        let vars = Vars::from([("vis_a".into(), "2".into())]);
        for (name, file) in [
            ("Red", "a"),
            ("red", "a"),
            ("New", "original.cti"),
            ("New", "..\\out"),
            ("New", "a:stream"),
        ] {
            assert!(new_paint(&c, p, name, file, &vars).is_err())
        }
        let dst = new_paint(&c, p, "Green", "new", &vars).unwrap();
        let t = read(&dst).unwrap();
        assert!(t.contains("vis_a\r\n2") && t.contains("vis_b\r\n5"));
        assert!(new_paint(&c, p, "New", "new", &vars).is_err());
        assert!(new_paint(&c, p, "Green", "other", &vars).is_err());
        assert_eq!(read(&src).unwrap(), old);
        fs::remove_file(dst).unwrap();
        fs::remove_file(src).unwrap();
        fs::remove_dir(dir).unwrap();
    }
}
