import { changedMeshes } from './focus.js';
import { icon } from './icons.js';
const $ = (id) => document.getElementById(id);
const api = (action, data = {}) => window.__TAURI__.core.invoke('studio', { action, data });
const cats = ['引擎', '变速箱', '燃料', '配件'];
const el = (tag, cls = '', txt = '') => {
  const e = document.createElement(tag);
  e.className = cls;
  e.textContent = txt;
  return e;
};
const button = (text, fn, cls = '') => {
  const b = el('button', cls, text);
  b.type = 'button';
  b.onclick = async () => {
    try {
      await fn();
    } catch (e) {
      report(e);
    }
  };
  return b;
};
const opts = (select, items, key = (x) => x, label = (x) => x) => {
  select.replaceChildren(...items.map((x) => new Option(label(x), key(x))));
};
const norm = (s) =>
  String(s ?? '')
    .replaceAll('\\', '/')
    .toLowerCase();
const nav = (id, n) => Array.from($(id).children).forEach((b, i) => b.classList.toggle('active', i === n));
const click = (id, fn) =>
  ($(id).onclick = async () => {
    try {
      await fn();
    } catch (e) {
      report(e);
    }
  });
let stage,
  fleet = [],
  meta,
  paint,
  vars = {},
  result,
  cat = 3,
  inside = false,
  chosen = '',
  light = 0,
  door = false,
  dark = false,
  auto = true,
  dots = true;
let generation = 0,
  request = 0,
  renderQueue = Promise.resolve(),
  displayVersion = 0,
  timer,
  conf,
  duty = {},
  revision = 0,
  dictRevision = 0,
  shows = 0,
  line = '',
  dest = 'GRUNDORF',
  started = false,
  loading = false;
