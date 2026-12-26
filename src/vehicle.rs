use super::*;
use crate::{
    config::{self, Bus, Mesh, Part},
    cti::{Catalog, Paint, Variable},
    dict::{self, Dictionary},
    oft::Registry,
};
use image::RgbaImage;
use rayon::prelude::*;
use std::{
    sync::{Arc, Mutex, RwLock},
    time::Instant,
};
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Source {
    pub part: usize,
    pub name: String,
    pub trans: String,
    pub opaque: bool,
    pub script: Option<usize>,
    pub direct: bool,
}
#[derive(Default)]
struct Sources {
    ids: HashMap<Source, usize>,
    all: Vec<Source>,
}
impl Sources {
    fn add(&mut self, s: Source) -> Option<usize> {
        if s.name.is_empty() && s.script.is_none() {
            return None;
        }
        Some(*self.ids.entry(s.clone()).or_insert_with(|| {
            let i = self.all.len();
            self.all.push(s);
            i
        }))
    }
}
struct EvalState {
    envs: Vec<Env>,
    visible: Vec<bool>,
    signals: Vec<Env>,
    live_writes: HashSet<String>,
}
struct ProbeOut<'a> {
    var: &'a cti::Variable,
    active: bool,
    options: Vec<String>,
    toggled: Vec<usize>,
}
type VisSig = (Vec<(usize, bool)>, Vec<(usize, String, i64)>);

