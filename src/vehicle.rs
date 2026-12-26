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
    pub text_decal: bool,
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
    live_reads: HashSet<String>,
}
struct DeltaSpot {
    p: Point,
    r#box: [Point; 2],
    normal: Point,
    area: f32,
    ids: Vec<usize>,
}
struct ProbeOut<'a> {
    var: &'a cti::Variable,
    active: bool,
    options: Vec<String>,
    toggled: Vec<usize>,
    inside: Option<bool>,
    spots: Vec<DeltaSpot>,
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
    matrix_cache: Mutex<HashMap<String, (u64, HashSet<String>)>>,
}
fn fnv_feed(mut h: u64, bytes: &[u8]) -> u64 {
    for &b in bytes {
        h ^= b as u64;
        h = h.wrapping_mul(0x00000100000001B3);
    }
    h
}
fn mat_sig(base: &str, trans: &str, color: [f32; 4], blend: bool, cut: bool, script: bool) -> u64 {
    let mut h = 0xcbf29ce484222325u64;
    h = fnv_feed(h, base.as_bytes());
    h = fnv_feed(h, b"|");
    h = fnv_feed(h, trans.as_bytes());
    let q = [
        (color[0].clamp(0., 1.) * 31.).round() as u8,
        (color[1].clamp(0., 1.) * 31.).round() as u8,
        (color[2].clamp(0., 1.) * 31.).round() as u8,
        (color[3].clamp(0., 1.) * 31.).round() as u8,
        (blend as u8) | ((cut as u8) << 1) | ((script as u8) << 2),
    ];
    fnv_feed(h, &q)
}
fn stage_signal_on(k: &str, light: u8, val: Option<f64>) -> bool {
    if has(
        k,
        "fern|brake|brem|blinker|rueckfahr|reverse|warn|nebel|fog",
    ) {
        return false;
    }
    if has(k, "abbl|fahrlicht|headlight|lowbeam") {
        return light == 2;
    }
    if k.is_empty()
        || has(
            k,
            "stand|beleuchtung|innenlicht|elec_busbar|licht_an|marker|parking|begrenz|light_main|schluss|tail|tagfahr",
        )
    {
        return light > 0;
    }
    val.unwrap_or(0.0) > 0.0
}
fn mesh_renderable(m: &Mesh, signals: &[Env]) -> bool {
    if m.area <= 1e-6 {
        return false;
    }
    if m.has_opaque_sub {
        return true;
    }
    m.sub_scales
        .iter()
        .any(|sc| signals[m.part].get(sc).copied().unwrap_or(1.0) > 0.005)
}
fn tri_visible(m: &Mesh, t: &config::CompactTri, signals: &[Env]) -> bool {
    t.script || t.scale.is_empty() || signals[m.part].get(&t.scale).copied().unwrap_or(1.0) > 0.005
}
fn tri_exact_hash(center: Point, normal: Point, area: f32, mat_hash: u64) -> u64 {
    let mut h = mat_hash;
    let q = [
        (center[0] * 100.).round() as i32,
        (center[1] * 100.).round() as i32,
        (center[2] * 100.).round() as i32,
        (normal[0] * 20.).round() as i32,
        (normal[1] * 20.).round() as i32,
        (normal[2] * 20.).round() as i32,
        (area * 500.).round() as i32,
    ];
    for v in q {
        h = fnv_feed(h, &v.to_le_bytes());
    }
    h
}
fn is_int_mesh_path(file: &str) -> bool {
    let s = file.to_lowercase();
    has(
        &s,
        "/int/|\\int\\|_int.|_int_|interier|innen|cockpit|chocpit|palubka|kabina|cab/|fahrer|seat|sitz|ibis|ticket|salon|dashboard|dash13|rail|kasse|gardine|teppich|ablage|rollo|roleta|lenkrad|tacho|strop|zahltisch|button|tlacitka|kontrolky|panel_|dash_mirror|cab_mirror|fahrerspiegel|innenspiegel|doorslight",
    )
}
// Symmetric geometric + material triangle difference between `off_ids` and `on_ids`.
// Identical copy-pasted geometry (e.g. unchanged lower headlights in Stadt vs UE front
// meshes, or unchanged roof sheet around an AC cutout) cancels out 1-to-1.
fn diff_tris<'a>(
    meshes: &'a [Mesh],
    off_ids: &[usize],
    sig_off: &[Env],
    on_ids: &[usize],
    sig_on: &[Env],
) -> Vec<(usize, &'a config::CompactTri)> {
    let mut off_tris: Vec<(usize, &'a config::CompactTri)> = vec![];
    for &mi in off_ids {
        let m = &meshes[mi];
        for t in &m.tris {
            if tri_visible(m, t, sig_off) {
                off_tris.push((mi, t));
            }
        }
    }
    let mut on_tris: Vec<(usize, &'a config::CompactTri)> = vec![];
    for &mi in on_ids {
        let m = &meshes[mi];
        for t in &m.tris {
            if tri_visible(m, t, sig_on) {
                on_tris.push((mi, t));
            }
        }
    }
    if off_tris.is_empty() {
        return on_tris;
    }
    if on_tris.is_empty() {
        return off_tris;
    }
    // Fast O(1) exact-quantized cancellation pass eliminates 98%+ of copy-pasted triangles immediately
    let mut on_counts: HashMap<u64, Vec<usize>> = HashMap::with_capacity(on_tris.len());
    for (idx, (_, t)) in on_tris.iter().enumerate() {
        on_counts.entry(t.exact_hash).or_default().push(idx);
    }
    let mut on_matched = vec![false; on_tris.len()];
    let mut rem_off: Vec<(usize, &'a config::CompactTri)> = vec![];
    for &(mi, t1) in &off_tris {
        if let Some(list) = on_counts.get_mut(&t1.exact_hash)
            && let Some(j) = list.pop()
        {
            on_matched[j] = true;
            continue;
        }
        rem_off.push((mi, t1));
    }
    let mut rem_on: Vec<(usize, &'a config::CompactTri)> = vec![];
    for (j, item) in on_tris.into_iter().enumerate() {
        if !on_matched[j] {
            rem_on.push(item);
        }
    }
    if rem_off.is_empty() {
        return rem_on;
    }
    if rem_on.is_empty() {
        return rem_off;
    }
    // Fuzzy 27-neighbor spatial cancellation on remaining boundary/jitter triangles (capped for speed)
    if rem_off.len().min(rem_on.len()) > 4000 {
        rem_off.extend(rem_on);
        return rem_off;
    }
    const CELL: f32 = 0.025;
    let key_of = |p: Point| -> (i32, i32, i32) {
        (
            (p[0] / CELL).floor() as i32,
            (p[1] / CELL).floor() as i32,
            (p[2] / CELL).floor() as i32,
        )
    };
    let mut grid: HashMap<(i32, i32, i32), Vec<usize>> = HashMap::with_capacity(rem_on.len());
    for (idx, (_, t)) in rem_on.iter().enumerate() {
        grid.entry(key_of(t.center)).or_default().push(idx);
    }
    let mut rem_on_matched = vec![false; rem_on.len()];
    let mut out: Vec<(usize, &'a config::CompactTri)> = vec![];
    for &(mi, t1) in &rem_off {
        let (cx, cy, cz) = key_of(t1.center);
        let mut found = None;
        'search: for dx in -1..=1 {
            for dy in -1..=1 {
                for dz in -1..=1 {
                    let Some(bucket) = grid.get(&(cx + dx, cy + dy, cz + dz)) else {
                        continue;
                    };
                    for &j in bucket.iter().take(24) {
                        if rem_on_matched[j] {
                            continue;
                        }
                        let t2 = rem_on[j].1;
                        if t1.mat_hash != t2.mat_hash {
                            continue;
                        }
                        let d0 = t1.center[0] - t2.center[0];
                        let d1 = t1.center[1] - t2.center[1];
                        let d2 = t1.center[2] - t2.center[2];
                        if d0 * d0 + d1 * d1 + d2 * d2 > 0.015 * 0.015 {
                            continue;
                        }
                        let dot = t1.normal[0] * t2.normal[0]
                            + t1.normal[1] * t2.normal[1]
                            + t1.normal[2] * t2.normal[2];
                        if dot < 0.94 {
                            continue;
                        }
                        if (t1.area - t2.area).abs() > t1.area.max(t2.area) * 0.18 + 1e-5 {
                            continue;
                        }
                        found = Some(j);
                        break 'search;
                    }
                }
            }
        }
        if let Some(j) = found {
            rem_on_matched[j] = true;
        } else {
            out.push((mi, t1));
        }
    }
    for (j, item) in rem_on.into_iter().enumerate() {
        if !rem_on_matched[j] {
            out.push(item);
        }
    }
    out
}
// An AC variant may replace the entire roof skin and several windows in one
// operation. Estimate the roof height from the broad, upward facing sheet of
// each affected section. Work on the original triangles here, since much of
// that sheet can already have been cancelled out in diff_tris.
fn focus_roof_equipment(
    tris: &mut Vec<(usize, &config::CompactTri)>,
    meshes: &[Mesh],
    bodies: &[[Point; 2]],
) {
    let mut seen = HashSet::new();
    let mut levels = vec![BTreeMap::<i32, f32>::new(); bodies.len()];
    for &(id, _) in tris.iter() {
        if !seen.insert(id) {
            continue;
        }
        let m = &meshes[id];
        let [lo, hi] = bodies[m.part];
        let length = hi[2] - lo[2];
        if m.bounds[1][2] - m.bounds[0][2] < length * 0.65 {
            continue;
        }
        let top = hi[1] - (hi[1] - lo[1]) * 0.20;
        for t in &m.tris {
            if t.center[1] > top && t.normal[1] > 0.9 {
                let bin = (t.center[1] * 20.).round() as i32;
                *levels[m.part].entry(bin).or_default() += t.area;
            }
        }
    }
    let floors: Vec<_> = levels
        .into_iter()
        .zip(bodies)
        .map(|(bins, [lo, hi])| {
            let footprint = (hi[0] - lo[0]) * (hi[2] - lo[2]);
            bins.into_iter()
                .max_by(|a, b| a.1.total_cmp(&b.1))
                .filter(|(_, area)| *area > footprint * 0.20)
                .map(|(bin, _)| bin as f32 / 20. + 0.04)
        })
        .collect();
    if floors.iter().all(Option::is_none) {
        return;
    }
    let raised = |(id, t): &(usize, &config::CompactTri)| {
        floors[meshes[*id].part].is_some_and(|y| t.center[1] > y)
    };
    // Fall back to the normal comparison for flush units or tiny protrusions.
    if tris
        .iter()
        .copied()
        .filter(raised)
        .map(|(_, t)| t.area)
        .sum::<f32>()
        > 0.12
    {
        tris.retain(raised);
    }
}

fn cluster_spots(tris: &[(usize, &config::CompactTri)], door: bool) -> Vec<DeltaSpot> {
    if tris.is_empty() {
        return vec![];
    }
    struct CellAcc {
        bb: [Point; 2],
        p_sum: [f64; 3],
        n_sum: [f64; 3],
        area: f64,
        ids: HashSet<usize>,
    }
    const VOX: f32 = 0.22;
    // Stable traversal keeps location order and thumbnail cache keys repeatable.
    let mut cells: BTreeMap<(i32, i32, i32), CellAcc> = BTreeMap::new();
    for &(mi, t) in tris {
        let k = (
            (t.center[0] / VOX).floor() as i32,
            (t.center[1] / VOX).floor() as i32,
            (t.center[2] / VOX).floor() as i32,
        );
        let tb = [t.lo, t.hi];
        let a = t.area as f64;
        let acc = cells.entry(k).or_insert_with(|| CellAcc {
            bb: empty(),
            p_sum: [0.; 3],
            n_sum: [0.; 3],
            area: 0.,
            ids: HashSet::new(),
        });
        merge(&mut acc.bb, tb);
        for d in 0..3 {
            acc.p_sum[d] += t.center[d] as f64 * a;
            acc.n_sum[d] += t.normal[d] as f64 * a;
        }
        acc.area += a;
        acc.ids.insert(mi);
    }
    let gap = if door { 1.35 } else { 0.42 };
    let mut groups: Vec<CellAcc> = vec![];
    for (_, cell) in cells {
        let mut cur = cell;
        let mut i = groups.len();
        while i > 0 {
            i -= 1;
            let other = &groups[i];
            let overlaps = (0..3).all(|d| {
                cur.bb[0][d] - gap <= other.bb[1][d] && cur.bb[1][d] + gap >= other.bb[0][d]
            });
            if overlaps {
                let o = groups.swap_remove(i);
                merge(&mut cur.bb, o.bb);
                for d in 0..3 {
                    cur.p_sum[d] += o.p_sum[d];
                    cur.n_sum[d] += o.n_sum[d];
                }
                cur.area += o.area;
                cur.ids.extend(o.ids);
            }
        }
        groups.push(cur);
    }
    let max_area = groups.iter().map(|g| g.area).fold(0.0f64, f64::max);
    let min_keep = if max_area > 0.08 {
        max_area * 0.06
    } else {
        max_area * 0.05
    };
    let mut spots: Vec<DeltaSpot> = groups
        .into_iter()
        .filter(|g| g.area >= min_keep)
        .map(|g| {
            let inv = if g.area > 1e-9 { 1.0 / g.area } else { 1.0 };
            let p = [
                (g.p_sum[0] * inv) as f32,
                (g.p_sum[1] * inv) as f32,
                (g.p_sum[2] * inv) as f32,
            ];
            let nlen =
                (g.n_sum[0] * g.n_sum[0] + g.n_sum[1] * g.n_sum[1] + g.n_sum[2] * g.n_sum[2])
                    .sqrt();
            let normal = if nlen > 1e-6 {
                [
                    (g.n_sum[0] / nlen) as f32,
                    (g.n_sum[1] / nlen) as f32,
                    (g.n_sum[2] / nlen) as f32,
                ]
            } else {
                [0., 0., 0.]
            };
            let mut ids: Vec<usize> = g.ids.into_iter().collect();
            ids.sort_unstable();
            DeltaSpot {
                p,
                r#box: g.bb,
                normal,
                area: g.area as f32,
                ids,
            }
        })
        .collect();
    // Primary visual tier first (spots >= 35% of max changed area), then front-to-back, right-to-left
    let primary_thresh = (max_area * 0.35) as f32;
    spots.sort_by(|a, b| {
        let ta = a.area >= primary_thresh;
        let tb = b.area >= primary_thresh;
        tb.cmp(&ta)
            .then_with(|| a.p[2].total_cmp(&b.p[2]))
            .then_with(|| b.p[0].total_cmp(&a.p[0]))
    });
    spots.truncate(8);
    spots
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
        for ((bb, raw), ys) in body_bounds.iter_mut().zip(&part_raw).zip(&mut body_ys) {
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
                let h = m
                    .hints
                    .get(&(base.clone(), occ))
                    .cloned()
                    .unwrap_or_default();
                if weather(&m.file, &base, &h.scale) {
                    continue;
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
                let mhash = mat_sig(&base, &trans_base, color, blend, cut, h.script.is_some());
                let keep_tris = !m.visible.is_empty() || h.script.is_some() || !h.swaps.is_empty();
                let tri_scale = if blend {
                    h.scale.clone()
                } else {
                    String::new()
                };
                if !blend || h.scale.is_empty() {
                    m.has_opaque_sub = true;
                } else {
                    m.sub_scales.push(h.scale.clone());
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
                    if keep_tris {
                        let lo = [
                            v0[0].min(v1[0]).min(v2[0]) + m.offset[0],
                            v0[1].min(v1[1]).min(v2[1]) + m.offset[1],
                            v0[2].min(v1[2]).min(v2[2]) + m.offset[2],
                        ];
                        let hi = [
                            v0[0].max(v1[0]).max(v2[0]) + m.offset[0],
                            v0[1].max(v1[1]).max(v2[1]) + m.offset[1],
                            v0[2].max(v1[2]).max(v2[2]) + m.offset[2],
                        ];
                        m.tris.push(config::CompactTri {
                            center: q,
                            lo,
                            hi,
                            normal: n,
                            area: a,
                            mat_hash: mhash,
                            exact_hash: tri_exact_hash(q, n, a, mhash),
                            ext: outside || skin_out,
                            scale: tri_scale.clone(),
                            script: h.script.is_some(),
                        });
                    }
                }
                let source = Source {
                    part,
                    name: mat.tex.clone(),
                    trans: h.trans,
                    opaque,
                    script: h.script,
                    direct: h.direct,
                    text_decal: h.clamp && h.text.is_some() && blend,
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
                                text_decal: false,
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
                subs.push(json!({"io":start,"n":indices.len(),"color":color,"tex":tex,"ctc":ctc,"blend":blend,"twoSided":h.two_sided,"clamp":h.clamp,"cut":cut,"scale":h.scale,"lights":lum,"swaps":swaps,"script":h.script,"uv":uv}));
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
        let meta = json!({"meshes":headers,"bounds":bounds,"bodyBounds":body_bounds[0],"bodyBoundsParts":body_bounds,"lights":lights,"bus":main,"paints":catalog.paints,"vars":merged_vars,"pack":pack,"dictPath":dict::dict_path(),"warnings":warnings,"meshMs":mesh_ms});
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
            matrix_cache: Mutex::default(),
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
                let (mut canvases, used) = p.program.render(base, &mut fonts, &p.sizes, line, dest);
                if p.text_displays.iter().any(Option::is_some) {
                    canvases.resize_with(p.sizes.len(), RgbaImage::default);
                    for slot in &p.text_displays {
                        let mut canvas = RgbaImage::default();
                        if let Some(spec) = slot {
                            let id = fonts.id(&spec.font);
                            if let Some(font) = fonts.get(id as usize) {
                                let [w, h] = spec.size;
                                canvas = RgbaImage::new(w, h);
                                let text = if spec.destination { dest } else { line };
                                font.draw_centered(&mut canvas, text, spec.color);
                                s.fonts.push(spec.font.clone());
                            }
                        }
                        canvases.push(canvas);
                    }
                }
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
            let mut img = texture::material(get(&s.name)?, get(&s.trans), s.opaque);
            if s.text_decal {
                texture::remove_text_background(&mut img);
            }
            img
        };
        texture::encode(&img)
    }
    fn eval_state(&self, base: &Env, light: u8) -> EvalState {
        let mut visible = Vec::with_capacity(self.meshes.len());
        let mut envs: Vec<Env> = Vec::with_capacity(self.parts.len());
        let mut live_writes = HashSet::new();
        let mut live_reads = HashSet::new();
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
            let (out_env, reads, writes) = p.program.eval_tracked(&state);
            env.extend(out_env);
            live_reads.extend(reads);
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
            live_reads,
        }
    }

    fn matrix_probe(&self, base: &Env) -> (u64, HashSet<String>) {
        let key = format!(
            "{:?}",
            base.iter()
                .filter(|(k, _)| self.catalog.vars.get(*k).is_some_and(|v| v.matrix))
                .collect::<BTreeMap<_, _>>()
        );
        if let Some(hit) = self.matrix_cache.lock().unwrap().get(&key).cloned() {
            return hit;
        }
        let mut h = 0xcbf29ce484222325u64;
        let mut reads = HashSet::new();
        let mut fonts = self.fonts.lock().unwrap();
        for p in &self.parts {
            if !p.program.displays || p.sizes.is_empty() {
                continue;
            }
            let (canvases, used, r) = p
                .program
                .render_tracked(base, &mut fonts, &p.sizes, "109", "GRUNDORF");
            reads.extend(r);
            for f in &used {
                h = fnv_feed(h, f.as_bytes());
                h = fnv_feed(h, b"|");
            }
            for c in &canvases {
                let raw = c.as_raw();
                // Hash full RGBA bytes (every 4th pixel on huge textures to stay sub-ms while catching every color/glyph change)
                let step = if raw.len() > 262_144 { 16 } else { 4 };
                for chunk in raw.chunks(step) {
                    h = fnv_feed(h, &chunk[..chunk.len().min(4)]);
                }
                h = fnv_feed(h, &(raw.len() as u64).to_le_bytes());
            }
        }
        let res = (h, reads);
        self.matrix_cache.lock().unwrap().insert(key, res.clone());
        res
    }

    fn rendered_sig_diff(
        &self,
        vis_a: &[bool],
        sig_a: &[Env],
        vis_b: &[bool],
        sig_b: &[Env],
        light: u8,
        inside_filter: Option<bool>,
    ) -> (Vec<(usize, String, i64)>, Vec<usize>) {
        let mut diff = vec![];
        let mut sig_meshes = vec![];
        for (mi, m) in self.meshes.iter().enumerate() {
            if !vis_a[mi] || !vis_b[mi] || m.area <= 1e-6 {
                continue;
            }
            if let Some(ins) = inside_filter
                && ((ins && m.vp == 1) || (!ins && m.vp == 2))
            {
                continue;
            }
            let mut mesh_changed = false;
            for ((tex_k, occ), h) in &m.hints {
                if !h.scale.is_empty() {
                    let a = sig_a[m.part].get(&h.scale).copied().unwrap_or(1.0);
                    let b = sig_b[m.part].get(&h.scale).copied().unwrap_or(1.0);
                    if (a > 0.005 || b > 0.005) && (a - b).abs() > 0.02 {
                        diff.push((mi, format!("sc:{tex_k}:{occ}"), (b * 100.).round() as i64));
                        mesh_changed = true;
                    }
                }
                if !h.swaps.is_empty() {
                    let sa = h.swaps.iter().position(|(k, _)| {
                        stage_signal_on(k, light, sig_a[m.part].get(k).copied())
                    });
                    let sb = h.swaps.iter().position(|(k, _)| {
                        stage_signal_on(k, light, sig_b[m.part].get(k).copied())
                    });
                    if sa != sb {
                        diff.push((mi, format!("sw:{tex_k}:{occ}"), sb.map_or(-1, |x| x as i64)));
                        mesh_changed = true;
                    }
                }
                if !h.lights.is_empty() {
                    let la = h.lights.iter().position(|(k, _)| {
                        stage_signal_on(k, light, sig_a[m.part].get(k).copied())
                    });
                    let lb = h.lights.iter().position(|(k, _)| {
                        stage_signal_on(k, light, sig_b[m.part].get(k).copied())
                    });
                    if la != lb {
                        diff.push((mi, format!("lt:{tex_k}:{occ}"), lb.map_or(-1, |x| x as i64)));
                        mesh_changed = true;
                    }
                }
            }
            if mesh_changed {
                sig_meshes.push(mi);
            }
        }
        diff.sort();
        (diff, sig_meshes)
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
            live_reads,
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

        let has_displays = self
            .parts
            .iter()
            .any(|p| p.program.displays && !p.sizes.is_empty());
        let (base_matrix_hash, base_matrix_reads) = if has_displays {
            self.matrix_probe(base)
        } else {
            (0, HashSet::new())
        };

        let dict_snap = self.dict.read().unwrap().clone();
        // Probe every variable in parallel to determine:
        // 1) Whether it is active in the CURRENT Setvar combination (hides no-op/empty vars,
        //    dead .cti leftovers, script-computed internal outputs, and parent-gated child Setvars)
        // 2) Which option values actually produce distinct, geometrically/visually different states
        // 3) Exact 3D Delta focus clusters (stripping unchanged copy-pasted geometry & opposite-side switches)
        let probe_results: Vec<ProbeOut<'_>> = self
            .catalog
            .vars
            .par_iter()
            .map(|(key, v)| {
                let empty_out = || ProbeOut {
                    var: v,
                    active: false,
                    options: vec![],
                    toggled: vec![],
                    inside: None,
                    spots: vec![],
                };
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
                    return empty_out();
                }
                // Hide script-computed internal outputs (written every frame via (S.L.<k>) and
                // never present in any .cti repaint, e.g. O550 vis_eluke_vorne / vis_felge).
                if !v.from_paint && live_writes.contains(key) {
                    return empty_out();
                }

                // Engine (0) / Transmission (1) / Fuel (2): must actually be referenced by this bus's
                // scripts or model.cfg — eliminates copy-pasted dead .cti leftovers from other buses.
                let used_in_bus = !v.targets.is_empty()
                    || self.parts.iter().any(|p| p.program.reads.contains(key));
                if eff_cat < 3 && !used_in_bus {
                    return empty_out();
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
                let is_script_driver = self.parts.iter().any(|p| {
                    p.program.deps.contains_key(key)
                        || p.program.gates.values().any(|g| g.contains(key))
                });
                let is_signal_key = signal_keys.contains(key.as_str());

                struct OptEval {
                    opt: String,
                    vis_diff: Vec<(usize, bool)>,
                    sig_diff: Vec<(usize, String, i64)>,
                    sig_meshes: Vec<usize>,
                    opt_signals: Option<Vec<Env>>,
                }

                let mut evals: Vec<OptEval> = vec![];
                let mut env_sigs: HashSet<Vec<(String, i64)>> = HashSet::new();
                let mut toggled_set: HashSet<usize> = HashSet::new();
                let is_doortype = key.contains("doortype_")
                    && v.targets
                        .iter()
                        .any(|&i| !self.meshes[i].motions.is_empty());

                for opt in &opts {
                    let val = num(opt);
                    let mut vis_diff: Vec<(usize, bool)> = vec![];
                    let mut sig_diff: Vec<(usize, String, i64)> = vec![];
                    let mut sig_meshes: Vec<usize> = vec![];
                    let mut opt_signals: Option<Vec<Env>> = None;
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
                                            != c.hi.map_or((cv - c.lo).abs() < 0.5, |hi| {
                                                cv >= c.lo && cv <= hi
                                            })
                                    })
                                });
                            if shown != visible[mi] && mesh_renderable(m, &signals) {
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
                                let m = &self.meshes[mi];
                                let rend = if pv {
                                    mesh_renderable(m, &pst.signals)
                                } else {
                                    mesh_renderable(m, &signals)
                                };
                                if rend {
                                    vis_diff.push((mi, pv));
                                    toggled_set.insert(mi);
                                }
                            }
                        }
                        if is_doortype {
                            door_has_motion = v
                                .targets
                                .iter()
                                .any(|&mi| pst.visible[mi] && !self.meshes[mi].motions.is_empty());
                        }
                        let (sd, sm) = self.rendered_sig_diff(
                            &visible,
                            &signals,
                            &pst.visible,
                            &pst.signals,
                            light,
                            None,
                        );
                        sig_diff = sd;
                        sig_meshes = sm;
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
                        opt_signals = Some(pst.signals);
                    }

                    // Drop missing door-type options that leave an empty hole (unless currently active)
                    if is_doortype && !door_has_motion && (val - cur_val).abs() > 1e-4 {
                        continue;
                    }
                    evals.push(OptEval {
                        opt: opt.clone(),
                        vis_diff,
                        sig_diff,
                        sig_meshes,
                        opt_signals,
                    });
                }

                let mut toggled: Vec<usize> = toggled_set.into_iter().collect();
                toggled.sort_unstable();

                // Determine interior vs exterior classification using all affected renderable meshes
                let classify_pool: Vec<usize> = if !toggled.is_empty() {
                    toggled
                        .iter()
                        .copied()
                        .filter(|&i| self.meshes[i].area > 1e-6)
                        .collect()
                } else {
                    v.targets
                        .iter()
                        .copied()
                        .filter(|&i| self.meshes[i].area > 1e-6)
                        .collect()
                };
                let side_override = dict_snap
                    .lookup(&self.bus.file, &v.name)
                    .and_then(|e| e.side.as_deref().and_then(dict::parse_side));
                let inner =
                    side_override.unwrap_or_else(|| self.classify_inside(v, &classify_pool));

                // Filter diffs to meshes actually rendered in this variable's assigned view
                let in_view = |mi: usize| -> bool {
                    let vp = self.meshes[mi].vp;
                    !((inner && vp == 1) || (!inner && vp == 2))
                };

                struct GeoGroup {
                    sig: VisSig,
                    rep_idx: usize,
                    members: Vec<usize>,
                }
                let mut raw_groups: Vec<GeoGroup> = vec![];
                for (ei, ev) in evals.iter().enumerate() {
                    let vd: Vec<(usize, bool)> = if eff_cat == 3 {
                        ev.vis_diff
                            .iter()
                            .copied()
                            .filter(|&(mi, _)| in_view(mi))
                            .collect()
                    } else {
                        ev.vis_diff.clone()
                    };
                    let sd: Vec<(usize, String, i64)> = if eff_cat == 3 {
                        ev.sig_diff
                            .iter()
                            .filter(|(mi, _, _)| in_view(*mi))
                            .cloned()
                            .collect()
                    } else {
                        ev.sig_diff.clone()
                    };
                    let sig = (vd, sd);
                    if let Some(g) = raw_groups.iter_mut().find(|g| g.sig == sig) {
                        g.members.push(ei);
                    } else {
                        raw_groups.push(GeoGroup {
                            sig,
                            rep_idx: ei,
                            members: vec![ei],
                        });
                    }
                }

                // True geometric/material deduplication: merge groups whose swapped meshes have
                // 100% identical triangles & materials (zero visual delta).
                let vis_for = |vd: &[(usize, bool)]| -> Vec<bool> {
                    let mut out = visible.clone();
                    for &(mi, pv) in vd {
                        out[mi] = pv;
                    }
                    out
                };
                let mut geo_groups: Vec<GeoGroup> = vec![];
                for g in raw_groups {
                    if eff_cat == 3 && !geo_groups.is_empty() {
                        let vis_g = vis_for(&g.sig.0);
                        let sig_g = evals[g.rep_idx].opt_signals.as_deref().unwrap_or(&signals);
                        let mut merged_into = None;
                        for (gi, prev) in geo_groups.iter().enumerate() {
                            if prev.sig.1 != g.sig.1 {
                                continue;
                            }
                            let vis_p = vis_for(&prev.sig.0);
                            let sig_p = evals[prev.rep_idx]
                                .opt_signals
                                .as_deref()
                                .unwrap_or(&signals);
                            let mut off_ids = vec![];
                            let mut on_ids = vec![];
                            let mut off_area = 0.0f32;
                            let mut on_area = 0.0f32;
                            let mut off_bb = empty();
                            let mut on_bb = empty();
                            for &mi in &toggled {
                                if !in_view(mi) {
                                    continue;
                                }
                                if vis_p[mi] && !vis_g[mi] {
                                    off_ids.push(mi);
                                    off_area += self.meshes[mi].area;
                                    merge(&mut off_bb, self.meshes[mi].bounds);
                                } else if !vis_p[mi] && vis_g[mi] {
                                    on_ids.push(mi);
                                    on_area += self.meshes[mi].area;
                                    merge(&mut on_bb, self.meshes[mi].bounds);
                                }
                            }
                            // Fast reject: if one side is empty, areas differ significantly, or bounds don't overlap,
                            // they are guaranteed geometrically distinct without running triangle diff!
                            if off_ids.is_empty() || on_ids.is_empty() {
                                continue;
                            }
                            if (off_area - on_area).abs() > off_area.max(on_area) * 0.12 + 1e-4 {
                                continue;
                            }
                            let overlap = (0..3).all(|d| {
                                off_bb[0][d] - 0.03 <= on_bb[1][d]
                                    && off_bb[1][d] + 0.03 >= on_bb[0][d]
                            });
                            if !overlap {
                                continue;
                            }
                            let delta = diff_tris(&self.meshes, &off_ids, sig_p, &on_ids, sig_g);
                            let area: f32 = delta.iter().map(|(_, t)| t.area).sum();
                            if area <= 1e-5 {
                                merged_into = Some(gi);
                                break;
                            }
                        }
                        if let Some(gi) = merged_into {
                            geo_groups[gi].members.extend(g.members);
                            continue;
                        }
                    }
                    geo_groups.push(g);
                }

                // Helper to pick best canonical option label among equivalent members
                let pick_canonical = |members: &[usize]| -> usize {
                    *members
                        .iter()
                        .min_by(|&&a, &&b| {
                            let score = |idx: usize| -> (u8, u8, f64) {
                                let o = &evals[idx].opt;
                                let is_cur = if (num(o) - cur_val).abs() < 1e-4 {
                                    0
                                } else {
                                    1
                                };
                                let has_lbl = if v.options.get(o).is_some_and(|l| !l.is_empty()) {
                                    0
                                } else {
                                    1
                                };
                                (is_cur, has_lbl, num(o))
                            };
                            score(a)
                                .0
                                .cmp(&score(b).0)
                                .then_with(|| score(a).1.cmp(&score(b).1))
                                .then_with(|| score(a).2.total_cmp(&score(b).2))
                        })
                        .unwrap()
                };

                // Helper to build exact 3D Delta focus spots for this variable
                let build_spots = |rep_indices: &[usize]| -> Vec<DeltaSpot> {
                    let mut delta_tris: Vec<(usize, &config::CompactTri)> = vec![];
                    let mut all_sig_meshes: HashSet<usize> = HashSet::new();
                    let cur_eval_idx = evals
                        .iter()
                        .position(|e| (num(&e.opt) - cur_val).abs() < 1e-4);
                    let mut compared = 0usize;
                    for &ei in rep_indices {
                        if Some(ei) == cur_eval_idx {
                            continue;
                        }
                        let ev = &evals[ei];
                        for &mi in &ev.sig_meshes {
                            if in_view(mi) {
                                all_sig_meshes.insert(mi);
                            }
                        }
                        let mut off_ids = vec![];
                        let mut on_ids = vec![];
                        for &(mi, pv) in &ev.vis_diff {
                            if !in_view(mi) {
                                continue;
                            }
                            if visible[mi] && !pv {
                                off_ids.push(mi);
                            } else if !visible[mi] && pv {
                                on_ids.push(mi);
                            }
                        }
                        if !off_ids.is_empty() || !on_ids.is_empty() {
                            let sig_on = ev.opt_signals.as_deref().unwrap_or(&signals);
                            delta_tris.extend(diff_tris(
                                &self.meshes,
                                &off_ids,
                                &signals,
                                &on_ids,
                                sig_on,
                            ));
                            compared += 1;
                            if compared >= 4 {
                                break;
                            }
                        }
                    }

                    // Matrix display-only variables (e.g. Matrix_Variante, sv_display_color):
                    // focus directly on the active front script-display submeshes
                    let directional = has(key, "pos_left|pos_right|pos_rear|pos_front");
                    if v.matrix && !directional && delta_tris.is_empty() {
                        for (mi, m) in self.meshes.iter().enumerate() {
                            if m.display && m.part == 0 && visible[mi] {
                                for t in &m.tris {
                                    if t.script && tri_visible(m, t, &signals) {
                                        delta_tris.push((mi, t));
                                    }
                                }
                            }
                        }
                    }

                    // Signal-swap-only variables on static meshes: focus on the meshes whose signal changed
                    if delta_tris.is_empty() && !all_sig_meshes.is_empty() {
                        for mi in all_sig_meshes {
                            let m = &self.meshes[mi];
                            for t in &m.tris {
                                if tri_visible(m, t, &signals) {
                                    delta_tris.push((mi, t));
                                }
                            }
                        }
                    }

                    // Prefer door leaves for door-type variables
                    let is_door_var = has(key, "doortype|door_type|_ist_sst|sst_ist|vis_tueren");
                    if is_door_var {
                        // Door names can also match a whole ceiling and its lights.
                        // Prefer the moving leaves when we have their animation.
                        let moving: Vec<_> = delta_tris
                            .iter()
                            .copied()
                            .filter(|&(mi, _)| {
                                let m = &self.meshes[mi];
                                !m.motions.is_empty()
                                    || (!m.parent.is_empty() && has(&m.parent, "door|tuer|tür|sst"))
                            })
                            .collect();
                        if moving.iter().map(|(_, t)| t.area).sum::<f32>() >= 0.25 {
                            delta_tris = moving;
                        } else {
                            let door_tris: Vec<_> = delta_tris
                                .iter()
                                .copied()
                                .filter(|&(mi, _)| {
                                    has(&self.meshes[mi].file.to_lowercase(), "door|tuer|tür")
                                })
                                .collect();
                            let da: f32 = door_tris.iter().map(|(_, t)| t.area).sum();
                            if da >= 0.05 {
                                delta_tris = door_tris;
                            }
                        }
                    }

                    // Strip auxiliary opposite-side meshes (e.g. tiny dashboard LED on tow hook,
                    // 12m interior ceiling ducting on roof AC, dashboard switch on roof hatches/ext lamps)
                    if !delta_tris.is_empty() {
                        let total_a: f32 = delta_tris.iter().map(|(_, t)| t.area).sum();
                        if !inner {
                            let ext_tris: Vec<_> = delta_tris
                                .iter()
                                .copied()
                                .filter(|&(mi, t)| {
                                    let m = &self.meshes[mi];
                                    t.ext || m.vp == 1 || (m.vp == 0 && !is_int_mesh_path(&m.file))
                                })
                                .collect();
                            let ext_a: f32 = ext_tris.iter().map(|(_, t)| t.area).sum();
                            if ext_a >= total_a * 0.12 || ext_a >= 0.015 {
                                delta_tris = ext_tris;
                            }
                        } else {
                            let int_tris: Vec<_> = delta_tris
                                .iter()
                                .copied()
                                .filter(|&(mi, t)| {
                                    let m = &self.meshes[mi];
                                    !t.ext || m.vp == 2 || m.vp == 3 || is_int_mesh_path(&m.file)
                                })
                                .collect();
                            let int_a: f32 = int_tris.iter().map(|(_, t)| t.area).sum();
                            if int_a >= total_a * 0.12 || int_a >= 0.004 {
                                delta_tris = int_tris;
                            }
                        }
                    }

                    if !inner
                        && has(
                            key,
                            "klimaanlage|klima_variante|ac_type|ac_service|roof_ac|aircon",
                        )
                    {
                        focus_roof_equipment(&mut delta_tris, &self.meshes, &self.body_bounds);
                    }
                    let mut spots = cluster_spots(&delta_tris, is_door_var);
                    // For non-directional matrix variables (font/color/brand), prefer the front-most display
                    if v.matrix && !directional && spots.len() > 1 {
                        spots.sort_by(|a, b| a.p[2].total_cmp(&b.p[2]));
                    }
                    spots
                };

                let has_visual_effect = geo_groups.len() >= 2;
                let has_env_effect = env_sigs.len() >= 2;

                if eff_cat == 3 {
                    if matrix_active {
                        // Verify matrix options via cached full-RGBA display hashes so dead/duplicate
                        // matrix options & parent-gated matrix variables are cleanly eliminated!
                        if evals.len() <= 10 {
                            let mut combined: Vec<((VisSig, u64), Vec<usize>)> = vec![];
                            for g in &geo_groups {
                                for &ei in &g.members {
                                    let val = num(&evals[ei].opt);
                                    let ch = if (val - cur_val).abs() < 1e-4 {
                                        base_matrix_hash
                                    } else {
                                        let mut pbase = base.clone();
                                        pbase.insert(key.clone(), val);
                                        self.matrix_probe(&pbase).0
                                    };
                                    let full_key = (g.sig.clone(), ch);
                                    if let Some(bucket) =
                                        combined.iter_mut().find(|(k, _)| *k == full_key)
                                    {
                                        bucket.1.push(ei);
                                    } else {
                                        combined.push((full_key, vec![ei]));
                                    }
                                }
                            }
                            if combined.len() < 2 {
                                return empty_out();
                            }
                            let mut reps: Vec<usize> = combined
                                .iter()
                                .map(|(_, members)| pick_canonical(members))
                                .collect();
                            reps.sort_by(|&a, &b| {
                                num(&evals[a].opt).total_cmp(&num(&evals[b].opt))
                            });
                            let eff: Vec<String> =
                                reps.iter().map(|&i| evals[i].opt.clone()).collect();
                            let spots = build_spots(&reps);
                            return ProbeOut {
                                var: v,
                                active: true,
                                options: eff,
                                toggled,
                                inside: Some(inner),
                                spots,
                            };
                        } else {
                            // Large matrix option list (e.g. 28 font sets): fast check via live reads + 2 samples
                            let mut active_m = has_visual_effect
                                || base_matrix_reads.contains(key)
                                || live_reads.contains(key);
                            if !active_m && evals.len() >= 2 {
                                let sample_idxs = [0, evals.len() / 2, evals.len() - 1];
                                let mut hashes = HashSet::from([base_matrix_hash]);
                                for si in sample_idxs {
                                    let mut pbase = base.clone();
                                    pbase.insert(key.clone(), num(&evals[si].opt));
                                    hashes.insert(self.matrix_probe(&pbase).0);
                                }
                                active_m = hashes.len() >= 2;
                            }
                            if !active_m {
                                return empty_out();
                            }
                            let reps: Vec<usize> = (0..evals.len().min(6)).collect();
                            let spots = build_spots(&reps);
                            return ProbeOut {
                                var: v,
                                active: true,
                                options: opts,
                                toggled,
                                inside: Some(inner),
                                spots,
                            };
                        }
                    }

                    if !has_visual_effect {
                        return empty_out();
                    }
                    let mut reps: Vec<usize> = geo_groups
                        .iter()
                        .map(|g| pick_canonical(&g.members))
                        .collect();
                    reps.sort_by(|&a, &b| num(&evals[a].opt).total_cmp(&num(&evals[b].opt)));
                    let eff: Vec<String> = reps.iter().map(|&i| evals[i].opt.clone()).collect();
                    let ok = eff.len() >= 2;
                    let spots = if ok { build_spots(&reps) } else { vec![] };
                    return ProbeOut {
                        var: v,
                        active: ok,
                        options: eff,
                        toggled,
                        inside: Some(inner),
                        spots,
                    };
                }

                // Engine (0) / Transmission (1) / Fuel (2):
                // Active if used by this bus AND either changes visuals/script state or is an
                // ungated powertrain spec variable (e.g. HP/gear count read by driving physics).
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
                let spots = if active && has_visual_effect {
                    let reps: Vec<usize> = geo_groups
                        .iter()
                        .map(|g| pick_canonical(&g.members))
                        .collect();
                    build_spots(&reps)
                } else {
                    vec![]
                };
                ProbeOut {
                    var: v,
                    active,
                    options: if active { opts } else { vec![] },
                    toggled,
                    inside: Some(inner),
                    spots,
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
            inside: computed_inner,
            spots,
        } in probe_results
        {
            if is_active {
                active_options.insert(&v.name, eff_opts);
            }
            if v.targets.is_empty() && toggled.is_empty() && spots.is_empty() {
                continue;
            }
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
            ids.retain(|&i| self.meshes[i].bounds[0][0] <= self.meshes[i].bounds[1][0]);
            if ids.is_empty() && spots.is_empty() {
                continue;
            }
            let (p, bb) = if let Some(primary) = spots.first() {
                (primary.p, primary.r#box)
            } else {
                let mut bb = empty();
                for &i in &ids {
                    merge(&mut bb, self.meshes[i].bounds);
                }
                (center(bb), bb)
            };
            let inner = computed_inner.unwrap_or_else(|| {
                let side_override = dict_snap
                    .lookup(&self.bus.file, &v.name)
                    .and_then(|e| e.side.as_deref().and_then(dict::parse_side));
                side_override.unwrap_or_else(|| {
                    self.classify_inside(
                        v,
                        if classify_pool.is_empty() {
                            &ids
                        } else {
                            &classify_pool
                        },
                    )
                })
            });
            let spots_json: Vec<Value> = spots
                .iter()
                .map(|s| {
                    json!({
                        "p": s.p,
                        "box": s.r#box,
                        "normal": s.normal,
                        "area": s.area,
                        "ids": s.ids,
                    })
                })
                .collect();
            anchors.insert(
                &v.name,
                json!({
                    "p": p,
                    "box": bb,
                    "inside": inner,
                    "ids": ids,
                    "spots": spots_json,
                    "active": is_active,
                }),
            );
        }
        json!({"visible":visible,"signals":signals,"anchors":anchors,"options":active_options})
    }

    fn classify_inside(&self, v: &cti::Variable, pool: &[usize]) -> bool {
        let name = v.name.to_lowercase();
        let has_display = pool.iter().any(|&i| self.meshes[i].display);

        // Layer 0: Hard OMSI [viewpoint] visibility constraint.
        // If 100% of affected meshes are strictly interior-only (vp==2, invisible in exterior view)
        // or strictly exterior-only (vp==1, invisible in interior view), honor that unconditionally.
        let non_empty: Vec<&Mesh> = pool
            .iter()
            .map(|&i| &self.meshes[i])
            .filter(|m| m.area > 1e-6)
            .collect();
        if !non_empty.is_empty() {
            if non_empty.iter().all(|m| m.vp == 2) {
                return true;
            }
            if non_empty.iter().all(|m| m.vp == 1) {
                return false;
            }
        }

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
                let self_lit_inside = m.area > 1e-6
                    && (m.ext_shell_area / m.area) < 0.10
                    && (m.int_face_area / m.area) > 0.40;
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
