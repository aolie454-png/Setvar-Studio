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
    trimmed
        .split('/')
        .next()
        .unwrap_or("")
        .trim()
        .to_string()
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
    let mut global = BTreeMap::new();
    for (k, l, d, c, s) in [
        ("vis_engine_type", "发动机型号", "选择车辆发动机型号与排放标准", Some("引擎"), None),
        ("vis_engine_hp_output", "发动机马力", "设置发动机额定功率（马力）", Some("引擎"), None),
        ("vis_voith_or_zf", "变速箱类型", "切换 Voith / ZF 等自动变速箱方案", Some("变速箱"), None),
        ("vis_doortype_1", "前门类型", "切换第 1 客门结构（内摆门/外摆门/塞拉门等）", Some("配件"), Some("外观")),
        ("vis_doortype_2", "中门类型", "切换第 2 客门结构与开关机构", Some("配件"), Some("外观")),
        ("vis_doortype_3", "后门类型", "切换第 3 客门结构与开关机构", Some("配件"), Some("外观")),
        ("vis_doortype_4", "尾门类型", "切换第 4 客门结构与开关机构", Some("配件"), Some("外观")),
        ("vis_klimaanlage", "空调系统", "切换车顶空调机组与车内风道样式", Some("配件"), Some("外观")),
        ("vis_ac_type", "车顶空调样式", "切换车顶空调外壳型号或无空调", Some("配件"), Some("外观")),
        ("klima_variante", "空调版本", "选择车顶空调外观样式", Some("配件"), Some("外观")),
        ("vis_spiegel", "外后视镜样式", "切换车外左右后视镜造型与喷漆", Some("配件"), Some("外观")),
        ("aussenspiegel", "外后视镜", "选择标准或折叠式外后视镜", Some("配件"), Some("外观")),
        ("vis_mirror_type", "外后视镜类型", "选择不同长度/款式的车外后视镜", Some("配件"), Some("外观")),
        ("vis_radkappe", "轮毂与轮罩", "切换车轮轮毂盖及轮辋样式", Some("配件"), Some("外观")),
        ("enjoliveurs", "轮毂盖", "开启或隐藏车轮轮毂盖", Some("配件"), Some("外观")),
        ("vis_dachluken", "车顶天窗", "切换车顶通风天窗数量与样式", Some("配件"), Some("外观")),
        ("vis_positionsleuchten", "示廓灯 / 边灯", "控制车身尾部或侧面示廓灯", Some("配件"), Some("外观")),
        ("vis_fog_lights", "前雾灯", "开启或关闭前保险杠雾灯", Some("配件"), Some("外观")),
        ("vis_lights_fog", "前雾灯", "开启或关闭前保险杠雾灯", Some("配件"), Some("外观")),
        ("vis_front_window_splitted", "前挡风玻璃样式", "切换整体式或分体式前挡风玻璃与雨刷", Some("配件"), Some("外观")),
        ("vis_reg_plate_size", "车牌样式", "切换前后车牌尺寸与格式", Some("配件"), Some("外观")),
        ("vis_matrix_type", "电显类型", "切换外部线路目的地显示屏类型", Some("配件"), Some("外观")),
        ("matrix_variante", "电显品牌样式", "切换 LAWO / Gorba / Aesys 等电显样式", Some("配件"), Some("外观")),
        ("tuer2_ist_sst", "中门开合方式", "切换内摆门 (IST) 与塞拉门 (SST)", Some("配件"), Some("外观")),
        ("tuer3_ist_sst", "后门开合方式", "切换内摆门 (IST) 与塞拉门 (SST)", Some("配件"), Some("外观")),
        ("front_stadt_ue", "前脸版本", "切换城市版与城郊版前脸及挡风造型", Some("配件"), Some("外观")),
        ("wagennummer_vis", "车身自编号", "切换车身外部自编号贴纸显示", Some("配件"), Some("外观")),
        ("vis_100kmh", "100 km/h 限速标", "车尾 100 公里限速标识牌", Some("配件"), Some("外观")),
        ("vis_piktogramm_kinderwagen", "婴儿车标识贴纸", "中门外侧无障碍/婴儿车图标贴纸", Some("配件"), Some("外观")),
        ("vis_anhaengerkupplung", "车尾拖车钩", "后保险杠拖车挂钩接口", Some("配件"), Some("外观")),
        ("vis_skikofferhalter", "车尾行李箱支架", "车尾外挂滑雪箱/行李箱支架", Some("配件"), Some("外观")),
        ("vis_tueren", "客门样式", "切换车门外饰与门扇类型", Some("配件"), Some("外观")),
        ("vis_sitze", "乘客座椅样式", "切换车内乘客座椅型号", Some("配件"), Some("内饰")),
        ("vis_seat_type", "乘客座椅型号", "切换车内乘客座椅与扶手布局", Some("配件"), Some("内饰")),
        ("vis_gardinen", "车窗窗帘", "开关车内乘客区窗帘", Some("配件"), Some("内饰")),
        ("vis_teppich", "车厢地毯", "开关过道与驾驶区地毯", Some("配件"), Some("内饰")),
        ("vis_gepaeckablagen", "车内行李架", "切换车厢上方行李架样式", Some("配件"), Some("内饰")),
        ("vis_fahrerkabine", "驾驶室隔断", "切换驾驶位防护隔断门样式", Some("配件"), Some("内饰")),
        ("vis_begleitersitz", "导游座 / 前门隔断", "切换前门右侧导游座或护栏形式", Some("配件"), Some("内饰")),
        ("vis_fahrgastpendel_off", "前门乘客摆门", "控制前门通道防误入单向摆杆", Some("配件"), Some("内饰")),
        ("vis_tacho", "仪表盘款式", "切换驾驶台速度表与仪表款式", Some("配件"), Some("内饰")),
        ("vis_schulbus", "校车折叠警示牌", "车内风挡处折叠式校车标志帘", Some("配件"), Some("内饰")),
        ("vis_cab_mirror", "车内后视镜", "切换驾驶室内观察镜大小", Some("配件"), Some("内饰")),
        ("vis_cab_type", "驾驶室门样式", "切换驾驶室门与收银台样式", Some("配件"), Some("内饰")),
        ("vis_roof_style", "车内顶棚灯光", "切换客舱顶部灯带样式", Some("配件"), Some("内饰")),
        ("neue_decke", "新版内饰顶棚", "切换车内顶棚与门灯装饰样式", Some("配件"), Some("内饰")),
        ("abbiegeassistent", "右转盲区提示灯", "A 柱内侧转弯盲区辅助警示器", Some("配件"), Some("内饰")),
        ("atron_afr4_normal_gross", "售票机屏幕规格", "切换 Atron AFR4 售票机标准/大屏版本", Some("配件"), Some("内饰")),
    ] {
        global.insert(k.into(), entry(l, d, c, s));
    }

    let mut cw = BTreeMap::new();
    for (k, l, d, c, s) in [
        ("engine_sv_req", "发动机配置", "选择 Crossway 发动机型号", Some("引擎"), None),
        ("gearbox_sv_req", "变速箱配置", "选择自动/手动变速箱型号", Some("变速箱"), None),
        ("gearbox_achse_req", "后桥速比", "调整主减速器/后桥速比", Some("变速箱"), None),
        ("sv_ac_service", "车顶空调机组", "控制车顶空调外壳与维护盖板", Some("配件"), Some("外观")),
        ("sv_front_lights_req", "前雾灯与大灯组", "控制前保险杠雾灯及前灯造型", Some("配件"), Some("外观")),
        ("sv_wheels", "轮毂与轮罩样式", "切换车轮轮毂及轮罩造型", Some("配件"), Some("外观")),
        ("sv_windows", "侧窗开启样式", "切换侧窗推拉/上悬通风窗数量", Some("配件"), Some("外观")),
        ("sv_mirrors_cover", "外后视镜外壳", "切换车外后视镜壳体与配色", Some("配件"), Some("外观")),
        ("sv_display_front", "前电显规格", "切换前额线路目的地显示屏尺寸", Some("配件"), Some("外观")),
        ("sv_display_front_extCover", "前电显外框饰板", "切换前风挡上方电显外部饰框", Some("配件"), Some("外观")),
        ("sv_display_front_intCover", "前电显内衬盖板", "切换驾驶室上方电显背面内饰盖板与限速标", Some("配件"), Some("内饰")),
        ("sv_display_side_L", "左侧电显", "开启或切换车身左侧路线显示屏", Some("配件"), Some("外观")),
        ("sv_display_side_R", "右侧电显", "开启或切换车身右侧上客侧显示屏", Some("配件"), Some("外观")),
        ("sv_display_back", "车尾电显", "开启或切换车尾线路号显示屏", Some("配件"), Some("外观")),
        ("sv_display_color", "电显发光颜色", "切换琥珀黄或白色 LED 电显", Some("配件"), Some("外观")),
        ("sv_display_i_front_req", "车内前部报站屏", "客舱前上方车内信息显示屏", Some("配件"), Some("内饰")),
        ("sv_display_i_middle_req", "车内中部报站屏", "客舱中部上方车内信息显示屏", Some("配件"), Some("内饰")),
        ("sv_door_lights_exterior", "车门外照明灯", "客门上方车外迎宾照明灯", Some("配件"), Some("外观")),
        ("sv_doors_cover", "车门外下护板", "切换客门外侧装饰盖板", Some("配件"), Some("外观")),
        ("sv_door_plastic_req", "车门内侧塑料护罩", "客门上方车内驱动机构塑料盖板", Some("配件"), Some("内饰")),
        ("sv_doors_toplights_c", "车门内迎宾灯", "客门内侧顶部上下客照明灯", Some("配件"), Some("内饰")),
        ("sv_side_lights_req", "车尾/侧示廓灯", "控制车身尾部边灯样式", Some("配件"), Some("外观")),
        ("sv_side_speaker", "车外报站喇叭", "右侧车身外置语音播报扬声器", Some("配件"), Some("外观")),
        ("sv_kamera", "倒车摄像头", "车尾顶部倒车影像摄像头", Some("配件"), Some("外观")),
        ("sv_logos_cway_req", "车身 Crossway 标志", "车侧及顶部 Crossway 字标", Some("配件"), Some("外观")),
        ("sv_logos_ivecorear_req", "车尾 IVECO 标志", "车尾中部 IVECO 徽标", Some("配件"), Some("外观")),
        ("sv_curtains_req", "车内窗帘", "开启或隐藏客舱车窗窗帘", Some("配件"), Some("内饰")),
        ("sv_carpets", "驾驶区地毯", "前门与驾驶室区域地毯", Some("配件"), Some("内饰")),
        ("sv_heater_callback", "车内暖风机", "客舱底部暖风散热器面板", Some("配件"), Some("内饰")),
        ("sv_usb_req", "乘客 USB 充电口", "客舱侧壁 USB 充电接口", Some("配件"), Some("内饰")),
        ("sv_radio", "车载收音机位置", "切换驾驶室收音机/主机安装位置", Some("配件"), Some("内饰")),
        ("sv_ads_driver_req", "驾驶室后广告框", "驾驶员背后隔板广告展示框", Some("配件"), Some("内饰")),
        ("sv_ads_frontDoor_req", "前门广告框", "前门内侧挡板广告展示框", Some("配件"), Some("内饰")),
        ("sv_bus_phase", "内饰年代配置", "切换不同批次的内饰风道与天窗面板", Some("配件"), Some("内饰")),
        ("sv_school_sign", "校车警示标志", "前后窗校车翻转标志牌", Some("配件"), Some("内饰")),
        ("sv_dash_additional_rollo", "驾驶室侧遮阳帘", "驾驶位左侧窗户遮阳帘", Some("配件"), Some("内饰")),
        ("sv_dash_alarm", "仪表台警报按键", "驾驶台紧急警报按钮样式", Some("配件"), Some("内饰")),
        ("sv_dash_brakevalve_sw", "驻车制动开关", "驾驶台手刹/停站制动开关", Some("配件"), Some("内饰")),
        ("sv_dash_contact_type", "点火钥匙开关样式", "驾驶台电源启动开关类型", Some("配件"), Some("内饰")),
        ("sv_dash_doors_sw_pos", "车门按键布局", "驾驶台客门控制按键位置", Some("配件"), Some("内饰")),
        ("sv_phasesys_dashassets", "仪表台指示灯样式", "切换不同批次的驾驶台按键与指示灯", Some("配件"), Some("内饰")),
    ] {
        cw.insert(k.into(), entry(l, d, c, s));
    }

    let mut vehicles = BTreeMap::new();
    vehicles.insert("CW_IVECOBUS_LOWENTRY_FAMILY".into(), cw);

    Dictionary {
        version: 1,
        description: "Setvar 变量名称、说明、分类与选项词典。global 为全部车辆通用；vehicles 可按车辆文件夹名（如 CW_IVECOBUS_LOWENTRY_FAMILY）或具体 .bus 路径单独覆盖。category 可填：引擎 / 变速箱 / 燃料 / 配件；side 可填：外观 / 内饰。".into(),
        global,
        vehicles,
    }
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
                    out.options.insert(num(ok).to_string(), ov.trim().to_string());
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

    pub fn upsert(
        &mut self,
        scope: &str,
        bus_file: &str,
        var_name: &str,
        entry: VarEntry,
    ) {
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