#[derive(Default)]
struct Screens {
    by_part: Vec<Vec<RgbaImage>>,
    fonts: Vec<String>,
    key: String,
}
pub struct Vehicle {
    pub bus: Bus,
    pub catalog: Catalog,
    pub meshes: Vec<Mesh>,
    pub parts: Vec<Part>,
    pub sources: Vec<Source>,
    pub bounds: [Point; 2],
    pub body_bounds: Vec<[Point; 2]>,
    pub meta: Value,
    pub blob: Mutex<Vec<u8>>,
    pub warnings: Vec<String>,
    pub mesh_ms: u128,
    pub dict: RwLock<Dictionary>,
    fonts: Mutex<Registry>,
    screens: Mutex<Arc<Screens>>,
    // Short-lived, independent destination display for option thumbnails.
    preview_screens: Mutex<Arc<Screens>>,
}
fn merge(b: &mut [Point; 2], src: [Point; 2]) {
    for k in 0..3 {
        b[0][k] = b[0][k].min(src[0][k]);
        b[1][k] = b[1][k].max(src[1][k]);
    }
}
fn empty() -> [Point; 2] {
    [[f32::MAX; 3], [f32::MIN; 3]]
}
fn center(b: [Point; 2]) -> Point {
    std::array::from_fn(|i| (b[0][i] + b[1][i]) / 2.)
}
fn weather(file: &str, tex: &str, scale: &str) -> bool {
    let s = format!("{} {tex} {scale}", file.to_lowercase());
    !has(
        &s,
        "fog_light|foglight|nebel|rain_sensor|rainsensor|snowchain",
    ) && (has(
        &s,
        "regen|rain|dreck|dirt|schmutz|grime|beschlag|frost|mist|window_fog|glass_fog|scheibe_fog|fenster_fog|snow|schnee|condens|wischwasser",
    ) || has(scale, "wet|fog|spray|dust|humid|wisch|splash|moisture|mud"))
}
fn classify(c: &mut Catalog, parts: &[Part], meshes: &[Mesh]) {
    let mut links: HashMap<String, Vec<usize>> = HashMap::new();
    for (i, m) in meshes.iter().enumerate() {
        if m.bounds[0][0] > m.bounds[1][0] {
            continue;
        }
        for cond in m.visible.iter().flatten() {
            let key = &cond.var;
            links.entry(key.clone()).or_default().push(i);
            if cti::candidate(key) || c.vars.contains_key(key) {
                let v = c.var(key);
                v.options.entry(cond.lo.to_string()).or_default();
                if let Some(hi) = cond.hi {
                    for n in (cond.lo as i32)..=(hi.min(cond.lo + 16.) as i32) {
                        v.options.entry(n.to_string()).or_default();
                    }
                }
            }
        }
        for h in m.hints.values() {
            for k in h
                .swaps
                .iter()
                .chain(h.lights.iter())
                .map(|t| &t.0)
                .chain([&h.scale, &h.change])
            {
                if !k.is_empty() {
                    links.entry(k.clone()).or_default().push(i);
                }
            }
        }
    }
    for (k, v) in &mut c.vars {
        v.category = cti::category(v);
        v.options.entry("0".into()).or_default();
        if v.options.len() == 1 {
            v.options.insert("1".into(), String::new());
        }
        if !v.from_paint && cti::onboard(k) && !k.starts_with("vis_") && !k.starts_with("setvar_") {
            continue;
        }
        if k == "matrix_variante"
            && parts
                .iter()
                .any(|p| p.program.has_macro("matrix_writeterminus_lawo"))
        {
            for (index, text) in ["LAWO", "Gorba", "Aesys"].iter().enumerate() {
                v.options.insert(index.to_string(), text.to_string());
            }
        }
        if k.contains("_ist_sst") {
            v.options.insert("0".into(), "内摆门 · IST".into());
            v.options.insert("1".into(), "塞拉门 · SST".into());
        }
        let mut keys = HashSet::from([k.clone()]);
        if let Some(tail) = k.strip_prefix("vis_") {
            for p in ["visvar_", "visvar2_", "visvarvis_"] {
                keys.insert(format!("{p}{tail}"));
            }
        }
        // Prefer conditions directly bound to this control. Transitive script
        // dependencies also include switches and lamps in unrelated locations.
        let direct: Vec<_> = keys
            .iter()
            .filter_map(|key| links.get(key))
            .flatten()
            .copied()
            .collect();
        for _ in 0..5 {
            let n = keys.len();
            for key in keys.clone() {
                for p in parts {
                    if let Some(ds) = p.program.deps.get(&key) {
                        keys.extend(
                            ds.iter()
                                .filter(|d| {
                                    d.starts_with("vis")
                                        || links.contains_key(*d)
                                        || d.starts_with("matrix")
                                })
                                .cloned(),
                        );
                    }
                }
            }
            if n == keys.len() || keys.len() > 80 {
                break;
            }
        }
        for name in &keys {
            if let Some(indices) = links.get(name) {
                v.targets.extend(indices)
            }
        }
        v.matrix = (has(k, "matrix|zielanzeige|destination_display")
            && (v.from_paint
                || !v.targets.is_empty()
                || parts.iter().any(|p| p.program.matrix.contains(k))))
            || parts
                .iter()
                .any(|p| p.program.matrix.contains(k) && !cti::onboard(k));
        if !direct.is_empty() && !k.contains("doortype_") {
            v.targets = direct;
        }
        if k.contains("doortype_") {
            v.targets
                .retain(|&i| has(&meshes[i].file.to_lowercase(), "door|tuer|tür"));
        }
        let directional = has(k, "pos_left|pos_right|pos_rear|pos_front");
        if v.matrix && (!directional || v.targets.is_empty()) {
            let mut idx: Vec<_> = meshes
                .iter()
                .enumerate()
                .filter(|(_, m)| m.display && m.part == 0 && m.bounds[0][0] <= m.bounds[1][0])
                .map(|(i, _)| i)
                .collect();
            idx.sort_by(|a, b| {
                center(meshes[*a].bounds)[2].total_cmp(&center(meshes[*b].bounds)[2])
            });
            if !idx.is_empty() {
                v.targets = idx;
            }
        }
        if !v.matrix || directional {
            v.targets.sort_unstable();
            v.targets.dedup();
        }
    }
}
impl Vehicle {
    pub fn load(root: &Path, file: &str) -> Result<Self> {
        let mut path = root.join(file);
        if !matches!(ext(&path).as_str(), "bus" | "ovh")
            || inside(&root.join("Vehicles"), &path).is_none()
        {
            return Err("车辆路径无效".into());
        }
        let mut catalog = Catalog::default();
        let mut parts = vec![];
        let mut meshes = vec![];
        let mut lights = vec![];
        let mut warnings = vec![];
        let mut offset = [0.; 3];
        let mut back = None::<Point>;
        let mut visited = HashSet::new();
        let main = Bus::parse(root, &path)?;
        for i in 0..4 {
            if !visited.insert(path.canonicalize().map_err(|e| e.to_string())?) {
                break;
            }
            let b = Bus::parse(root, &path)?;
            if i > 0 {
                let delta = if let (Some(b), Some(f)) = (back, b.front) {
                    std::array::from_fn(|k| b[k] - f[k])
                } else {
                    [0., 0., 9.]
                };
                for k in 0..3 {
                    offset[k] += delta[k]
                }
            }
            parts.push(config::load(
                root,
                &b,
                (i, offset),
                &mut catalog,
                &mut meshes,
                &mut lights,
                &mut warnings,
            )?);
            if b.trailer.is_empty() {
                break;
            }
            back = b.back;
            path = b.dir.join(&b.trailer);
            if inside(&root.join("Vehicles"), &path).is_none() {
                warnings.push(format!("未找到后车 {}", b.trailer));
                break;
            }
        }
        if meshes.is_empty() {
            return Err("此车没有可用的 O3D 网格".into());
        }
        if catalog.paints.is_empty() {
            catalog.paints.push(Paint {
                name: main.paint.clone(),
                ..Default::default()
            })
        }
        let start = Instant::now();
        let shapes: Vec<_> = meshes
            .par_iter()
            .map(|m| {
                fs::read(&m.path)
                    .map_err(|e| e.to_string())
                    .and_then(|bytes| o3d::parse(&bytes))
            })
            .collect();
        let mesh_ms = start.elapsed().as_millis();
        // Pre-compute raw & core body shell bounds per part (excluding protruding mirrors/antennas/AC pods)
        let mut part_raw = vec![empty(); parts.len()];
        for (m, res) in meshes.iter().zip(&shapes) {
            if let Ok(g) = res
                && g.bounds[0][0] <= g.bounds[1][0]
            {
                let mut b = g.bounds;
                for p in &mut b {
                    for (v, s) in p.iter_mut().zip(m.offset) {
                        *v += s;
                    }
                }
                merge(&mut part_raw[m.part], b);
            }
        }
        let mut body_bounds = vec![empty(); parts.len()];
        let mut body_ys: Vec<Vec<f32>> = vec![vec![]; parts.len()];
        for (m, res) in meshes.iter().zip(&shapes) {
            if let Ok(g) = res
                && g.bounds[0][0] <= g.bounds[1][0]
                && !has(
                    &m.file.to_lowercase(),
                    "mirror|spiegel|antenn|klima|aircon|ac_|cng|dachluk|roof_acc|radar|camera|kamera",
                )
            {
                let mut b = g.bounds;
                for p in &mut b {
                    for (v, s) in p.iter_mut().zip(m.offset) {
                        *v += s;
                    }
                }
                let rlen = (part_raw[m.part][1][2] - part_raw[m.part][0][2]).max(1.0);
                let zspan = b[1][2] - b[0][2];
                let xspan = b[1][0] - b[0][0];
                if zspan >= 0.40 * rlen && xspan >= 1.5 {
                    merge(&mut body_bounds[m.part], b);
                    let step = (g.vertices.len() / 256).max(1);
                    for v in g.vertices.iter().step_by(step) {
                        body_ys[m.part].push(v[1] + m.offset[1]);
                    }
                }
            }
        }
        for ((bb, raw), ys) in body_bounds
            .iter_mut()
            .zip(&part_raw)
            .zip(&mut body_ys)
        {
            if bb[0][0] > bb[1][0] {
                *bb = *raw;
            } else if ys.len() >= 32 {
                // Clamp roofline against thin embedded antennas sticking far above the roof
                ys.sort_by(f32::total_cmp);
                let p98 = ys[(ys.len() * 98) / 100];
                if bb[1][1] - p98 > 0.25 {
                    bb[1][1] = p98 + 0.08;
                }
            }
        }

        let mut bounds = empty();
        let mut sources = Sources::default();
        let mut data = Vec::<u8>::new();
        let mut headers = vec![];
        for (m, g) in meshes.iter_mut().zip(shapes) {
            let g = g.unwrap_or_else(|e| {
                warnings.push(format!("{} · {e}", m.file));
                Default::default()
            });
            let mut subs = vec![];
            m.bounds = empty();
            let [blo, bhi] = body_bounds[m.part];
            let mut mesh_area = 0.0f32;
            let mut ext_shell_area = 0.0f32;
            let mut int_face_area = 0.0f32;
            let vo = data.len();
            data.extend_from_slice(bytemuck::cast_slice(&g.vertices));
            let mut occ_counts: HashMap<String, usize> = HashMap::new();
            for (id, indices) in g.indices {
                let mat = g
                    .materials
                    .get(id as usize)
                    .cloned()
                    .unwrap_or_else(|| o3d::Material {
                        tex: String::new(),
                        diffuse: [1.; 4],
                    });
                let base = basename(&mat.tex);
                let occ = *occ_counts
                    .entry(base.clone())
                    .and_modify(|n| *n += 1)
                    .or_insert(0);
                let h = m.hints.get(&(base.clone(), occ)).cloned().unwrap_or_default();
                if weather(&m.file, &base, &h.scale) {
                    continue;
                }
                // Measure triangle surface area, exterior hull-skin contact & outward/inward facing
                for tri in indices.as_chunks::<3>().0 {
                    let v0 = g.vertices[tri[0] as usize];
                    let v1 = g.vertices[tri[1] as usize];
                    let v2 = g.vertices[tri[2] as usize];
                    let e1 = [v1[0] - v0[0], v1[1] - v0[1], v1[2] - v0[2]];
                    let e2 = [v2[0] - v0[0], v2[1] - v0[1], v2[2] - v0[2]];
                    let cr = [
                        e1[1] * e2[2] - e1[2] * e2[1],
                        e1[2] * e2[0] - e1[0] * e2[2],
                        e1[0] * e2[1] - e1[1] * e2[0],
                    ];
                    let len = (cr[0] * cr[0] + cr[1] * cr[1] + cr[2] * cr[2]).sqrt();
                    if len <= 1e-8 {
                        continue;
                    }
                    let a = 0.5 * len;
                    let n = [cr[0] / len, cr[1] / len, cr[2] / len];
                    let q = [
                        (v0[0] + v1[0] + v2[0]) / 3.0 + m.offset[0],
                        (v0[1] + v1[1] + v2[1]) / 3.0 + m.offset[1],
                        (v0[2] + v1[2] + v2[2]) / 3.0 + m.offset[2],
                    ];
                    mesh_area += a;
                    let outside = q[0] < blo[0] - 0.02
                        || q[0] > bhi[0] + 0.02
                        || q[1] > bhi[1] + 0.02
                        || q[2] < blo[2] - 0.02
                        || q[2] > bhi[2] + 0.02;
                    let skin_out = (q[0] <= blo[0] + 0.10 && n[0] < -0.25)
                        || (q[0] >= bhi[0] - 0.10 && n[0] > 0.25)
                        || (q[2] <= blo[2] + 0.26 && n[2] < -0.25)
                        || (q[2] >= bhi[2] - 0.26 && n[2] > 0.25)
                        || (q[1] >= bhi[1] - 0.16 && n[1] > 0.30)
                        || (q[1] <= blo[1] + 0.90
                            && ((q[0] <= blo[0] + 0.28 && n[0] < -0.20)
                                || (q[0] >= bhi[0] - 0.28 && n[0] > 0.20)));
                    let skin_in = (q[0] <= blo[0] + 0.16 && n[0] > 0.35)
                        || (q[0] >= bhi[0] - 0.16 && n[0] < -0.35)
                        || (q[2] <= blo[2] + 0.45 && n[2] > 0.35)
                        || (q[2] >= bhi[2] - 0.45 && n[2] < -0.35)
                        || (q[1] >= bhi[1] - 0.35 && n[1] < -0.35);
                    let deep_in = q[0] > blo[0] + 0.14
                        && q[0] < bhi[0] - 0.14
                        && q[1] > blo[1] + 0.35
                        && q[1] < bhi[1] - 0.16
                        && q[2] > blo[2] + 0.30
                        && q[2] < bhi[2] - 0.30;
                    if outside || skin_out {
                        ext_shell_area += a;
                    } else if skin_in || deep_in {
                        int_face_area += a;
                    }
                }
                let color = h.color.unwrap_or(mat.diffuse);
                let cut = h.alpha == 1 && !h.no_z && h.script.is_none();
                let blend = !cut
                    && (h.alpha == 2
                        || color[3] < 0.98
                        || h.no_z
                        || !h.trans.is_empty()
                        || h.script.is_some());
                let opaque = !blend && !cut && h.alpha == 0;
                let part = m.part;
                let trans_base = basename(&h.trans);
                let source = Source {
                    part,
                    name: mat.tex.clone(),
                    trans: h.trans,
                    opaque,
                    script: h.script,
                    direct: h.direct,
                };
                let tex = sources.add(source.clone());
                let ctc = parts.iter().any(|p| {
                    p.lookup.ctc.contains_key(&base)
                        || (!trans_base.is_empty() && p.lookup.ctc.contains_key(&trans_base))
                });
                let mut uv = [1e10f32, -1e10, 1e10, -1e10];
                if h.script.is_some() {
                    for &i in &indices {
                        let v = g.vertices[i as usize];
                        uv = [
                            uv[0].min(v[6]),
                            uv[1].max(v[6]),
                            uv[2].min(v[7]),
                            uv[3].max(v[7]),
                        ]
                    }
                    let name = format!("{} {base}", m.file.to_lowercase());
                    m.display |= !has(
                        &name,
                        "ibis|ticket|kasse|drucker|atron|almex|cockpit|display_innen|display_int|display_i_|disp_mid|innenanzeige|interior_display|bordrechner|heiz",
                    ) && (!h.direct
                        || has(&name, "matrix|ziel|led_|lawo|gorba|aesys"));
                }
                let lum: Vec<_> = h
                    .lights
                    .iter()
                    .map(|(k, n)| {
                        (
                            k,
                            sources.add(Source {
                                name: n.clone(),
                                opaque: true,
                                trans: String::new(),
                                script: None,
                                direct: false,
                                part,
                            }),
                        )
                    })
                    .collect();
                let swaps: Vec<_> = h
                    .swaps
                    .iter()
                    .map(|(k, n)| {
                        (
                            k,
                            sources.add(Source {
                                name: n.clone(),
                                ..source.clone()
                            }),
                        )
                    })
                    .collect();
                let start = data.len();
                data.extend_from_slice(bytemuck::cast_slice(&indices));
                subs.push(json!({"io":start,"n":indices.len(),"color":color,"tex":tex,"ctc":ctc,"blend":blend,"twoSided":h.two_sided,"cut":cut,"scale":h.scale,"lights":lum,"swaps":swaps,"script":h.script,"uv":uv}));
            }
            if !subs.is_empty() {
                m.bounds = g.bounds;
                m.area = mesh_area;
                m.ext_shell_area = ext_shell_area;
                m.int_face_area = int_face_area;
                for p in &mut m.bounds {
                    for (value, shift) in p.iter_mut().zip(m.offset) {
                        *value += shift
                    }
                }
                merge(&mut bounds, m.bounds)
            }
            headers.push(json!({"file":m.file,"vp":m.vp,"part":m.part,"offset":m.offset,"vo":vo,"vn":g.vertices.len(),"subs":subs,"id":m.ident,"parent":m.parent,"motion":m.motions,"pivot":g.pivot,"axis":g.axis,"mirrored":g.mirrored,"display":m.display}));
        }
        if bounds[0][0] > bounds[1][0] {
            return Err("没有成功读取网格，请检查车型资源".into());
        }
        classify(&mut catalog, &parts, &meshes);
        let loaded_dict = dict::load();
        let merged_vars: Vec<Variable> = catalog
            .vars
            .values()
            .map(|v| {
                let mut m = v.clone();
                loaded_dict.apply_to_var(&main.file, &mut m);
                m
            })
            .collect();
        let pack = dict::vehicle_pack(&main.file);
        let meta = json!({"meshes":headers,"bounds":bounds,"bodyBounds":body_bounds[0],"lights":lights,"bus":main,"paints":catalog.paints,"vars":merged_vars,"pack":pack,"dictPath":dict::dict_path(),"warnings":warnings,"meshMs":mesh_ms});
        let fonts = Mutex::new(Registry::new(root, &main.dir));
        Ok(Self {
            bus: main,
            catalog,
            meshes,
            parts,
            sources: sources.all,
            meta,
            bounds,
            body_bounds,
            blob: Mutex::new(data),
            warnings,
            mesh_ms,
            dict: RwLock::new(loaded_dict),
            fonts,
            screens: Mutex::default(),
            preview_screens: Mutex::default(),
        })
    }
    pub fn vars_list(&self) -> Vec<Variable> {
        let d = self.dict.read().unwrap();
        self.catalog
            .vars
            .values()
            .map(|v| {
                let mut m = v.clone();
                d.apply_to_var(&self.bus.file, &mut m);
                m
            })
            .collect()
    }
    pub fn reload_dict(&self) -> Vec<Variable> {
        *self.dict.write().unwrap() = dict::load();
        self.vars_list()
    }
    pub fn export_vars_to_dict(&self, base: &Env, light: u8) -> Result<(usize, PathBuf)> {
        let eval = self.evaluate(base, light);
        let active_opts = eval["options"].as_object();
        let anchors = eval["anchors"].as_object();
        let mut d = dict::load();
        let mut added = 0usize;
        for v in self.catalog.vars.values() {
            if !active_opts.is_some_and(|o| o.contains_key(&v.name)) {
                continue;
            }
            if d.lookup(&self.bus.file, &v.name).is_some() {
                continue;
            }
            let side = if v.category == 3 {
                anchors
                    .and_then(|a| a.get(&v.name))
                    .and_then(|a| a["inside"].as_bool())
                    .map(|ins| dict::side_name(ins).to_string())
            } else {
                None
            };
            let mut opts = BTreeMap::new();
            for (ok, ov) in &v.options {
                if !ov.is_empty() {
                    opts.insert(ok.clone(), ov.clone());
                }
            }
            d.upsert(
                "pack",
                &self.bus.file,
                &v.name,
                dict::VarEntry {
                    label: v.label.clone(),
                    description: String::new(),
                    category: Some(dict::category_name(v.category).to_string()),
                    side,
                    options: opts,
                },
            );
            added += 1;
        }
        let path = dict::save(&d)?;
        *self.dict.write().unwrap() = d;
        Ok((added, path))
    }
    pub fn paint(&self, name: &str) -> Result<&Paint> {
        self.catalog
            .paints
            .iter()
            .find(|p| p.name == name)
            .ok_or_else(|| "涂装不存在".into())
    }
    pub fn base(&self, paint: &Paint, vars: &Vars) -> Env {
        paint
            .defaults
            .iter()
            .chain(vars.iter())
            .map(|(k, v)| (k.to_lowercase(), num(v)))
            .collect()
    }
    pub fn screen(&self, base: &Env, line: &str, dest: &str) -> Vec<String> {
        self.draw_displays(base, line, dest, false)
    }
    pub fn draw_displays(&self, base: &Env, line: &str, dest: &str, preview: bool) -> Vec<String> {
        let mut lock = if preview {
            &self.preview_screens
        } else {
            &self.screens
        }
        .lock()
        .unwrap();
        let key = format!(
            "{line:?}{dest:?}{:?}",
            base.iter()
                .filter(|(k, _)| self.catalog.vars.get(*k).is_some_and(|v| v.matrix))
                .collect::<BTreeMap<_, _>>()
        );
        if lock.key != key {
            let mut s = Screens {
                key,
                ..Default::default()
            };
            let mut fonts = self.fonts.lock().unwrap();
            for p in &self.parts {
                let (canvases, used) = p.program.render(base, &mut fonts, &p.sizes, line, dest);
                s.by_part.push(canvases);
                s.fonts.extend(used);
            }
            *lock = Arc::new(s)
        }
        lock.fonts.clone()
    }
    pub fn screen_stats(&self) -> Vec<Vec<usize>> {
        self.screens
            .lock()
            .unwrap()
            .by_part
            .iter()
            .map(|a| {
                a.iter()
                    .map(|c| c.pixels().filter(|p| p[3] > 0).count())
                    .collect()
            })
            .collect()
    }
    pub fn resolve(&self, part: usize, name: &str, paint: &Paint) -> Option<PathBuf> {
        if name.is_empty() {
            return None;
        }
        self.parts[part]
            .lookup
            .resolve(name, Some(paint))
            .or_else(|| {
                self.parts
                    .iter()
                    .enumerate()
                    .filter(|(i, _)| *i != part)
                    .find_map(|(_, p)| p.lookup.resolve(name, Some(paint)))
            })
    }
    pub fn texture(&self, id: usize, paint_idx: usize) -> Option<Vec<u8>> {
        self.texture_for(id, paint_idx, false)
    }
    pub fn texture_for(&self, id: usize, paint_idx: usize, preview: bool) -> Option<Vec<u8>> {
        let s = self.sources.get(id)?;
        let paint = self.catalog.paints.get(paint_idx)?;
        let get = |name: &str| texture::load(&self.resolve(s.part, name, paint)?);
        let img = if let Some(i) = s.script {
            let scr = if preview {
                &self.preview_screens
            } else {
                &self.screens
            }
            .lock()
            .unwrap()
            .clone();
            let c = scr
                .by_part
                .get(s.part)?
                .get(i)
                .or_else(|| scr.by_part.first()?.get(i))?;
            texture::script(c, if s.direct { None } else { get(&s.name) }, s.direct)?
        } else {
            texture::material(get(&s.name)?, get(&s.trans), s.opaque)
        };
        texture::encode(&img)
    }
    fn eval_state(&self, base: &Env, light: u8) -> EvalState {
        let mut visible = Vec::with_capacity(self.meshes.len());
        let mut envs: Vec<Env> = Vec::with_capacity(self.parts.len());
        let mut live_writes = HashSet::new();
        for (i, p) in self.parts.iter().enumerate() {
            let mut state = base.clone();
            for k in [
                "lights_stand",
                "lights_beleuchtung_unterdeck",
                "lights_beleuchtung_oberdeck",
                "elec_busbar_main",
                "lights_abbl",
                "lights_fern",
            ] {
                state.insert(k.into(), lamp(k, light) as u8 as f64);
            }
            let mut env = if i == 0 { Env::new() } else { envs[0].clone() };
            let (out_env, _reads, writes) = p.program.eval_tracked(&state);
            env.extend(out_env);
            live_writes.extend(writes);
            envs.push(env);
        }
        let mut signals = vec![Env::new(); self.parts.len()];
        for m in &self.meshes {
            let env = &envs[m.part];
            visible.push(m.shown(env));
            for h in m.hints.values() {
                for k in h
                    .lights
                    .iter()
                    .chain(&h.swaps)
                    .map(|a| &a.0)
                    .chain([&h.scale])
                {
                    if !k.is_empty()
                        && let Some(n) = env.get(k)
                    {
                        signals[m.part].insert(k.clone(), *n);
                    }
                }
            }
        }
        EvalState {
            envs,
            visible,
            signals,
            live_writes,
        }
    }

