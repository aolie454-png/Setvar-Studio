//! External single-file dictionary (`~/.openomsi/setvar-dictionary.json`) for managing
//! Setvar display names, descriptions, categories, exterior/interior placement, and option labels.
use super::*;
use crate::cti::Variable;
use serde::Deserialize;
use std::collections::BTreeMap;

#[derive(Default, Clone, Debug, Serialize, Deserialize)]
pub struct VarEntry {
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub label: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub description: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub category: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub side: Option<String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub options: BTreeMap<String, String>,
}

impl VarEntry {
    pub fn is_empty(&self) -> bool {
        self.label.trim().is_empty()
            && self.description.trim().is_empty()
            && self.category.is_none()
            && self.side.is_none()
            && self.options.is_empty()
    }
}

#[derive(Default, Clone, Debug, Serialize, Deserialize)]
pub struct Dictionary {
    #[serde(default = "default_version")]
    pub version: u32,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub description: String,
    #[serde(default)]
    pub global: BTreeMap<String, VarEntry>,
    #[serde(default)]
    pub vehicles: BTreeMap<String, BTreeMap<String, VarEntry>>,
}

fn default_version() -> u32 {
    1
}

pub fn dict_path() -> PathBuf {
    std::env::var_os("SETVAR_DICT_PATH")
        .map(PathBuf::from)
        .unwrap_or_else(|| home().join("setvar-dictionary.json"))
}

pub fn vehicle_pack(bus_file: &str) -> String {
    let norm = bus_file.replace('\\', "/");
    let trimmed = norm
        .strip_prefix("Vehicles/")
        .or_else(|| norm.strip_prefix("vehicles/"))
        .unwrap_or(&norm);
    trimmed.split('/').next().unwrap_or("").trim().to_string()
}

pub fn parse_category(s: &str) -> Option<u8> {
    match s.trim().to_lowercase().as_str() {
        "0" | "engine" | "引擎" | "发动机" => Some(0),
        "1" | "gearbox" | "transmission" | "gear" | "变速箱" => Some(1),
        "2" | "fuel" | "燃料" | "能源" => Some(2),
        "3" | "parts" | "part" | "accessory" | "accessories" | "配件" => Some(3),
        _ => None,
    }
}

pub fn category_name(cat: u8) -> &'static str {
    match cat {
        0 => "引擎",
        1 => "变速箱",
        2 => "燃料",
        _ => "配件",
    }
}

pub fn parse_side(s: &str) -> Option<bool> {
    match s.trim().to_lowercase().as_str() {
        "exterior" | "ext" | "outside" | "外观" | "车外" => Some(false),
        "interior" | "int" | "inside" | "内饰" | "车内" => Some(true),
        _ => None,
    }
}

pub fn side_name(inside: bool) -> &'static str {
    if inside { "内饰" } else { "外观" }
}

#[cfg(test)]
fn entry(label: &str, desc: &str, cat: Option<&str>, side: Option<&str>) -> VarEntry {
    VarEntry {
        label: label.into(),
        description: desc.into(),
        category: cat.map(Into::into),
        side: side.map(Into::into),
        options: BTreeMap::new(),
    }
}

/// Curated starter dictionary written on first run (never overwrites an existing file).
pub fn starter() -> Dictionary {
    serde_json::from_str(include_str!("../dictionaries/setvar-dictionary.json"))
        .expect("embedded dictionary")
}

pub fn ensure_file() -> PathBuf {
    let p = dict_path();
    if !p.exists() {
        if let Some(dir) = p.parent() {
            let _ = fs::create_dir_all(dir);
        }
        if let Ok(bytes) = serde_json::to_vec_pretty(&starter()) {
            let _ = fs::write(&p, bytes);
        }
    }
    p
}

pub fn load() -> Dictionary {
    let p = ensure_file();
    fs::read_to_string(&p)
        .ok()
        .and_then(|s| serde_json::from_str::<Dictionary>(&s).ok())
        .unwrap_or_else(starter)
}

pub fn save(dict: &Dictionary) -> Result<PathBuf> {
    let p = dict_path();
    if let Some(dir) = p.parent() {
        fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    }
    let bytes = serde_json::to_vec_pretty(dict).map_err(|e| e.to_string())?;
    let tmp = p.with_extension(format!("dict.{}.tmp", std::process::id()));
    fs::write(&tmp, bytes).map_err(|e| e.to_string())?;
    if let Err(e) = fs::rename(&tmp, &p) {
        let _ = fs::remove_file(&tmp);
        return Err(e.to_string());
    }
    Ok(p)
}

