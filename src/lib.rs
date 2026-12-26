use serde::Serialize;
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, HashMap, HashSet},
    fs,
    path::{Path, PathBuf},
};
pub mod config;
pub mod cti;
pub mod dict;
pub mod o3d;
pub mod oft;
pub mod osc;
pub mod storage;
pub mod texture;
pub mod vehicle;
pub type Result<T> = std::result::Result<T, String>;
pub type Vars = BTreeMap<String, String>;
pub type Env = HashMap<String, f64>;
pub type Point = [f32; 3];
pub fn root() -> PathBuf {
    if let Some(p) = std::env::var_os("OMSI_ROOT") {
        return PathBuf::from(p);
    }
    if let Ok(txt) = fs::read_to_string(home().join("launcher.json"))
        && let Ok(v) = serde_json::from_str::<Value>(&txt)
        && let Some(r) = v["root"].as_str().map(str::trim).filter(|s| !s.is_empty())
    {
        let p = PathBuf::from(r);
        if p.is_dir() {
            return p;
        }
    }
    for cand in [
        r"C:\Program Files (x86)\Steam\steamapps\common\OMSI 2",
        r"D:\SteamLibrary\steamapps\common\OMSI 2",
        r"E:\SteamLibrary\steamapps\common\OMSI 2",
    ] {
        let p = PathBuf::from(cand);
        if p.is_dir() {
            return p;
        }
    }
    PathBuf::from(r"C:\Program Files (x86)\Steam\steamapps\common\OMSI 2")
}
pub fn home() -> PathBuf {
    PathBuf::from(std::env::var_os("USERPROFILE").unwrap_or_default()).join(".openomsi")
}
pub fn decode(b: &[u8]) -> String {
    if b.starts_with(&[255, 254]) || b.get(1) == Some(&0) {
        return encoding_rs::UTF_16LE.decode(b).0.into_owned();
    }
    std::str::from_utf8(b)
        .map(|s| s.trim_start_matches('\u{feff}').to_string())
        .unwrap_or_else(|_| encoding_rs::WINDOWS_1252.decode(b).0.into_owned())
}
fn read(p: &Path) -> Result<String> {
    fs::read(p)
        .map(|b| decode(&b))
        .map_err(|e| format!("{} · {e}", p.display()))
}
fn num(s: &str) -> f64 {
    s.trim()
        .replace(',', ".")
        .parse::<f64>()
        .ok()
        .filter(|x| x.is_finite())
        .unwrap_or_default()
}
fn at<'a>(v: &[&'a str], i: usize) -> &'a str {
    v.get(i).copied().unwrap_or_default().trim()
}
fn coord(a: &[&str], i: usize) -> Point {
    [
        num(at(a, i)) as f32,
        num(at(a, i + 2)) as f32,
        -num(at(a, i + 1)) as f32,
    ]
}
fn basename(s: &str) -> String {
    s.rsplit(['\\', '/'])
        .next()
        .unwrap_or_default()
        .to_lowercase()
}
fn has(s: &str, words: &str) -> bool {
    words.split('|').any(|w| s.contains(w))
}
fn files(p: &Path) -> Vec<PathBuf> {
    let mut v: Vec<_> = fs::read_dir(p)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .collect();
    v.sort();
    v
}
fn ext(p: &Path) -> String {
    p.extension()
        .unwrap_or_default()
        .to_string_lossy()
        .to_lowercase()
}
fn inside(root: &Path, p: &Path) -> Option<PathBuf> {
    let p = p.canonicalize().ok()?;
    p.starts_with(root.canonicalize().ok()?).then_some(p)
}
fn walk(p: &Path, depth: u8, f: &mut impl FnMut(PathBuf)) {
    for item in files(p) {
        if item.is_symlink() {
            continue;
        }
        if item.is_file() {
            f(item)
        } else if depth > 0 {
            walk(&item, depth - 1, f)
        }
    }
}
