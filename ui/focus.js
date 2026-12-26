import { Box3, MathUtils, Matrix3, Raycaster, Sphere, Vector3 } from './vendor/three.module.min.js';
const V = Vector3,
  up = new V(0, 1, 0),
  { clamp, degToRad } = MathUtils;
const mid = (b) => b.getCenter(new V()),
  size = (b) => b.getSize(new V());
const span = (b) => size(b).length();
const doorName = /doortype|door_type|ist_sst|sst_ist|vis_tueren/i;
const boardPos = /pos_(left|right|rear|front)/i;
const seatName = /seat_type|sitztyp|vis_sitze/i;

// A buffer contains the vertices of every material on the O3D object. Only
// indexed triangles of this draw call belong in its bounds and camera samples.
export function indexBounds(geo) {
  const pos = geo.attributes.position,
    index = geo.index.array,
    v = new V();
  const box = new Box3();
  for (const id of index) box.expandByPoint(v.fromBufferAttribute(pos, id));
  geo.boundingBox = box;
  geo.boundingSphere = box.getBoundingSphere(new Sphere());
  return box;
}

function sample(mesh, box) {
  const {
    index,
    attributes: { position },
  } = mesh.geometry;
  const out = [],
    p = new V(),
    v = new V();
  const step = Math.max(3, 3 * Math.floor(index.count / 72));
  for (let j = 0; j < index.count; j += step) {
    p.set(0, 0, 0);
    for (let k = 0; k < 3; k++) p.add(v.fromBufferAttribute(position, index.array[j + k]));
    p.multiplyScalar(1 / 3).applyMatrix4(mesh.matrixWorld);
    if (box.containsPoint(p)) out.push(p.clone());
  }
  return out;
}

// Compute the area-weighted outward surface normal of target triangles inside `box`.
function surfaceNormal(meshes, box) {
  const acc = new V(),
    a = new V(),
    b = new V(),
    c = new V(),
    ab = new V(),
    ac = new V(),
    n = new V(),
    ctr = new V(),
    nmat = new Matrix3();
  for (const mesh of meshes) {
    const {
      index,
      attributes: { position },
    } = mesh.geometry;
    nmat.getNormalMatrix(mesh.matrixWorld);
    const step = Math.max(3, 3 * Math.floor(index.count / 90));
    for (let j = 0; j < index.count; j += step) {
      a.fromBufferAttribute(position, index.array[j]).applyMatrix4(mesh.matrixWorld);
      b.fromBufferAttribute(position, index.array[j + 1]).applyMatrix4(mesh.matrixWorld);
      c.fromBufferAttribute(position, index.array[j + 2]).applyMatrix4(mesh.matrixWorld);
      ctr.copy(a).add(b).add(c).multiplyScalar(1 / 3);
      if (!box.containsPoint(ctr)) continue;
      ab.subVectors(b, a);
      ac.subVectors(c, a);
      n.crossVectors(ab, ac);
      acc.add(n);
    }
  }
  return acc.lengthSq() > 1e-8 ? acc.normalize() : null;
}

// Split disconnected islands sharing a draw call (e.g. paired fog lamps, wheels,
// mirrors, or left/right marker lights). Never split a continuous face.
function islands(mesh, box) {
  if (span(box) < 0.42) return [box];
  const {
    index,
    attributes: { position },
  } = mesh.geometry;
  const answer = [];
  const v = new V();
  for (const axis of ['z', 'x']) {
    const len = box.max[axis] - box.min[axis];
    if (len < 0.42) continue;
    const bins = Array.from({ length: Math.min(180, Math.ceil(len / 0.06)) }, () => new Box3());
    for (let j = 0; j < index.count; j += 3) {
      let lo = bins.length - 1,
        hi = 0;
      for (let k = 0; k < 3; k++) {
        v.fromBufferAttribute(position, index.array[j + k]);
        const at = clamp(Math.floor(((v[axis] - box.min[axis]) / len) * bins.length), 0, bins.length - 1);
        bins[at].expandByPoint(v);
        lo = Math.min(lo, at);
        hi = Math.max(hi, at);
      }
      for (let k = lo + 1; k < hi; k++) bins[k].union(bins[lo]).union(bins[hi]);
    }
    let last = -1,
      group;
    for (const [j, b] of bins.entries()) {
      if (b.isEmpty()) continue;
      if (!group || ((j - last - 1) * len) / bins.length > 0.26) {
        group = new Box3();
        answer.push(group);
      }
      group.union(b);
      last = j;
    }
    if (answer.length > 1) return answer;
    answer.length = 0;
  }
  return [box];
}