const params = (extra = {}) => ({
  id: meta?.id,
  paint: paint?.name,
  setvars: vars,
  light,
  line,
  dest,
  ...extra,
});
function toast(msg, delay = 3600) {
  clearTimeout(timer);
  $('toast').textContent = String(msg);
  $('toast').hidden = false;
  timer = setTimeout(() => ($('toast').hidden = true), delay);
}
function report(e) {
  if ($('dialog').open) $('problem').textContent = String(e);
  else toast(e, 5800);
}
window.addEventListener('unhandledrejection', (e) => report(e.reason));
window.addEventListener('error', (e) => report(e.message));
function busy(text = '', error = false) {
  $('loading').hidden = !text;
  $('loading').textContent = text;
  $('loading').classList.toggle('error', error);
  loading = !!text && !error;
  for (const id of [
    'readDuty',
    'start',
    'presets',
    'reset',
    'save',
    'prev',
    'next',
    'paint',
    'info',
    'door',
    'night',
    'lamp',
    'spin',
  ])
    $(id).disabled = !!text;
}
function chooseMaker(preferred) {
  const list = fleet.filter((b) => b.maker === $('maker').value);
  const names = list.map((b) => b.model);
  opts(
    $('model'),
    list,
    (b) => b.file,
    (b) =>
      b.model +
      (b.trailer ? ' (铰接)' : '') +
      (names.indexOf(b.model) !== names.lastIndexOf(b.model) ? ' · ' + b.file.split('/').at(-1) : ''),
  );
  if (preferred) $('model').value = preferred;
}
function randomBus() {
  const playable = fleet.filter((b) => b.driver && !/(^|[_/ -])(ai|ki)([_/ .-]|$)/i.test(b.file));
  const pool = playable.length ? playable : fleet;
  return pool[Math.floor(Math.random() * pool.length)];
}
function rememberBus(file, paintName) {
  try {
    if (file) localStorage.setItem('setvar_last_bus', file);
    if (paintName != null) localStorage.setItem('setvar_last_paint', paintName);
  } catch {}
}
function chooseBus(file, paintName, changes = {}) {
  const b = (file && fleet.find((b) => norm(b.file) === norm(file))) || randomBus();
  $('maker').value = b.maker;
  chooseMaker(b.file);
  return load(paintName, changes);
}
function clearFilters() {
  $('changed').checked = false;
  $('all').checked = false;
  $('search').value = '';
  clearSelection();
  $('items').scrollTop = 0;
}
function fitVars(input) {
  const m = new Map(Object.entries(input || {}).map(([k, v]) => [norm(k), v]));
  return Object.fromEntries(
    meta.vars
      .filter(
        (v) =>
          m.has(norm(v.name)) && Number.isFinite(+m.get(norm(v.name))) && +m.get(norm(v.name)) !== +def(v),
      )
      .map((v) => [v.name, String(+m.get(norm(v.name)))]),
  );
}
async function load(preferred = '', changes = {}) {
  const token = ++generation;
  request++;
  busy('正在读取车辆…');
  stage.clear();
  cache.clear();
  viewMode = 0;
  clearFilters();
  meta = null;
  result = null;
  vars = {};
  $('items').replaceChildren();
  $('name').textContent = '';
  $('livery').textContent = '';
  $('paint').replaceChildren();
  render();
  try {
    const bus = $('model').value;
    const next = await api('load', { bus });
    if (token !== generation) return;
    busy('正在准备模型…');
    const response = await fetch('http://omsi.localhost/' + next.id + '/mesh');
    if (!response.ok) throw Error('网格读取失败 ' + response.status);
    const data = await response.arrayBuffer();
    if (token !== generation) return;
    meta = next;
    opts(
      $('paint'),
      meta.paints,
      (p) => p.name,
      (p) => p.name || '默认涂装',
    );
    paint =
      meta.paints.find((p) => norm(p.name) === norm(preferred)) ||
      meta.paints.find((p) => norm(p.name) === norm(meta.bus.paint)) ||
      meta.paints[0];
    $('paint').value = paint.name;
    if (preferred && norm(preferred) !== norm(paint.name)) {
      changes = {};
      toast('未找到指定涂装，已选用 ' + paint.name);
    }
    vars = fitVars(changes);
    door = false;
    light = 0;
    inside = false;
    cat = 3;
    $('door').classList.remove('active');
    $('door').disabled = !meta.meshes.some((m) => m.motion.length);
    updateLamp();
    nav('views', 0);
    stage.build(meta, data);
    if (!line) line = String(duty.line || paint.name.match(/\d{2,4}/)?.[0] || '613');
    $('name').textContent = meta.bus.model.replaceAll('_', ' ') + (meta.bus.trailer ? ' (铰接)' : '');
    $('livery').textContent = paint.name || '默认涂装';
    $('maker').title = meta.bus.maker;
    $('model').title = meta.bus.file;
    rememberBus(meta.bus.file, paint.name);
    await evaluate(true);
    if (token !== generation) return;
    busy();
    $('door').disabled = !meta.meshes.some((m) => m.motion.length);
    $('info').title = meta.warnings.length
      ? '车辆与发车信息 · ' + meta.warnings.length + ' 项资源缺失'
      : '车辆与发车信息';
  } catch (e) {
    if (token === generation) {
      busy(String(e), true);
      console.error(e);
    }
  }
}
async function evaluate(screens = false, focus = '') {
  if (!meta) return;
  const seq = ++request,
    token = generation;
  const data = params();
  const version = screens ? ++displayVersion : displayVersion;
  const next = await api('eval', data);
  if (token !== generation || paint.name !== data.paint) return;
  if (seq === request) {
    const previous = result;
    result = next;
    stage.apply(result, meta.paints.indexOf(paint), light);
    if (chosen) {
      const v = meta.vars.find((o) => o.name === chosen);
      if (focus === chosen) {
        const changed = changedMeshes(meta, previous, result);
        if (changed.length || v.matrix) {
          updatePlaces(v, previous);
          if (auto) look();
        } else toast('配置已更新，当前组合下没有可见的模型变化', 2600);
      }
    }
    render();
  }
  if (screens) {
    renderQueue = renderQueue
      .catch(() => {})
      .then(async () => {
        if (version !== displayVersion || token !== generation) return;
        await api('screen', data);
        if (version === displayVersion && token === generation && paint.name === data.paint)
          stage.display(data.line, data.dest);
      });
    await renderQueue;
  }
}
async function repaint(name, changes = {}) {
  const p = meta.paints.find((p) => p.name === name);
  if (!p) throw Error('没有找到对应涂装');
  paint = p;
  vars = fitVars(changes);
  $('paint').value = name;
  $('livery').textContent = name || '默认涂装';
  rememberBus(meta.bus.file, name);
  clearFilters();
  await evaluate(true);
}
function setCam(n) {
  if (!meta) return;
  inside = n >= 3;
  clearSelection();
  viewMode = n;
  nav('views', n);
  stage.view(n);
  render();
  $('items').scrollTop = 0;
}
function def(v) {
  return String(paint.defaults[v.name] ?? '0');
}
function value(v) {
  return String(vars[v.name] ?? def(v));
}
function title(v) {
  const s = v.label || v.name,
    door = norm(v.name).match(/(?:doortype_|door_type_|tuer)(\d)/);
  if (door) return '第 ' + door[1] + ' 门 · ' + s;
  return s;
}
const optionText = (v, n) =>
  v.options[n] ||
  (/^(0|1)$/.test(n) &&
  Object.keys(v.options).length === 2 &&
  /hide|enable|disable|show|invisible|sichtbar|_on$|_off$/i.test(v.name)
    ? n === '1'
      ? '开启'
      : '关闭'
    : '数值 ' + n);
