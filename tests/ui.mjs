// Run with node --test tests/ui.mjs. The local vehicle checks use optional
// fixtures produced by cargo test --release --test preview -- --ignored.
import test from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync, existsSync } from 'node:fs';
import * as T from '../ui/vendor/three.module.min.js';
import { pose } from '../ui/doors.js';
import { Locator, indexBounds } from '../ui/focus.js';

const file = (key, suffix) => new URL('../target/qa/' + key + '.' + suffix, import.meta.url);
const V = T.Vector3;
for (const key of ['a20', 'c2']) {
  const skip = !existsSync(file(key, 'json')) || !existsSync(file(key, 'bin'));
  test(key + ' focus and motion on real geometry', { skip }, () => {
    const { meta, state, boxes } = JSON.parse(readFileSync(file(key, 'json'), 'utf8'));
    const { meshes, vars } = meta;
    const data = readFileSync(file(key, 'bin'));
    const groups = meshes.map((mesh, i) => {
      const group = new T.Group();
      group.matrixAutoUpdate = false;
      group.visible = state.visible[i];
      group.matrix.makeTranslation(...mesh.offset);
      const buffer = new T.InterleavedBuffer(
        new Float32Array(data.buffer, data.byteOffset + mesh.vo, mesh.vn * 8),
        8,
      );
      for (const sub of mesh.subs) {
        const geometry = new T.BufferGeometry();
        geometry.setAttribute('position', new T.InterleavedBufferAttribute(buffer, 3, 0));
        geometry.setAttribute('normal', new T.InterleavedBufferAttribute(buffer, 3, 3));
        geometry.setIndex(
          new T.BufferAttribute(new Uint32Array(data.buffer, data.byteOffset + sub.io, sub.n), 1),
        );
        indexBounds(geometry);
        group.add(new T.Mesh(geometry, new T.MeshBasicMaterial({ transparent: sub.blend })));
      }
      group.updateMatrixWorld(true);
      return group;
    });
    const locator = new Locator(meta, groups);
    const locations = (name) =>
      locator.locations(
        vars.find((v) => v.name.toLowerCase() === name),
        state,
        null,
      );
    if (key === 'c2') {
      const [brow] = locations('front_stadt_ue');
      assert.ok(brow.p.y > 2.4 && brow.p.z < -5);
      assert.ok(Math.abs(locator.frame(brow, 1.55).pos.x) > 1);
      assert.ok(locations('tuer2_ist_sst')[0].box.getSize(new V()).z < 2);
      return;
    }
    const wheels = locations('vis_wheel_caps');
    assert.equal(wheels.length, 4);
    assert.ok(wheels.every((w) => w.p.y < 0.8 && Math.abs(w.p.x) > 1));
    const [badge] = locations('vis_hide_logo_front');
    assert.ok(badge.p.z < -5 && badge.p.y < 1);
    const leaves = meshes.flatMap((m, i) => {
      const match = m.file.match(/_Door_(\d)_d\.o3d$/i);
      if (!match || !state.visible[i]) return [];
      const center = new T.Box3(...boxes[i].map((x) => new V(...x))).getCenter(new V());
      return [{ i, door: Number(match[1]), center }];
    });
    assert.equal(leaves.length, 4);
    for (const fraction of [0, 0.25, 0.5, 0.75, 1, 0]) {
      pose(meshes, groups, state.visible, fraction);
      for (const { i, door, center } of leaves) {
        const moved = center.clone().applyMatrix4(groups[i].matrix);
        assert.ok(moved.distanceTo(center) < 1);
        if (!fraction) assert.ok(moved.distanceTo(center) < 1e-5);
        if (fraction === 1) assert.ok(door < 2 ? moved.x < center.x : moved.x > center.x);
      }
    }
  });
}