function mergePieces(pieces, gap) {
  const list = [];
  for (const piece of pieces) {
    const group = { box: piece.box.clone(), meshes: new Set([piece.mesh]) };
    for (let i = list.length - 1; i >= 0; i--) {
      const other = list[i];
      if (!group.box.clone().expandByScalar(gap).intersectsBox(other.box)) continue;
      group.box.union(other.box);
      for (const m of other.meshes) group.meshes.add(m);
      list.splice(i, 1);
    }
    list.push(group);
  }
  return list;
}

export function changedMeshes(model, before, after) {
  const changed = [];
  if (!before) return changed;
  for (const [i, m] of model.meshes.entries()) {
    if (before.visible[i] !== after.visible[i]) {
      changed.push(i);
      continue;
    }
    if (!after.visible[i]) continue;
    const different = (k) => k && before.signals[m.part]?.[k] !== after.signals[m.part]?.[k];
    if (
      m.subs.some(
        (s) =>
          (s.blend && different(s.scale)) ||
          s.swaps.some(([k]) => different(k)) ||
          s.lights.some(([k]) => different(k)),
      )
    )
      changed.push(i);
  }
  return changed;
}

export class Locator {
  constructor(model, groups) {
    this.model = model;
    this.groups = groups;
    this.hull = new Box3(...model.bounds.map((a) => new V(...a)));
    this.center = mid(this.hull);
    this.hullSize = size(this.hull);
    // Derive realistic interior eye height from OMSI driver/pax cameras (critical for high-floor coaches!)
    const paxY = model.bus.pax?.[1];
    const drvY = model.bus.driver?.[1];
    this.eyeY = paxY ?? drvY ?? this.hull.min.y + this.hullSize.y * 0.56;
    this.cached = new WeakMap();
  }
  locations(variable, state, before = null) {
    const name = variable.name,
      anchor = state.anchors[name],
      door = doorName.test(name);
    const changed = changedMeshes(this.model, before, state);
    const visible = changed.filter((i) => state.visible[i]);
    let ids = visible.length ? visible : changed.length ? changed : anchor?.ids || [];
    if (door || variable.matrix) {
      const matching = ids.filter((i) =>
        door ? /door|tuer|tür/i.test(this.model.meshes[i].file) : this.model.meshes[i].display,
      );
      if (matching.length) ids = matching;
    }
    // Roof-mounted equipment may also toggle a dashboard switch.
    const roof = /dachluk|roof_|ac_type|klima_variante|klimaanlage|cng_tank|schriftzug_dach/i.test(name);
    const pieces = [];
    for (const i of ids) {
      const g = this.groups[i],
        m = this.model.meshes[i];
      const screens = variable.matrix && m.display && m.subs.some((s) => s.script != null);
      for (const [j, mesh] of g.children.entries()) {
        if (screens && m.subs[j].script == null) continue;
        if (!this.cached.has(mesh)) this.cached.set(mesh, islands(mesh, mesh.geometry.boundingBox));
        for (const local of this.cached.get(mesh)) {
          const box = local.clone().applyMatrix4(g.matrixWorld);
          if (!box.isEmpty()) pieces.push({ mesh, box });
        }
      }
    }
    let list = mergePieces(pieces, door ? 1.55 : 0.22);
    const direction = name.match(boardPos)?.[1]?.toLowerCase();
    const testSide = (p) =>
      direction === 'left'
        ? p.x < -0.72
        : direction === 'right'
          ? p.x > 0.72
          : direction === 'rear'
            ? p.z > this.hull.max.z - 1.3
            : direction === 'front'
              ? p.z < this.hull.min.z + 1.3
              : true;
    if (direction) list = list.filter((o) => testSide(mid(o.box)));
    if (roof && list.some((o) => mid(o.box).y > this.center.y + 0.55))
      list = list.filter((o) => mid(o.box).y > this.center.y + 0.55);
    if (/ext_lamp|exterior/i.test(name) && list.some((o) => mid(o.box).x > 1))
      list = list.filter((o) => mid(o.box).x > 1);
    if (door && list.length > 1) list = list.sort((a, b) => span(b.box) - span(a.box)).slice(0, 1);
    if (seatName.test(name)) {
      for (const o of list)
        if (size(o.box).z > 2.3) {
          const b = o.box;
          b.max.z = b.min.z + 1.35;
          if (b.min.x < -0.5 && b.max.x > 0.5) b.max.x = -0.32;
          b.max.y = Math.min(b.max.y, b.min.y + 1.32);
        }
    }
    for (const o of list) {
      const p = (o.p = mid(o.box)),
        extent = size(o.box);
      o.inside =
        anchor?.inside ?? (Math.abs(p.x) < 1.05 && p.y < this.center.y + 0.78 && this.hull.containsPoint(p));
      o.door = door;
      const dzFront = p.z - this.hull.min.z,
        dzRear = this.hull.max.z - p.z,
        dz = Math.min(dzFront, dzRear);
      const top =
        roof || (p.y > this.hull.max.y - 0.62 && extent.y < 0.65 && Math.abs(p.x) < 0.92 && dz > 0.9);
      const end =
        direction === 'front' ||
        direction === 'rear' ||
        (dz < 1.08 &&
          !door &&
          (!direction || /front|rear/.test(direction)) &&
          (Math.abs(p.x) < 0.98 || extent.z < extent.x));
      const sign = (v) => (v < 0 ? -1 : 1);
      const surf = surfaceNormal(o.meshes, o.box);

      if (o.inside) {
        const cockpit = dzFront < 2.25;
        const origin =
          cockpit && this.model.bus.driver
            ? new V(...this.model.bus.driver)
            : new V(0, this.eyeY, clamp(p.z + (p.z < this.center.z ? 0.9 : -0.9), this.hull.min.z + 0.8, this.hull.max.z - 0.8));
        const toVantage = origin.sub(p).normalize();
        if (surf && surf.dot(toVantage) > 0.2) {
          o.normal = surf.clone().multiplyScalar(0.55).addScaledVector(toVantage, 0.45).normalize();
        } else {
          o.normal = toVantage.lengthSq() > 0.1 ? toVantage : new V(0, 0.08, 1).normalize();
        }
      } else if (top) {
        o.normal = new V(0.24, 0.92, -0.28).normalize();
      } else {
        const geomDir = end
          ? new V(0.14 * sign(p.x || 1), 0.08, dzFront <= dzRear ? -1 : 1).normalize()
          : new V(sign(p.x || 1), 0.1, door ? -0.18 : -0.08).normalize();
        const outward = p.clone().sub(this.center).normalize();
        if (surf && surf.dot(outward) > 0.25 && surf.dot(geomDir) > 0.15) {
          o.normal = surf.clone().multiplyScalar(0.65).addScaledVector(geomDir, 0.35).normalize();
          o.normal.y = clamp(o.normal.y, 0.02, 0.45);
          o.normal.normalize();
        } else {
          o.normal = geomDir;
        }
      }
    }
    return list.sort((a, b) => a.p.z - b.p.z || b.p.x - a.p.x);
  }