function filtered() {
  const q = $('search').value.trim().toLowerCase();
  const showAll = $('all').checked;
  const activeOpts = result?.options || null;
  return meta.vars
    .filter((v) => {
      if (v.category !== cat) return false;
      const isMod = Object.hasOwn(vars, v.name);
      if ($('changed').checked && !isMod) return false;
      // Hide empty/no-op Setvars, derived script variables, and parent-gated child Setvars
      // unless "显示全部变量" is enabled or the user has modified this variable.
      if (!showAll && !isMod && activeOpts && !Object.hasOwn(activeOpts, v.name)) return false;
      if (cat === 3 && !showAll && result.anchors[v.name]?.inside !== inside) return false;
      if (
        q &&
        ![v.name, v.label, v.description, v.section, ...Object.values(v.options)]
          .join(' ')
          .toLowerCase()
          .includes(q)
      )
        return false;
      return true;
    })
    .sort((a, b) => rank(a) - rank(b) || title(a).localeCompare(title(b), 'zh-CN', { numeric: true }));
}
function rank(v) {
  const k = norm(v.name);
  if (k.includes('doortype') || k.includes('door_type') || k.includes('_ist_sst')) return -4;
  if (k === 'vis_matrix_type' || k === 'matrix_variante') return -3;
  if (k.includes('matrix')) return -2;
  if (k.includes('mirror')) return -1;
  return !v.label ? 2 : 0;
}
let groupNames = [],
  places = [],
  spot = -1,
  angle = 0,
  overview = null,
  overviewScroll = 0,
  viewMode = 0;
let session = 0,
  observer,
  thumbnails = Promise.resolve();