    pub fn evaluate_quick(&self, base: &Env, light: u8) -> Value {
        let st = self.eval_state(base, light);
        json!({"visible":st.visible,"signals":st.signals})
    }

    pub fn evaluate(&self, base: &Env, light: u8) -> Value {
        let EvalState {
            envs,
            visible,
            signals,
            live_writes,
        } = self.eval_state(base, light);

        // Pre-index which variables actually trigger scripts or material signals so pure [visible]
        // accessories can be probed in microseconds without re-running .osc programs.
        let mut signal_keys: HashSet<&str> = HashSet::new();
        for m in &self.meshes {
            for h in m.hints.values() {
                for k in h
                    .lights
                    .iter()
                    .chain(&h.swaps)
                    .map(|a| a.0.as_str())
                    .chain([h.scale.as_str()])
                {
                    if !k.is_empty() {
                        signal_keys.insert(k);
                    }
                }
            }
        }

        let dict_snap = self.dict.read().unwrap().clone();
        // Probe every variable in parallel to determine:
        // 1) Whether it is active in the CURRENT Setvar combination (hides no-op/empty vars,
        //    script-computed internal vis_* outputs, and parent-gated child Setvars)
        // 2) Which option values actually produce distinct, non-empty visual/script states
        // 3) The exact mesh indices toggled by this variable in the current configuration
        let probe_results: Vec<ProbeOut<'_>> = self
            .catalog
            .vars
            .par_iter()
            .map(|(key, v)| {
                let eff_cat = dict_snap
                    .lookup(&self.bus.file, &v.name)
                    .and_then(|e| e.category.as_deref().and_then(dict::parse_category))
                    .unwrap_or(v.category);
                // Skip non-paint internal ticket-machine / IBIS runtime UI state variables (e.g. AFR4_BT_*)
                if !v.from_paint
                    && cti::onboard(key)
                    && !key.starts_with("vis_")
                    && !key.starts_with("setvar_")
                {
                    return ProbeOut {
                        var: v,
                        active: false,
                        options: vec![],
                        toggled: vec![],
                    };
                }
                // Hide script-computed internal outputs (written every frame via (S.L.<k>) and
                // never present in any .cti repaint, e.g. O550 vis_eluke_vorne / vis_felge).
                if !v.from_paint && live_writes.contains(key) {
                    return ProbeOut {
                        var: v,
                        active: false,
                        options: vec![],
                        toggled: vec![],
                    };
                }

                let mut opts: Vec<String> = v.options.keys().cloned().collect();
                opts.sort_by(|a, b| num(a).total_cmp(&num(b)));
                let cur_val = *base.get(key).unwrap_or(&0.);
                if !opts.iter().any(|o| (num(o) - cur_val).abs() < 1e-4) {
                    opts.push(cur_val.to_string());
                    opts.sort_by(|a, b| num(a).total_cmp(&num(b)));
                }

                let matrix_active =
                    v.matrix && self.parts.iter().any(|p| p.program.matrix.contains(key));
                let is_script_driver = self
                    .parts
                    .iter()
                    .any(|p| p.program.deps.contains_key(key) || p.program.gates.values().any(|g| g.contains(key)));
                let is_signal_key = signal_keys.contains(key.as_str());

                // Collect candidate states for each option
                let mut vis_groups: Vec<(VisSig, Vec<String>)> = vec![];
                let mut env_sigs: HashSet<Vec<(String, i64)>> = HashSet::new();
                let mut toggled_set: HashSet<usize> = HashSet::new();
                let is_doortype = key.contains("doortype_")
                    && v.targets.iter().any(|&i| !self.meshes[i].motions.is_empty());

                for opt in &opts {
                    let val = num(opt);
                    let mut vis_diff: Vec<(usize, bool)> = vec![];
                    let mut sig_diff: Vec<(usize, String, i64)> = vec![];
                    let mut door_has_motion = !is_doortype;

                    if !is_script_driver && eff_cat == 3 && !is_signal_key {
                        // Ultra-fast path: evaluate only target meshes with key=val
                        for &mi in &v.targets {
                            let m = &self.meshes[mi];
                            let env = &envs[m.part];
                            let shown = m.visible.is_empty()
                                || m.visible.iter().any(|g| {
                                    g.iter().all(|c| {
                                        let cv = if c.var == *key {
                                            val
                                        } else {
                                            *env.get(&c.var).unwrap_or(&0.)
                                        };
                                        c.neg
                                            != c.hi
                                                .map_or((cv - c.lo).abs() < 0.5, |hi| {
                                                    cv >= c.lo && cv <= hi
                                                })
                                    })
                                });
                            if shown != visible[mi] {
                                vis_diff.push((mi, shown));
                                toggled_set.insert(mi);
                            }
                            if is_doortype && shown && !m.motions.is_empty() {
                                door_has_motion = true;
                            }
                        }
                    } else {
                        let mut pbase = base.clone();
                        pbase.insert(key.clone(), val);
                        let pst = self.eval_state(&pbase, light);
                        for (mi, (&bv, &pv)) in visible.iter().zip(&pst.visible).enumerate() {
                            if bv != pv {
                                vis_diff.push((mi, pv));
                                toggled_set.insert(mi);
                            }
                        }
                        if is_doortype {
                            door_has_motion = v
                                .targets
                                .iter()
                                .any(|&mi| pst.visible[mi] && !self.meshes[mi].motions.is_empty());
                        }
                        for (pi, (bs, ps)) in signals.iter().zip(&pst.signals).enumerate() {
                            for (sk, &sv) in ps {
                                if bs.get(sk).is_none_or(|&bv| (bv - sv).abs() > 1e-3) {
                                    sig_diff.push((pi, sk.clone(), (sv * 100.).round() as i64));
                                }
                            }
                        }
                        sig_diff.sort();
                        if eff_cat < 3 {
                            let mut ediff: Vec<(String, i64)> = vec![];
                            for (be, pe) in envs.iter().zip(&pst.envs) {
                                for (ek, &ev) in pe {
                                    if ek == key {
                                        continue;
                                    }
                                    if be.get(ek).is_none_or(|&bv| (bv - ev).abs() > 1e-4) {
                                        ediff.push((ek.clone(), (ev * 1000.).round() as i64));
                                    }
                                }
                            }
                            ediff.sort();
                            env_sigs.insert(ediff);
                        }
                    }

                    // Drop missing door-type options that leave an empty hole (unless currently active)
                    if is_doortype && !door_has_motion && (val - cur_val).abs() > 1e-4 {
                        continue;
                    }

                    let sig = (vis_diff, sig_diff);
                    if let Some(g) = vis_groups.iter_mut().find(|(s, _)| *s == sig) {
                        g.1.push(opt.clone());
                    } else {
                        vis_groups.push((sig, vec![opt.clone()]));
                    }
                }

                let has_visual_effect = vis_groups.len() >= 2;
                let has_env_effect = env_sigs.len() >= 2;
                let mut toggled: Vec<usize> = toggled_set.into_iter().collect();
                toggled.sort_unstable();

                if eff_cat == 3 {
                    if matrix_active {
                        return ProbeOut {
                            var: v,
                            active: true,
                            options: opts,
                            toggled,
                        };
                    }
                    if !has_visual_effect {
                        return ProbeOut {
                            var: v,
                            active: false,
                            options: vec![],
                            toggled: vec![],
                        };
                    }
                    // Pick one canonical option per distinct visual state so duplicate/empty ghost options vanish
                    let mut eff: Vec<String> = vis_groups
                        .into_iter()
                        .map(|(_, mut members)| {
                            members.sort_by(|a, b| {
                                let score = |o: &String| -> (u8, u8, f64) {
                                    let is_cur = if (num(o) - cur_val).abs() < 1e-4 { 0 } else { 1 };
                                    let has_lbl = if v.options.get(o).is_some_and(|l| !l.is_empty()) {
                                        0
                                    } else {
                                        1
                                    };
                                    (is_cur, has_lbl, num(o))
                                };
                                score(a).0.cmp(&score(b).0)
                                    .then_with(|| score(a).1.cmp(&score(b).1))
                                    .then_with(|| score(a).2.total_cmp(&score(b).2))
                            });
                            members.into_iter().next().unwrap()
                        })
                        .collect();
                    eff.sort_by(|a, b| num(a).total_cmp(&num(b)));
                    let ok = eff.len() >= 2;
                    return ProbeOut {
                        var: v,
                        active: ok,
                        options: eff,
                        toggled,
                    };
                }

                // Engine (0) / Transmission (1) / Fuel (2):
                // Active if changing it actually changes any 3D mesh, material signal, or derived script var.
                // Note: OMSI RPN `A B &&` always reads B even when A is false, so if a script-driver
                // variable (has `deps`, e.g. vis_automatic_123 -> vis_gangwahl_123) produces ZERO
                // visual or env diff in the current config, hide it! Pure sound/trigger-only .cti vars
                // (not gated by another Setvar/const and not a silent no-op driver) remain visible.
                let active = if has_visual_effect || has_env_effect {
                    true
                } else {
                    let has_deps = self.parts.iter().any(|p| p.program.deps.contains_key(key));
                    let gated = self.parts.iter().any(|p| {
                        p.program.gates.get(key).is_some_and(|gs| {
                            gs.iter().any(|g| {
                                self.catalog.vars.contains_key(g)
                                    || p.program.constants.contains_key(g)
                            })
                        })
                    });
                    !has_deps && !gated && v.from_paint
                };
                ProbeOut {
                    var: v,
                    active,
                    options: if active { opts } else { vec![] },
                    toggled,
                }
            })
            .collect();

        let mut active_options: HashMap<&String, Vec<String>> = HashMap::new();
        let mut anchors = HashMap::new();
        for ProbeOut {
            var: v,
            active: is_active,
            options: eff_opts,
            toggled,
        } in probe_results
        {
            if is_active {
                active_options.insert(&v.name, eff_opts);
            }
            if v.targets.is_empty() && toggled.is_empty() {
                continue;
            }
            // Prefer meshes that actually toggle in the current config for ultra-accurate 3D pin & focus placement!
            let base_pool: Vec<usize> = if !toggled.is_empty() {
                if v.name.to_lowercase().contains("doortype_") {
                    let doors: Vec<usize> = toggled
                        .iter()
                        .copied()
                        .filter(|&i| has(&self.meshes[i].file.to_lowercase(), "door|tuer|tür"))
                        .collect();
                    if !doors.is_empty() { doors } else { toggled }
                } else {
                    toggled
                }
            } else {
                v.targets.clone()
            };

            // Compute interior vs exterior over ALL affected meshes (`classify_pool`) so the
            // classification never flips back and forth when toggling a Setvar between 0 and 1.
            let classify_pool: Vec<usize> = base_pool
                .iter()
                .copied()
                .filter(|&i| self.meshes[i].bounds[0][0] <= self.meshes[i].bounds[1][0])
                .collect();

            let mut ids: Vec<_> = base_pool.iter().copied().filter(|&i| visible[i]).collect();
            if ids.is_empty() {
                ids = base_pool;
            }
            if v.matrix
                && !has(
                    &v.name.to_lowercase(),
                    "pos_left|pos_right|pos_rear|pos_front",
                )
            {
                let disp: Vec<usize> = ids
                    .iter()
                    .copied()
                    .filter(|&i| self.meshes[i].display)
                    .collect();
                if !disp.is_empty() {
                    ids = disp;
                }
                ids.truncate(1);
            }
            // Filter out empty-bounds meshes
            ids.retain(|&i| self.meshes[i].bounds[0][0] <= self.meshes[i].bounds[1][0]);
            if ids.is_empty() {
                continue;
            }
            let mut bb = empty();
            for &i in &ids {
                merge(&mut bb, self.meshes[i].bounds);
            }
            let p = center(bb);
            let side_override = dict_snap
                .lookup(&self.bus.file, &v.name)
                .and_then(|e| e.side.as_deref().and_then(dict::parse_side));
            let inner = side_override.unwrap_or_else(|| {
                self.classify_inside(v, if classify_pool.is_empty() { &ids } else { &classify_pool })
            });
            anchors.insert(&v.name, json!({"p":p,"box":bb,"inside":inner,"ids":ids,"active":is_active}));
        }
        json!({"visible":visible,"signals":signals,"anchors":anchors,"options":active_options})
    }