  closest(list, eye, previous) {
    if (!list.length) return -1;
    const cost = (o) =>
      previous
        ? o.p.distanceToSquared(previous)
        : o.p.distanceTo(eye) + (o.inside ? 0 : 6 * (1 - o.normal.dot(eye.clone().sub(o.p).normalize())));
    return list.reduce((best, o, i) => (cost(o) < cost(list[best]) ? i : best), 0);
  }

  frame(place, aspect, angle = 0, probe = true) {
    const { p, normal, box, inside, door, meshes } = place;
    const fov = inside ? 58 : 36;
    const extent = size(box);
    const targets = [p];
    if (probe) {
      const samples = [];
      for (const m of meshes) samples.push(...sample(m, box));
      const axis = extent.y > Math.max(extent.x, extent.z) ? 'y' : extent.x > extent.z ? 'x' : 'z';
      samples.sort((a, b) => a[axis] - b[axis]);
      for (const q of [0.16, 0.4, 0.62, 0.84])
        if (samples.length) targets.push(samples[Math.floor(q * samples.length)]);
    }
    // Include opaque and alpha-cutout walls/frames as blockers (skip transparent glass)
    const blockers = [];
    if (probe)
      for (const g of this.groups)
        if (g.visible)
          for (const m of g.children)
            if (m.visible && !meshes.has(m) && !m.material.transparent)
              blockers.push({ m, b: m.geometry.boundingBox.clone().applyMatrix4(m.matrixWorld) });

    // Build prioritized candidate camera directions (multi-yaw + multi-pitch)
    const yawPitch = inside
      ? [
          [0, 0],
          [0.45, 0],
          [-0.45, 0],
          [0, 0.2],
          [0, -0.18],
          [0.92, 0.1],
          [-0.92, 0.1],
          [1.45, 0],
          [-1.45, 0],
          [Math.PI, 0.08],
        ]
      : [
          [0, 0],
          [0.34, 0.08],
          [-0.34, 0.08],
          [0, 0.26],
          [0.68, 0.12],
          [-0.68, 0.12],
          [0, -0.14],
          [1.05, 0.18],
          [-1.05, 0.18],
        ];

    const halfW = Math.min(0.92, Math.max(0.55, this.hullSize.x * 0.36));
    const minInY = Math.max(this.hull.min.y + 0.78, this.eyeY - 0.85);
    const maxInY = this.hull.max.y - 0.28;
    const minInZ = this.hull.min.z + 0.48;
    const maxInZ = this.hull.max.z - 0.52;
    const hullPad = this.hull.clone().expandByScalar(0.52);

    const candidatePositions = [];
    for (const [index, [yaw, pitch]] of yawPitch.entries()) {
      const dir = normal.clone().applyAxisAngle(up, yaw + angle);
      if (angle && Math.abs(dir.y) > 0.85) dir.setY(0.38).normalize();
      const sideAxis = up.clone().cross(dir);
      if (sideAxis.lengthSq() > 1e-4 && pitch !== 0) {
        dir.applyAxisAngle(sideAxis.normalize(), pitch).normalize();
      }
      const right = up.clone().cross(dir);
      if (right.lengthSq() < 1e-4) right.set(1, 0, 0);
      else right.normalize();
      const vertical = dir.clone().cross(right).normalize();
      const tangent = Math.tan(degToRad(fov * 0.5));
      let d = 0;
      for (const x of [-0.5, 0.5])
        for (const y of [-0.5, 0.5])
          for (const z of [-0.5, 0.5]) {
            const c = new V(x, y, z).multiply(extent);
            const width = Math.abs(c.dot(right)) / Math.max(0.5, aspect),
              height = Math.abs(c.dot(vertical));
            d = Math.max(d, c.dot(dir) + Math.max(width, height) / (tangent * (inside ? 0.62 : 0.66)));
          }
      d = clamp(d + 0.08, inside ? 0.34 : door ? 3.8 : 1.28, inside ? 2.3 : 11.5);
      const pos = p.clone().addScaledVector(dir, d);
      if (inside) {
        pos.x = clamp(pos.x, -halfW, halfW);
        pos.z = clamp(pos.z, minInZ, maxInZ);
        pos.y = clamp(pos.y, minInY, maxInY);
      } else {
        // Keep exterior camera strictly outside the bus hull so it never clips inside
        if (hullPad.containsPoint(pos)) {
          const push = Math.max(
            d,
            Math.abs(dir.x) > 0.3 ? (hullPad.max.x - Math.abs(p.x)) / Math.abs(dir.x) + 0.65 : 0,
            Math.abs(dir.z) > 0.3 ? (Math.max(hullPad.max.z - p.z, p.z - hullPad.min.z) * 0.12 + 1.1) : 0,
          );
          pos.copy(p).addScaledVector(dir, Math.max(d, push));
        }
        pos.y = Math.max(pos.y, this.hull.min.y + 0.25);
      }
      candidatePositions.push({ pos, d, index });
    }

    // Add real cabin anchor viewpoints for interior targets (driver seat & aisle front/back)
    if (inside) {
      if (p.z < this.hull.min.z + 2.6 && this.model.bus.driver) {
        const drv = new V(...this.model.bus.driver);
        drv.y = clamp(drv.y, minInY, maxInY);
        candidatePositions.push({ pos: drv, d: Math.max(0.5, drv.distanceTo(p)), index: 1 });
      }
      for (const dz of [1.1, -1.1, 1.8, -1.8]) {
        const aisle = new V(0, clamp(this.eyeY, minInY, maxInY), clamp(p.z + dz, minInZ, maxInZ));
        candidatePositions.push({ pos: aisle, d: Math.max(0.5, aisle.distanceTo(p)), index: 3 });
      }
    }

    let best = null,
      score = -Infinity;
    let pullFallback = null,
      bestGap = -1;

    for (const { pos, d, index } of candidatePositions) {
      const len = pos.distanceTo(p);
      if (len < 0.12) continue;
      let clear = 0;
      let deepestHitDist = -1;
      if (probe) {
        for (const [ti, v] of targets.entries()) {
          const delta = v.clone().sub(pos),
            distance = delta.length();
          if (distance < 0.08) {
            clear++;
            continue;
          }
          const ray = new Raycaster(pos, delta.normalize(), 0.025, distance - 0.025);
          let blocked = false;
          for (const { m, b } of blockers) {
            if (!ray.ray.intersectsBox(b)) continue;
            const hits = ray.intersectObject(m, false);
            if (hits.length) {
              blocked = true;
              if (ti === 0) deepestHitDist = Math.max(deepestHitDist, hits[hits.length - 1].distance);
              break;
            }
          }
          if (!blocked) clear++;
        }
      } else {
        clear = targets.length;
      }

      if (deepestHitDist > 0) {
        const remaining = len - deepestHitDist;
        if (remaining > bestGap && remaining >= (inside ? 0.28 : 0.65)) {
          bestGap = remaining;
          const dirToTarget = p.clone().sub(pos).normalize();
          pullFallback = pos.clone().addScaledVector(dirToTarget, deepestHitDist + (inside ? 0.12 : 0.22));
        }
      }

      const ratioPenalty = Math.max(0, 1 - len / d) * 1.4;
      const quality = (clear / targets.length) * 10 - index * 0.14 - ratioPenalty;
      if (quality > score) {
        best = { pos, target: p.clone(), fov, clear };
        score = quality;
      }
      if (!probe || (clear === targets.length && len > d * 0.84)) break;
    }

    // If every tested ray was blocked on the center target, use the unobstructed pull-past-blocker position
    if (probe && best && best.clear === 0 && pullFallback) {
      return { pos: pullFallback, target: p.clone(), fov };
    }
    return best
      ? { pos: best.pos, target: best.target, fov: best.fov }
      : { pos: p.clone().addScaledVector(normal, inside ? 0.65 : 1.8), target: p.clone(), fov };
  }
}