fn find_ci<'a>(map: &'a BTreeMap<String, VarEntry>, key: &str) -> Option<&'a VarEntry> {
    if let Some(v) = map.get(key) {
        return Some(v);
    }
    map.iter()
        .find(|(k, _)| k.eq_ignore_ascii_case(key))
        .map(|(_, v)| v)
}

fn find_vehicle_map<'a>(
    vehicles: &'a BTreeMap<String, BTreeMap<String, VarEntry>>,
    key: &str,
) -> Option<&'a BTreeMap<String, VarEntry>> {
    let target = key.replace('\\', "/").to_lowercase();
    vehicles
        .iter()
        .find(|(k, _)| k.replace('\\', "/").to_lowercase() == target)
        .map(|(_, m)| m)
}

impl Dictionary {
    pub fn lookup(&self, bus_file: &str, var_name: &str) -> Option<VarEntry> {
        let pack = vehicle_pack(bus_file);
        let layers = [
            find_ci(&self.global, var_name),
            if pack.is_empty() {
                None
            } else {
                find_vehicle_map(&self.vehicles, &pack).and_then(|m| find_ci(m, var_name))
            },
            find_vehicle_map(&self.vehicles, bus_file).and_then(|m| find_ci(m, var_name)),
        ];
        if layers.iter().all(Option::is_none) {
            return None;
        }
        let mut out = VarEntry::default();
        for layer in layers.into_iter().flatten() {
            if !layer.label.trim().is_empty() {
                out.label = layer.label.trim().to_string();
            }
            if !layer.description.trim().is_empty() {
                out.description = layer.description.trim().to_string();
            }
            if let Some(cat) = &layer.category
                && parse_category(cat).is_some()
            {
                out.category = Some(cat.trim().to_string());
            }
            if let Some(side) = &layer.side
                && parse_side(side).is_some()
            {
                out.side = Some(side.trim().to_string());
            }
            for (ok, ov) in &layer.options {
                if !ov.trim().is_empty() {
                    out.options
                        .insert(num(ok).to_string(), ov.trim().to_string());
                }
            }
        }
        (!out.is_empty()).then_some(out)
    }

    pub fn apply_to_var(&self, bus_file: &str, v: &mut Variable) {
        if let Some(e) = self.lookup(bus_file, &v.name) {
            if !e.label.is_empty() {
                v.label = e.label;
            }
            if !e.description.is_empty() {
                v.description = e.description;
            }
            if let Some(cat) = e.category.as_deref().and_then(parse_category) {
                v.category = cat;
            }
            if let Some(inside) = e.side.as_deref().and_then(parse_side) {
                v.side = Some(inside);
            }
            for (ok, ov) in e.options {
                v.options.insert(ok, ov);
            }
            v.custom = true;
        }
    }

    pub fn upsert(&mut self, scope: &str, bus_file: &str, var_name: &str, entry: VarEntry) {
        let map = match scope {
            "global" => &mut self.global,
            "bus" => {
                let key = bus_file.replace('\\', "/");
                let existing = self
                    .vehicles
                    .keys()
                    .find(|k| k.replace('\\', "/").eq_ignore_ascii_case(&key))
                    .cloned()
                    .unwrap_or(key);
                self.vehicles.entry(existing).or_default()
            }
            _ => {
                let pack = vehicle_pack(bus_file);
                let key = if pack.is_empty() {
                    bus_file.replace('\\', "/")
                } else {
                    pack
                };
                let existing = self
                    .vehicles
                    .keys()
                    .find(|k| k.eq_ignore_ascii_case(&key))
                    .cloned()
                    .unwrap_or(key);
                self.vehicles.entry(existing).or_default()
            }
        };
        let existing_var = map
            .keys()
            .find(|k| k.eq_ignore_ascii_case(var_name))
            .cloned()
            .unwrap_or_else(|| var_name.to_string());
        if entry.is_empty() {
            map.remove(&existing_var);
        } else {
            map.insert(existing_var, entry);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn layer_priority_and_category_override() {
        let mut d = starter();
        d.upsert(
            "pack",
            "Vehicles/TestPack/bus1.bus",
            "my_custom_var",
            entry("自定义名称", "修改某处零件", Some("燃料"), Some("内饰")),
        );
        let mut v = Variable {
            name: "my_custom_var".into(),
            category: 3,
            ..Default::default()
        };
        d.apply_to_var("Vehicles/TestPack/bus1.bus", &mut v);
        assert_eq!(v.label, "自定义名称");
        assert_eq!(v.description, "修改某处零件");
        assert_eq!(v.category, 2);
        assert_eq!(v.side, Some(true));
        assert!(v.custom);
    }
}