const cache = new Map();
function cancelCards() {
  session++;
  observer?.disconnect();
}
function clearSelection(restore = false) {
  cancelCards();
  if (restore && overview) {
    stage.restore(overview);
    inside = overview.inside;
    nav('views', viewMode);
  }
  overview = null;
  chosen = '';
  places = [];
  groupNames = [];
  spot = -1;
  angle = 0;
}
function back() {
  if (!chosen) return;
  clearSelection(true);
  render();
  $('items').scrollTop = overviewScroll;
}
function look() {
  if (!places[spot]) return;
  const place = places[spot];
  if (place.inside !== inside) {
    inside = place.inside;
    nav('views', inside ? 3 : 0);
  }
  stage.focus(place, [0, 0.46, -0.46, 0.87, -0.87][angle]);
}
function updatePlaces(v, previous, near = places[spot]?.p) {
  places = stage.locations(v, result, previous);
  spot = stage.closest(places, near);
}
function select(name, items = null, point = null) {
  if (!meta || !result) return;
  if (!chosen) {
    overview = stage.bookmark();
    overviewScroll = $('items').scrollTop;
  }
  if (items) groupNames = items.map((i) => i.name);
  else if (!groupNames.includes(name)) groupNames = [name];
  chosen = name;
  angle = 0;
  const v = meta.vars.find((v) => v.name === chosen);
  updatePlaces(v, null, point);
  if (point || auto) look();
  render(true);
}
function cycle(step) {
  if (!places.length) return;
  spot = (spot + step + places.length) % places.length;
  angle = 0;
  look();
  render();
}
async function change(v, n) {
  if (n.trim() === '' || !Number.isFinite(Number(n))) return toast('请输入有效数值');
  if (+n === +value(v)) return;
  if (+n === +def(v)) delete vars[v.name];
  else vars[v.name] = String(+n);
  await evaluate(v.matrix, v.name);
}
function categoryIcon(v) {
  if (cat !== 3) return ['engine', 'gear', 'fuel'][cat];
  const k = norm(v.name);
  if (/door|tuer|tür/.test(k)) return 'door';
  if (/seat|sitz|pillow/.test(k)) return 'seat';
  if (/wheel|radkapp/.test(k)) return 'wheel';
  if (/matrix|display|anzeige/.test(k)) return 'display';
  if (/fenster|glass|window|mirror/.test(k)) return 'glass';
  if (/light|lamp|licht/.test(k)) return 'light';
  return result.anchors[v.name] ? 'parts' : 'preset';
}
function entry(v) {
  const modified = Object.hasOwn(vars, v.name);
  const b = button('', () => select(v.name), 'entry' + (modified ? ' modified' : ''));
  const glyph = el('span', 'glyph'),
    label = el('span', 'labels');
  glyph.append(icon(categoryIcon(v)));
  label.append(el('b', '', title(v)), el('small', '', (modified ? '已改 · ' : '') + optionText(v, value(v))));
  b.append(glyph, label, icon('right'));
  b.title = [title(v), v.description, v.name].filter(Boolean).join('\n');
  return b;
}
function editor(v) {
  const current = el('div', 'current'),
    pair = el('div', 'pair'),
    custom = el('input');
  current.append(
    el('span', '', Object.hasOwn(vars, v.name) ? '已改为' : '当前'),
    el('b', '', optionText(v, value(v))),
  );
  custom.type = 'number';
  custom.step = 'any';
  custom.value = value(v);
  custom.ariaLabel = '自定义数值';
  custom.onkeydown = (e) => {
    if (e.key === 'Enter') change(v, custom.value);
  };
  pair.append(
    custom,
    button('应用', () => change(v, custom.value)),
    button('重置', () => change(v, def(v))),
  );
  $('editor').replaceChildren(current, pair);
}
function showImage(thumb, item) {
  thumb.classList.remove('loading');
  if (item.reason) {
    thumb.textContent = item.reason;
    const button = thumb.parentElement;
    button.classList.add('disabled');
    button.disabled = !!item.blocked;
    return;
  }
  const img = el('img');
  img.alt = '';
  img.draggable = false;
  img.src = item.src;
  thumb.replaceChildren(img);
}
const nextFrame = () => new Promise((done) => requestAnimationFrame(done));
function prepareCards(v, grid, values) {
  const current = value(v),
    place = places[spot];
  const id = session,
    valid = () => session === id;
  const varsFor = { ...vars };
  delete varsFor[v.name];
  const data = params({ setvars: varsFor });
  const key = JSON.stringify([data, dark, door, v.name, spot]);
  const baseline = result;
  let frame;
  // Only visible options require textures. A serial queue also keeps display
  // previews independent of rapid category, model and paint changes.
  async function preview(thumb, k, cacheKey) {
    if (!valid()) return;
    if (cache.has(cacheKey)) return showImage(thumb, cache.get(cacheKey));
    await nextFrame();
    if (!valid()) return;
    frame ??= stage.composition(place);
    const input = { ...data, setvars: { ...varsFor, [v.name]: k }, quick: true };
    const state = +k === +current ? baseline : await api('eval', input);
    if (!valid()) return;
    const diff = changedMeshes(meta, baseline, state);
    let item;
    if (
      /doortype_/.test(norm(v.name)) &&
      v.targets.some((i) => meta.meshes[i].motion.length) &&
      !v.targets.some((i) => state.visible[i] && meta.meshes[i].motion.length)
    ) {
      item = { reason: '本车型缺少此门型', blocked: true };
    } else if (!diff.length && +k !== +current && !v.matrix) {
      item = { reason: '当前组合下外观相同' };
    } else {
      if (v.matrix) await api('preview', input);
      if (!valid()) return;
      const src = await stage.thumbnail(state, frame, v.matrix, valid);
      if (!valid() || !src) return;
      item = { src };
    }
    if (!valid()) return;
    if (item.src || item.blocked) {
      if (cache.size >= 64) cache.delete(cache.keys().next().value);
      cache.set(cacheKey, item);
    }
    showImage(thumb, item);
  }
  if (place)
    observer = new IntersectionObserver(
      (entries) => {
        for (const record of entries) {
          if (!record.isIntersecting || !valid()) continue;
          const thumb = record.target,
            k = thumb.dataset.option;
          observer.unobserve(thumb);
          thumbnails = thumbnails
            .then(() => preview(thumb, k, key + '|' + k))
            .catch((err) => {
              if (valid()) {
                showImage(thumb, { reason: '缩略图暂不可用' });
                console.warn(err);
              }
            });
        }
      },
      { root: $('items'), rootMargin: '95px' },
    );
  for (const k of values) {
    const active = +k === +current;
    const b = button('', () => change(v, k), 'choice' + (active ? ' active' : ''));
    b.ariaPressed = String(active);
    b.title = optionText(v, k);
    if (place) {
      const thumb = el('span', 'thumb loading');
      thumb.dataset.option = k;
      b.append(thumb);
      const item = cache.get(key + '|' + k);
      if (item) showImage(thumb, item);
      else observer.observe(thumb);
    }
    b.append(
      el('strong', '', optionText(v, k)),
      el('small', '', (+k === +def(v) ? '默认 · ' : '') + '值 ' + k),
    );
    if (active) {
      const check = el('span', 'tick');
      check.append(icon('check'));
      b.append(check);
    }
    grid.append(b);
  }
}
function details(v, items) {
  const near = groupNames.map((k) => meta.vars.find((o) => o.name === k)).filter(Boolean);
  $('related').hidden = near.length < 2;
  if (near.length > 1) {
    opts(
      $('nearby'),
      near,
      (x) => x.name,
      (x) => title(x) + '  ·  ' + near.length + ' 项配置',
    );
    $('nearby').value = chosen;
    $('partName').hidden = true;
  } else $('partName').hidden = false;
  $('partName').textContent = title(v);
  $('varName').textContent = v.name;
  $('varDesc').textContent = v.description || '';
  $('varDesc').hidden = !v.description;
  $('placement').hidden = !places.length;
  $('locations').hidden = places.length < 2;
  $('position').textContent = spot + 1 + ' / ' + places.length;
  const showAll = $('all').checked;
  const effOpts = !showAll && result?.options?.[v.name];
  let values = (effOpts && effOpts.length ? [...effOpts] : Object.keys(v.options));
  const curVal = value(v);
  if (!values.some((o) => +o === +curVal)) values.push(curVal);
  values.sort((a, b) => a - b);
  const grid = el('div', places.length ? 'grid' : 'plain');
  items.append(grid);
  if (!places.length) items.prepend(el('p', 'code', '此配置没有独立的可预览模型。'));
  prepareCards(v, grid, values);
  editor(v);
}
function render(scroll = false) {
  cancelCards();
  nav('categories', cat);
  nav('sides', inside ? 1 : 0);
  $('title').textContent = cats[cat];
  $('sides').hidden = $('allLabel').hidden = cat !== 3;
  $('dots').hidden = cat !== 3 || !!chosen;
  $('library').hidden = !!chosen;
  $('back').hidden = $('detail').hidden = $('editor').hidden = !chosen;
  $('hint').replaceChildren(
    icon('mouse'),
    inside
      ? chosen
        ? 'Esc 返回列表　左键原地旋转　WASD/方向键移动　滚轮缩放'
        : cat === 3 && dots
          ? '点击圆点选配　左键原地旋转　WASD/方向键移动'
          : '左键原地旋转　WASD/方向键移动　滚轮缩放'
      : chosen
        ? 'Esc 返回列表　滚轮缩放　右键平移'
        : cat === 3 && dots
          ? '点击圆点选配　拖动旋转　滚轮缩放'
          : '拖动旋转　滚轮缩放　右键平移',
  );
  $('spin').disabled = loading || inside;
  if (!meta || !result) return;
  const list = filtered(),
    changed = Object.keys(vars).length;
  const v = chosen && meta.vars.find((x) => x.name === chosen);
  $('count').textContent =
    (v ? Object.keys(v.options).length + ' 个选项' : list.length + ' 项') +
    (changed ? ' · 已改 ' + changed + ' 项' : '');
  $('reset').disabled = !changed;
  $('search').placeholder = '搜索' + cats[cat] + '或变量名';
  const items = $('items'),
    old = items.scrollTop;
  items.classList.toggle('choices', !!chosen);
  items.replaceChildren();
  if (v) details(v, items);
  else {
    if (list.length && cat === 3 && dots) {
      const prompt = el('p', 'prompt', '点击车辆圆点或从列表选择');
      prompt.prepend(icon('pin'));
      items.append(prompt);
    }
    items.append(...list.map(entry));
    if (!list.length)
      items.append(
        el(
          'p',
          'empty',
          $('search').value || $('changed').checked
            ? '没有匹配的配置项'
            : cat === 3
              ? '此视角没有可见配件，可切换视角或勾选「显示全部变量」。'
              : '此车型未提供可识别的' + cats[cat] + '选项。',
        ),
      );
  }
  items.scrollTop = scroll ? 0 : old;
  const markers = [];
  if (!chosen && cat === 3 && dots)
    for (const item of list) {
      const a = result.anchors[item.name];
      if (!a || a.inside !== inside) continue;
      if (!$('all').checked && !a.active && !Object.hasOwn(vars, item.name)) continue;
      for (const place of stage.locations(item, result)) {
        markers.push({
          name: item.name,
          tip: title(item) + ' · ' + optionText(item, value(item)),
          place,
          changed: Object.hasOwn(vars, item.name),
        });
      }
    }
  stage.markers(markers, (items, p) => select(items[0].name, items, p));
}
function updateLamp() {
  $('lamp').replaceChildren(icon('light'), ['车灯', '示宽灯', '近光灯'][light]);
  $('lamp').classList.toggle('active', !!light);
}
function bind() {
  click('back', back);
  window.addEventListener('keydown', (e) => {
    if (e.key === 'Escape' && !$('dialog').open && chosen) {
      e.preventDefault();
      back();
    }
  });
  $('nearby').onchange = () => select($('nearby').value, null, places[spot]?.p);
  click('prevPart', () => cycle(-1));
  click('nextPart', () => cycle(1));
  click('angle', () => {
    angle = (angle + 1) % 5;
    look();
  });
  click('locate', () => {
    angle = 0;
    look();
  });
  $('maker').onchange = () => {
    chooseMaker();
    load();
  };
  $('model').onchange = () => load();
  $('paint').onchange = () => repaint($('paint').value);
  for (const [k, n] of [
    ['prev', -1],
    ['next', 1],
  ])
    click(k, () =>
      repaint(meta.paints[($('paint').selectedIndex + n + meta.paints.length) % meta.paints.length].name),
    );
  Array.from($('categories').children).forEach(
    (b, i) =>
      (b.onclick = () => {
        clearSelection(true);
        cat = i;
        clearFilters();
        render();
      }),
  );
  Array.from($('views').children).forEach((b, i) => (b.onclick = () => setCam(i)));
  Array.from($('sides').children).forEach(
    (b, i) =>
      (b.onclick = () => {
        clearFilters();
        setCam(i ? 3 : 0);
      }),
  );
  for (const k of ['search', 'changed', 'all'])
    $(k).oninput = () => {
      render();
      $('items').scrollTop = 0;
    };
  click('door', () => {
    door = !door;
    stage.doors(door);
    cancelCards();
    $('door').classList.toggle('active', door);
  });
  click('lamp', async () => {
    light = (light + 1) % 3;
    updateLamp();
    await evaluate();
  });
  click('night', () => {
    dark = !dark;
    stage.night(dark);
    $('night').classList.toggle('active', dark);
    if (chosen) render();
  });
  click('focus', () => {
    $('focus').classList.toggle('active', (auto = !auto));
    if (auto && chosen) look();
  });
  click('dots', () => {
    $('dots').classList.toggle('active', (dots = !dots));
    render();
  });
  click('home', () => setCam(viewMode));
  click('spin', () => {
    if (!inside) stage.spin(!$('spin').classList.contains('active'));
  });
  click('reset', () =>
    confirm('恢复涂装默认', '清除当前 ' + Object.keys(vars).length + ' 项修改？', '恢复', () =>
      repaint(paint.name),
    ),
  );
  click('readDuty', () => syncFrom());
  click('editVar', () => editVarForm());
  click('info', () => info());
  click('presets', presets);
  click('save', () => saveForm());
  click('start', () => configureOpenOmsi());
  click('close', close);
  $('form').onsubmit = (e) => e.preventDefault();
}
const close = () => $('dialog').close();
function modal(title) {
  $('dialogTitle').textContent = title;
  $('problem').textContent = '';
  $('content').replaceChildren();
  $('actions').replaceChildren();
  if (!$('dialog').open) $('dialog').showModal();
  return $('content');
}
function field(box, name, value, tag = 'input') {
  const id = 'field' + box.children.length;
  const label = el('label', '', name);
  label.htmlFor = id;
  const input = el(tag);
  input.id = id;
  input.value = value || '';
  box.append(label, input);
  return input;
}
function action(title, fn, primary = false) {
  const b = button(
    title,
    async () => {
      b.disabled = true;
      try {
        await fn();
      } finally {
        b.disabled = false;
      }
    },
    primary ? 'primary' : '',
  );
  $('actions').append(b);
  return b;
}
function confirm(title, text, yes, fn) {
  modal(title).append(el('p', '', text));
  action('取消', close);
  action(
    yes,
    async () => {
      await fn();
      close();
    },
    true,
  );
}
function saveForm(exporting = false) {
  const box = modal(exporting ? '导出预设' : '保存预设');
  const input = field(box, '预设名称', paint.name || meta.bus.model);
  input.select();
  box.append(el('label', '', meta.bus.model + ' · ' + Object.keys(vars).length + ' 项修改'));
  action('取消', close);
  action(
    exporting ? '导出' : '保存',
    async () => {
      const name = input.value.trim();
      if (!name) throw Error('请输入预设名称');
      const save = async () => {
        const res = await api(exporting ? 'export' : 'save', params({ name }));
        if (res) {
          close();
          toast(exporting ? '已导出到 ' + res : '已保存预设 ' + name);
        }
      };
      if (!exporting && (await api('presets', params())).some((p) => norm(p.name) === norm(name)))
        confirm('替换已有预设', '已存在同名预设「' + name + '」，是否替换？', '替换', save);
      else await save();
    },
    true,
  );
}
function paintForm() {
  const box = modal('另存为独立新涂装');
  box.append(el('p', '', '在当前涂装目录新建一个 .cti 文件。复制所选贴图映射和最终变量值，遇到重名会停止。'));
  const name = field(box, '新涂装显示名', ''),
    file = field(box, '新文件名', '');
  file.placeholder = 'MyCustom.cti';
  action('取消', close);
  action(
    '新建涂装',
    async () => {
      const path = await api('newPaint', params({ name: name.value.trim(), filename: file.value.trim() }));
      close();
      await load(name.value.trim());
      toast('已创建 ' + path, 6000);
    },
    true,
  );
}
function menu(box, ...buttons) {
  const m = el('div', 'menu');
  m.append(...buttons);
  box.append(m);
}
async function importFile() {
  const item = await api('import', params());
  if (!item) return;
  const n = Object.keys(item.setvars).length;
  const match = meta.paints.some((p) => p.name === item.paint);
  confirm(
    '导入预设',
    (item.name || '未命名') +
      ' · ' +
      (item.same ? '同一车型' : '同车系不同车型') +
      '，匹配 ' +
      n +
      ' / ' +
      item.total +
      ' 项。' +
      (!match ? '未找到原涂装，将使用当前涂装。' : '') +
      '应用后将替换当前修改。',
    '应用',
    () => repaint(match ? item.paint : paint.name, item.setvars),
  );
}
async function configureOpenOmsi() {
  if (!meta) return;
  const btn = $('start');
  btn.disabled = true;
  try {
    const res = await api('configure', params());
    if (res?.status === 'updated') {
      toast('已将 openOMSI 所选车辆更新为当前配置', 5200);
    } else if (res?.status === 'busy') {
      toast('已写入配置；openOMSI 正在执行任务，完成后重启生效', 6500);
    } else {
      toast('已写入配置，正在打开 openOMSI 驾驶界面', 5200);
    }
  } finally {
    btn.disabled = loading;
  }
}
async function reloadDictionary(silent = false) {
  if (!meta || loading) return;
  const nextVars = await api('reloadDict', params());
  if (!Array.isArray(nextVars)) return;
  meta.vars = nextVars;
  await evaluate(false);
  if (!silent) toast('已重新加载变量词典');
}
function editVarForm() {
  if (!meta || !chosen) return;
  const v = meta.vars.find((x) => x.name === chosen);
  if (!v) return;
  const box = modal('编辑变量名称与说明');
  box.append(el('p', 'code', v.name));
  const labelInput = field(box, '显示名称', v.label || '');
  labelInput.placeholder = '例如：前雾灯与大灯组';
  const descInput = field(box, '功能说明', v.description || '', 'textarea');
  descInput.placeholder = '说明该变量修改的部位或效果';
  const catSel = field(box, '所属大类', '', 'select');
  opts(
    catSel,
    [
      ['', '自动识别（当前：' + cats[v.category] + '）'],
      ['引擎', '引擎'],
      ['变速箱', '变速箱'],
      ['燃料', '燃料'],
      ['配件', '配件'],
    ],
    (x) => x[0],
    (x) => x[1],
  );
  catSel.value = v.custom ? cats[v.category] : '';
  const sideSel = field(box, '配件位置（外观 / 内饰）', '', 'select');
  const curInside = result?.anchors?.[v.name]?.inside;
  opts(
    sideSel,
    [
      ['', '自动识别' + (curInside != null ? '（当前：' + (curInside ? '内饰' : '外观') + '）' : '')],
      ['外观', '外观'],
      ['内饰', '内饰'],
    ],
    (x) => x[0],
    (x) => x[1],
  );
  sideSel.value = v.side === true ? '内饰' : v.side === false ? '外观' : '';
  const scopeSel = field(box, '保存范围', '', 'select');
  opts(
    scopeSel,
    [
      ['pack', '当前车系（' + (meta.pack || meta.bus.maker) + '）'],
      ['bus', '仅当前车型（' + meta.bus.file.split('/').at(-1) + '）'],
      ['global', '全部车辆通用'],
    ],
    (x) => x[0],
    (x) => x[1],
  );
  scopeSel.value = 'pack';
  labelInput.select();
  action('取消', close);
  action('打开词典文件', async () => {
    const p = await api('openDict');
    toast('已打开 ' + p, 4500);
  });
  action(
    '保存',
    async () => {
      const nextVars = await api(
        'saveDictEntry',
        params({
          var: v.name,
          scope: scopeSel.value,
          label: labelInput.value.trim(),
          description: descInput.value.trim(),
          category: catSel.value,
          side: sideSel.value,
        }),
      );
      if (Array.isArray(nextVars)) meta.vars = nextVars;
      close();
      await evaluate(false);
      toast('已保存到变量词典');
    },
    true,
  );
}
async function presets() {
  const list = await api('presets', params()),
    box = modal('个人预设与词典');
  if (list.length) {
    const sel = field(box, '当前车型', '', 'select');
    opts(
      sel,
      list,
      (p) => p.name,
      (p) => p.name + ' · ' + (p.paint || '默认涂装'),
    );
    menu(
      box,
      button('删除', () => {
        const name = sel.value;
        confirm('删除预设', '删除「' + name + '」？', '删除', () => api('delete', params({ name })));
      }),
      button(
        '应用预设',
        async () => {
          const p = list[sel.selectedIndex];
          await repaint(p.paint, p.setvars);
          close();
          toast('已应用 ' + p.name);
        },
        'primary',
      ),
    );
  } else box.append(el('p', '', '当前车型还没有个人预设。'));
  menu(
    box,
    button('保存预设', () => saveForm()),
    button('导入 JSON', importFile),
    button('导出 JSON', () => saveForm(true)),
  );
  box.append(el('div', 'line'));
  menu(box, button('另存为独立新涂装 .cti', paintForm));
  box.append(el('div', 'line'));
  box.append(el('label', '', '变量名称与分类词典'));
  menu(
    box,
    button('打开词典文件', async () => {
      const p = await api('openDict');
      toast('已打开 ' + p, 4800);
    }),
    button('导出本车变量到词典', async () => {
      const r = await api('exportDict', params());
      if (Array.isArray(r?.vars)) meta.vars = r.vars;
      await evaluate(false);
      toast(
        r?.added ? '已新增 ' + r.added + ' 项变量到词典，可直接打开编辑' : '当前车辆的活动变量已全部在词典中',
        5200,
      );
    }),
  );
  menu(
    box,
    button('重新加载词典', async () => {
      await reloadDictionary(false);
      close();
    }),
  );
  if (conf.companion)
    menu(
      box,
      button('退出伴随模式', () => api('exit')),
    );
}
async function info(launch = false) {
  duty = await api('duty');
  const box = modal(launch ? '启动 openOMSI' : '车辆与发车信息');
  const time = duty.time ?? 720;
  box.append(
    el('p', '', meta.bus.maker + ' · ' + meta.bus.model),
    el('p', '', (paint.name || '默认涂装') + ' · ' + Object.keys(vars).length + ' 项修改'),
    el('div', 'line'),
    el('p', '', duty.map || 'maps/Grundorf/global.cfg'),
    el(
      'p',
      '',
      Math.floor(time / 60) +
        ':' +
        String(time % 60).padStart(2, '0') +
        '　车流量 ' +
        (duty.traffic ?? 30) +
        '　线路 ' +
        (duty.line || '—') +
        '　车号 ' +
        (duty.number || '—'),
    ),
  );
  if (!launch) {
    box.append(
      el('div', 'line'),
      el('p', '', meta.bus.file),
      el('p', '', meta.meshes.length + ' 个网格 · ' + meta.vars.length + ' 个变量'),
    );
    for (const s of meta.warnings.slice(0, 6)) box.append(el('p', '', s));
    const l = field(box, '电显预览线路', line),
      d = field(box, '电显预览目的地', dest);
    l.maxLength = 12;
    d.maxLength = 46;
    action(
      '更新电显',
      async () => {
        line = l.value.trim();
        dest = d.value.trim();
        close();
        await evaluate(true);
      },
      true,
    );
  } else {
    action('取消', close);
    action(
      '直接启动 openOMSI',
      async () => {
        await api('launch', params());
        close();
        toast('已发送启动命令');
      },
      true,
    );
  }
}
async function syncFrom() {
  duty = await api('duty');
  if (!fleet.some((b) => norm(b.file) === norm(duty.bus))) throw Error('启动器未选车，或本机没有对应车型');
  const apply = async () => {
    line = String(duty.line || '613');
    close();
    await chooseBus(duty.bus, duty.paint, duty.setvars);
  };
  if (Object.keys(vars).length && meta)
    confirm('读取启动器选车', '载入 ' + duty.bus.split('/').at(-1) + ' 会替换当前修改。', '载入', apply);
  else await apply();
}
async function start() {
  if (started) return;
  started = true;
  stage = await import('./stage.js');
  stage.onDoorsSettled(() => {
    if (chosen) {
      updatePlaces(
        meta.vars.find((v) => v.name === chosen),
        null,
      );
      if (auto && /doortype|door_type|ist_sst/i.test(chosen)) look();
    }
    render();
  });
  bind();
  busy('正在扫描车辆…');
  fleet = await api('scan');
  opts($('maker'), [...new Set(fleet.map((b) => b.maker))]);
  const hasBus = (f) => !!f && fleet.some((b) => norm(b.file) === norm(f));
  let lastBus = '',
    lastPaint = '';
  try {
    lastBus = localStorage.getItem('setvar_last_bus') || '';
    lastPaint = localStorage.getItem('setvar_last_paint') || '';
  } catch {}
  if (conf.bus) {
    await chooseBus(conf.bus, conf.paint || '', {});
  } else if (conf.companion && hasBus(duty.bus)) {
    await chooseBus(duty.bus, duty.paint || '', duty.setvars || {});
  } else if (hasBus(lastBus)) {
    await chooseBus(lastBus, lastPaint, {});
  } else if (hasBus(duty.bus)) {
    await chooseBus(duty.bus, duty.paint || '', duty.setvars || {});
  } else {
    await chooseBus('', '', {});
  }
}
async function boot() {
  conf = await api('boot');
  duty = conf.duty;
  revision = conf.revision;
  dictRevision = conf.dictRevision || 0;
  if (!conf.companion) await start();
  setInterval(async () => {
    const [n, r, dr] = await api('pulse');
    if (conf.companion && n !== shows) {
      shows = n;
      duty = await api('duty');
      if (!started) await start();
      else await syncFrom();
    }
    if (r !== revision) {
      revision = r;
      duty = await api('duty');
      if (
        conf.companion &&
        started &&
        !loading &&
        meta &&
        (norm(duty.bus) !== norm(meta.bus.file) || duty.paint !== paint.name)
      )
        toast('openOMSI 已换车，可点左上角「读取 openOMSI」同步');
    }
    if (dr !== dictRevision) {
      dictRevision = dr;
      if (started && !loading && meta) await reloadDictionary(true);
    }
  }, 850);
}
boot().catch((e) => busy('无法打开配置器 · ' + e, true));