    fn classify_inside(&self, v: &cti::Variable, pool: &[usize]) -> bool {
        let name = v.name.to_lowercase();
        let has_display = pool.iter().any(|&i| self.meshes[i].display);

        // Layer 1: Unambiguous OMSI semantic guarantees
        if v.matrix
            || has_display
            || has(
                &name,
                "exterior|_ext$|_ext_|extcover|ext_cover|aussen|doortype|door_type|_ist_sst|sst_ist|wheel_cap|wheel_rim|sv_wheels|radkappe|felge|bumper|license_plate|reg_plate|disable_plate|aussenspiegel|spiegel_aussen|klima_variante|klimaanlage|ac_type|ac_service|hoerner|wagennummer|wagen nummer|ext_lamp|dachluk|positionsleucht|schriftzug|stern_heck|stern_front|anhaenger|skikoffer|100kmh|vis_tueren|fog_light|lights_fog|front_lights|side_lights|lights_front|lights_back|mirrors_cover|mirror_type|logos_|logo_front|logo_rear|sv_windows|klappfenster|front_window_split|side_speaker",
            )
        {
            return false;
        }
        if has(
            &name,
            "interior|_int$|_int_|intcover|int_cover|innen|dashboard|dash_|cockpit|cab_mirror|dash_mirror|fahrerspiegel|innenspiegel|cab_type|cab_rollo|wheelchair_pillow|_decke|_seat|sitze|seat_type|seatcover|begleitersitz|gardine|curtain|teppich|carpet|gepaeckablage|fahrerkabine|tacho|pendel|rollo|steering_wheel|hvac_panel|haltestange|railings|display_i_|sv_radio|sv_usb|sv_heater|sv_ads_|door_plastic|doors_toplights|vdo_conf|autokneel|cg_type|twilight_sensor|abbiegeassistent|atron|almex|ibis|kasse|drucker|ticket|kc640|clock|uhr",
        ) {
            return true;
        }

        // Layer 2: Area-weighted, language-independent multi-signal score across all affected meshes
        let mut score = 0.0f32;
        for &i in pool {
            let m = &self.meshes[i];
            let w = m.area.sqrt().clamp(0.18, 3.0);
            let mut ms = 0.0f32;

            // 2a. 3D hull-skin contact & outward/inward triangle face normals
            if m.area > 1e-6 {
                let ext_f = m.ext_shell_area / m.area;
                let int_f = m.int_face_area / m.area;
                if ext_f >= 0.45 && ext_f >= int_f * 0.85 {
                    ms -= 3.5;
                } else if ext_f >= 0.25 && ext_f >= int_f * 0.65 {
                    ms -= 1.8;
                } else if int_f >= 0.45 && ext_f < 0.20 {
                    ms += 3.5;
                } else if ext_f < 0.08 {
                    ms += 1.8;
                }
            }

            // 2b. OMSI [viewpoint] tag (1 = exterior only, 2 = interior only, 3 = interior + close detail)
            match m.vp {
                1 => ms -= 4.0,
                2 => ms += 4.0,
                3 => ms += 2.0,
                _ => {}
            }

            // 2c. OMSI [illumination_interior] tag (-1,-1,-1,-1 = exterior; >=0 = interior cabin light)
            if let Some(ext_il) = m.ext_illum {
                let self_lit_inside =
                    m.area > 1e-6 && (m.ext_shell_area / m.area) < 0.10 && (m.int_face_area / m.area) > 0.40;
                if ext_il && !self_lit_inside {
                    ms -= 2.5;
                } else if !ext_il {
                    ms += 2.5;
                }
            }

            // 2d. Mesh file path hints (avoiding ambiguous substrings like dash_mirror / Fahrertuer / doorslight)
            let s = m.file.to_lowercase();
            let int_path = has(
                &s,
                "/int/|\\int\\|_int.|_int_|interier|innen|cockpit|chocpit|palubka|kabina|cab/|fahrer|seat|sitz|ibis|ticket|salon|dashboard|dash13|rail|kasse|gardine|teppich|ablage|rollo|roleta|lenkrad|tacho|strop|zahltisch|button|tlacitka|kontrolky|panel_|dash_mirror|cab_mirror|fahrerspiegel|innenspiegel|doorslight",
            );
            let ext_path = !int_path
                && (has(
                    &s,
                    "/ext/|\\ext\\|_ext.|_ext_|exterier|aussen|wagenkasten|stossstange|radkappe|felge|enjo_|/kola/|wiper|regplate|registration_plate|plakette|piktogramm|scheinwerfer|aussenlamp|mirror|spiegel|bumper|dachluk|klima|cng|badge|logo|lights_front|lights_back|lightsfront",
                ));
            if ext_path {
                ms -= 2.0;
            } else if int_path {
                ms += 2.0;
            }

            score += ms * w;
        }

        // 2e. CTI section header tie-breaker
        let sec = v.section.to_lowercase();
        if has(&sec, "exterior|exterier|aussen") {
            score -= 1.5;
        } else if has(&sec, "interior|interier|innen|dashboard|cabin|cockpit") {
            score += 1.5;
        }

        score > 0.0
    }
}
fn lamp(name: &str, mode: u8) -> bool {
    if name == "lights_fern" {
        false
    } else if has(name, "abbl|lowbeam") {
        mode >= 2
    } else {
        mode >= 1
    }
}
