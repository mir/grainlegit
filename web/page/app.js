// The controls of the browser editor. The photo and its edit are in Rust; see ../src.
import init, { Editor } from './grainlegit.js';

const $ = (id) => document.getElementById(id);
const canvas = $('photo');
const TABS = [['looks', 'Looks'], ['lens', 'Lens'], ['film', 'Film'], ['print', 'Print'], ['adjust', 'Adjust'], ['crop', 'Crop']];

let editor, menu, state, name = 'photo';
let tab = 'looks';
let compare = false;
/// Null shows the whole photo. Otherwise the scale and the pixel in the middle.
let zoom = null;
let exporting = false;

function say(text, stays = false) {
  clearTimeout(say.timer);
  $('message').textContent = text;
  $('message').hidden = !text;
  if (text && !stays) say.timer = setTimeout(() => { $('message').hidden = true; }, 6000);
}
const fail = (error) => { console.error(error); say(error?.message ?? String(error)); };

// ---- The view

function view() {
  const ratio = devicePixelRatio || 1;
  const size = [canvas.clientWidth, canvas.clientHeight].map((v) => Math.max(1, Math.round(v * ratio)));
  const frame = state.frame;
  const room = tab === 'crop' ? 40 * ratio : 16 * ratio;
  const fit = Math.min(1, ...[0, 1].map((i) => Math.max(1, size[i] - 2 * room) / frame[i]));
  const scale = zoom ? Math.min(1, Math.max(fit, zoom.scale)) : fit;
  const center = [0, 1].map((i) => {
    const half = size[i] / scale / 2;
    let at = frame[i] / 2;
    if (zoom && frame[i] > 2 * half) at = Math.min(frame[i] - half, Math.max(half, zoom.center[i]));
    // At full size, pixels of the photo are those of the screen.
    return scale === 1 ? Math.round(at - size[i] / 2) + size[i] / 2 : at;
  });
  return { ratio, size, fit, scale, center };
}

let wanted = false, exact = false, drawing = false;

/// Draws soon. While a slider moves the grain may be approximate, and an exact frame follows.
function draw(live = false) {
  wanted = true;
  if (!live) exact = true;
  if (!drawing) loop();
}

async function loop() {
  drawing = true;
  try {
    while (wanted) {
      await new Promise(requestAnimationFrame);
      const live = !exact;
      wanted = exact = false;
      const { size, scale, center } = view();
      if (canvas.width !== size[0] || canvas.height !== size[1]) [canvas.width, canvas.height] = size;
      const rough = editor.render(...size, ...center, scale, compare, live);
      placeCrop();
      // One frame at a time, so that the picture never lags behind the slider.
      await editor.settled();
      if (rough && !wanted && !sliding) wanted = exact = true;
    }
  } catch (error) { fail(error); }
  drawing = false;
}

function zoomAt(scale, point) {
  const now = view();
  const from = [0, 1].map((i) => point[i] * now.ratio - now.size[i] / 2);
  const held = [0, 1].map((i) => now.center[i] + from[i] / now.scale);
  scale = Math.min(1, scale);
  zoom = scale <= now.fit ? null : { scale, center: [0, 1].map((i) => held[i] - from[i] / scale) };
  refreshZoom();
  draw(true);
  clearTimeout(zoomAt.timer);
  zoomAt.timer = setTimeout(() => draw(), 150);
}
function toggleZoom(point = [canvas.clientWidth / 2, canvas.clientHeight / 2]) {
  if (tab !== 'crop') zoomAt(view().scale < 1 ? 1 : 0, point);
}
const refreshZoom = () => { $('zoom').textContent = view().scale < 1 ? '100%' : 'Fit'; };

canvas.addEventListener('wheel', (event) => {
  event.preventDefault();
  if (!state || tab === 'crop') return;
  if (event.ctrlKey || !zoom) return zoomAt(view().scale * Math.exp(-event.deltaY * (event.ctrlKey ? 0.01 : 0.003)), [event.offsetX, event.offsetY]);
  const { center, scale, ratio } = view();
  zoom = { scale, center: [center[0] + event.deltaX * ratio / scale, center[1] + event.deltaY * ratio / scale] };
  draw();
}, { passive: false });
canvas.addEventListener('dblclick', (event) => state && toggleZoom([event.offsetX, event.offsetY]));
canvas.addEventListener('pointerdown', (event) => {
  if (!zoom) return;
  canvas.setPointerCapture(event.pointerId);
  const { center, scale, ratio } = view();
  const move = (now) => {
    zoom = { scale, center: [center[0] - (now.clientX - event.clientX) * ratio / scale, center[1] - (now.clientY - event.clientY) * ratio / scale] };
    draw();
  };
  canvas.addEventListener('pointermove', move);
  canvas.addEventListener('lostpointercapture', () => canvas.removeEventListener('pointermove', move), { once: true });
});
new ResizeObserver(() => state && draw()).observe(canvas);

// ---- Cropping

function placeCrop() {
  const box = $('crop');
  box.hidden = tab !== 'crop' || !state;
  if (box.hidden) return;
  const { ratio, size, scale, center } = view();
  const [left, top, width, height] = state.crop.rect;
  const place = (at, i) => ((at - center[i]) * scale + size[i] / 2) / ratio;
  Object.assign(box.style, { left: `${place(left, 0)}px`, top: `${place(top, 1)}px`, width: `${width * scale / ratio}px`, height: `${height * scale / ratio}px` });
}

$('crop').addEventListener('pointerdown', (event) => {
  event.preventDefault();
  const box = $('crop'), at = event.target.dataset.at ?? '';
  const { ratio, scale } = view();
  const [left, top, width, height] = state.crop.rect;
  const whole = state.crop.whole;
  // Any ratio but "Free" keeps the shape that the crop has.
  const shape = state.ratio ? width / height : 0;
  const clamp = (v, low, high) => Math.min(high, Math.max(low, v));
  box.setPointerCapture(event.pointerId);
  editor.begin();
  const move = (now) => {
    const dx = (now.clientX - event.clientX) * ratio / scale, dy = (now.clientY - event.clientY) * ratio / scale;
    let [l, t, r, b] = [left, top, left + width, top + height];
    if (!at) {
      l = clamp(left + dx, 0, whole[0] - width); t = clamp(top + dy, 0, whole[1] - height);
      r = l + width; b = t + height;
    } else {
      const least = 0.05 * Math.min(...whole);
      if (at.includes('w')) l = clamp(l + dx, 0, r - least);
      if (at.includes('e')) r = clamp(r + dx, l + least, whole[0]);
      if (at.includes('n')) t = clamp(t + dy, 0, b - least);
      if (at.includes('s')) b = clamp(b + dy, t + least, whole[1]);
      if (shape) {
        // The opposite side or corner stays, and the crop has to fit from there.
        const roomX = at.includes('w') ? r : at.includes('e') ? whole[0] - l : 2 * Math.min(l + width / 2, whole[0] - l - width / 2);
        const roomY = at.includes('n') ? b : at.includes('s') ? whole[1] - t : 2 * Math.min(t + height / 2, whole[1] - t - height / 2);
        let w = at === 'n' || at === 's' ? (b - t) * shape : r - l;
        w = Math.min(w, roomX, roomY * shape);
        const h = w / shape;
        if (at.includes('w')) l = r - w; else if (at.includes('e')) r = l + w; else { l = left + (width - w) / 2; r = l + w; }
        if (at.includes('n')) t = b - h; else if (at.includes('s')) b = t + h; else { t = top + (height - h) / 2; b = t + h; }
      }
    }
    editor.crop(l, t, r - l, b - t);
    state = JSON.parse(editor.state());
    placeCrop();
  };
  box.addEventListener('pointermove', move);
  box.addEventListener('lostpointercapture', () => { box.removeEventListener('pointermove', move); editor.finish(); refresh(); }, { once: true });
});

// ---- The panels

let sliding = false;

function el(tag, props = {}, ...children) {
  const { data, ...rest } = props;
  const node = Object.assign(document.createElement(tag), rest);
  Object.assign(node.dataset, data);
  node.append(...children.filter((child) => child != null));
  return node;
}
const heading = (text) => el('h2', { textContent: text });

function slider(info) {
  const input = el('input', { type: 'range', min: 0, max: 1, step: 1 / info.steps, value: info.position, data: { tool: info.tool } });
  const output = el('output', { textContent: info.text });
  const box = el('label', { className: 'slider', title: 'Double-click to reset' }, el('span', { textContent: info.title }), output, input);
  const mark = (now) => box.classList.toggle('changed', Math.abs(now.position - now.usual) > 1e-4);
  mark(info);
  const end = () => {
    if (!sliding) return;
    sliding = false;
    editor.finish();
    refresh();
  };
  input.addEventListener('input', () => {
    if (!sliding) { sliding = true; editor.begin(); }
    editor.slide(info.tool, input.valueAsNumber);
    state = JSON.parse(editor.state());
    const now = Object.values(state.sliders).flat().find((other) => other?.tool === info.tool);
    if (now) { output.textContent = now.text; mark(now); }
    draw(true);
  });
  input.addEventListener('change', end);
  input.addEventListener('pointerup', end);
  input.addEventListener('dblclick', () => { end(); editor.reset(info.tool); refresh(); });
  return box;
}

const choose = (kind, index = 0) => { editor.choose(kind, index); refresh(); };

function choices(kind, title) {
  const row = el('div', { className: 'row' }, ...menu[kind].map((text, index) => {
    const button = el('button', { textContent: text, onclick: () => choose(kind, index) });
    button.ariaPressed = String(state[kind] === index);
    return button;
  }));
  return [heading(title), row];
}

const pictures = {};
function gallery(kind) {
  const all = pictures[kind] ??= { key: null, canvases: menu[kind].map(() => el('canvas', { width: 1, height: 1 })) };
  return el('div', { className: 'pictures' }, ...menu[kind].map((text, index) => {
    const button = el('button', { onclick: () => choose(kind, index) }, all.canvases[index], text);
    button.ariaPressed = String(state[kind] === index);
    return button;
  }));
}

/// Renders the pictures of the open panel that are out of date, one after the other.
async function fill() {
  if (fill.busy) return;
  fill.busy = true;
  try {
    for (;;) {
      const kind = { looks: 'look', film: 'stock', print: 'paper' }[tab];
      if (!kind || sliding || exporting || !state) break;
      const all = pictures[kind], key = state.keys[kind];
      if (all.key !== key) { all.key = key; all.done = 0; }
      if (all.done >= all.canvases.length) break;
      const index = all.done++;
      const picture = await editor.thumbnail(kind, index);
      if (all.key === key) {
        const target = all.canvases[index];
        [target.width, target.height] = [picture.width, picture.height];
        target.getContext('2d').putImageData(new ImageData(picture.rgba(), picture.width, picture.height), 0, 0);
      }
      picture.free();
    }
  } catch (error) { fail(error); }
  fill.busy = false;
}

function panel() {
  const sliders = (list) => list.map(slider);
  const s = state.sliders;
  switch (tab) {
    case 'looks': return [s.look && slider(s.look), gallery('look')];
    case 'lens': return [el('p', { className: 'hint', textContent: 'Open the aperture towards f/1.4 to bring out the faults of old glass.' }), ...sliders(s.lens)];
    case 'film': return [heading('Stock'), gallery('stock'), ...choices('format', 'Negative'), ...(state.filter == null ? [] : choices('filter', 'Filter')),
      heading('Grain and light'), el('button', { textContent: 'Fit grain to the screen', onclick: () => choose('grain') }), ...sliders(s.film)];
    case 'print': return [heading('Paper'), gallery('paper'), ...sliders(s.print), ...(s.mount.length || state.folds != null ? [heading('Border and wear')] : []),
      ...sliders(s.mount), state.border && toggle(state.border.name, state.border.on, () => choose('border')),
      ...(state.folds == null ? [] : choices('folds', 'Folds')), ...(state.ground == null ? [] : choices('ground', 'Behind the print'))];
    case 'adjust': return sliders(s.adjust);
    default: return [...choices('ratio', 'Shape'), heading('Turn'), el('div', { className: 'row' },
      el('button', { textContent: 'Rotate', onclick: () => choose('turn') }), toggle('Flip across', state.crop.flipX, () => choose('flipX')),
      toggle('Flip down', state.crop.flipY, () => choose('flipY')), el('button', { textContent: 'Reset', onclick: () => choose('uncrop') })), ...sliders(s.crop)];
  }
}
function toggle(text, on, onclick) {
  const button = el('button', { textContent: text, onclick });
  button.className = on ? 'on' : '';
  button.ariaPressed = String(on);
  return button;
}

/// Shows the edit as it is now.
function refresh() {
  state = JSON.parse(editor.state());
  $('undo').disabled = !state.undo;
  $('redo').disabled = !state.redo;
  const box = $('panel'), scroll = box.scrollTop, focused = document.activeElement?.dataset?.tool;
  box.replaceChildren(...panel().filter(Boolean));
  box.scrollTop = scroll;
  if (focused) box.querySelector(`[data-tool="${focused}"]`)?.focus();
  for (const button of document.querySelectorAll('nav button')) button.ariaSelected = String(button.dataset.tab === tab);
  refreshZoom();
  draw();
  fill();
}

for (const [id, text] of TABS) {
  const button = el('button', { textContent: text, data: { tab: id }, onclick: () => {
    if (tab === id) return;
    if (id === 'crop' || tab === 'crop') zoom = null;
    tab = id;
    editor.show_crop(id === 'crop');
    $('panel').scrollTop = 0;
    refresh();
  } });
  button.role = 'tab';
  document.querySelector('nav').append(button);
}

// ---- Opening and saving

function pixels(source, width, height) {
  const copy = el('canvas', { width, height });
  const context = copy.getContext('2d', { willReadFrequently: true });
  if (!context) throw new Error('This photo is too large for the browser.');
  // A photo with clear parts would otherwise get black ones.
  context.fillStyle = '#fff';
  context.fillRect(0, 0, width, height);
  context.imageSmoothingQuality = 'high';
  context.drawImage(source, 0, 0, width, height);
  return new Uint8Array(context.getImageData(0, 0, width, height).data.buffer);
}

/// The same number for the same file, so that it always gets the same grain.
function seed(file) {
  let hash = 2166136261;
  for (const letter of `${file.name}/${file.size}/${file.lastModified}`) hash = Math.imul(hash ^ letter.codePointAt(0), 16777619);
  return hash >>> 0;
}

async function open(file) {
  if (!file || exporting) return;
  say('Opening…', true);
  const url = URL.createObjectURL(file);
  try {
    await ready;
    // The browser turns the photo upright, and its colours to sRGB.
    const image = new Image();
    image.src = url;
    try { await image.decode(); } catch {
      const heic = /\.hei[cf]$/i.test(file.name);
      throw new Error(heic ? 'This browser cannot open HEIC photos. Safari can, or export the photo as a JPEG first.' : 'This file is not a photo that the browser can open.');
    }
    const [width, height] = [image.naturalWidth, image.naturalHeight];
    const shrink = Math.min(1, 1600 / Math.max(width, height));
    const small = [width, height].map((side) => Math.max(1, Math.round(side * shrink)));
    editor.open(width, height, pixels(image, width, height), ...small, pixels(image, ...small), seed(file));
    name = file.name.replace(/\.[^.]+$/, '');
    zoom = null;
    tab = 'looks';
    for (const all of Object.values(pictures)) all.key = null;
    document.body.classList.remove('empty');
    refresh();
    say('');
  } catch (error) { fail(error); } finally { URL.revokeObjectURL(url); }
}

async function save() {
  if (exporting || !state) return;
  exporting = true;
  $('save').disabled = $('open').disabled = true;
  try {
    say('Developing…', true);
    const bytes = await editor.export((share) => say(share < 1 ? `Developing… ${Math.round(100 * share)}%` : 'Writing the JPEG…', true));
    const url = URL.createObjectURL(new Blob([bytes], { type: 'image/jpeg' }));
    el('a', { href: url, download: `${name}-grainlegit.jpg` }).click();
    setTimeout(() => URL.revokeObjectURL(url), 60000);
    say('Saved to your downloads.');
  } catch (error) { fail(error); }
  exporting = false;
  $('save').disabled = $('open').disabled = false;
  fill();
}

$('open').onclick = () => $('file').click();
$('file').onchange = (event) => { open(event.target.files[0]); event.target.value = ''; };
$('save').onclick = save;
$('undo').onclick = () => choose('undo');
$('redo').onclick = () => choose('redo');
$('zoom').onclick = () => toggleZoom();
const hold = (on) => { if (state && compare !== on) { compare = on; $('compare').classList.toggle('on', on); draw(); } };
$('compare').addEventListener('pointerdown', () => hold(true));
for (const type of ['pointerup', 'blur']) addEventListener(type, () => hold(false));

addEventListener('dragover', (event) => { event.preventDefault(); document.body.classList.add('dropping'); });
addEventListener('dragleave', (event) => { if (!event.relatedTarget) document.body.classList.remove('dropping'); });
addEventListener('drop', (event) => { event.preventDefault(); document.body.classList.remove('dropping'); open(event.dataTransfer.files[0]); });
addEventListener('paste', (event) => open(event.clipboardData.files[0]));
addEventListener('keydown', (event) => {
  const key = event.key.toLowerCase();
  if (event.metaKey || event.ctrlKey) {
    if (key === 'o') { event.preventDefault(); $('file').click(); }
    if (!state) return;
    if (key === 'z') { event.preventDefault(); choose(event.shiftKey ? 'redo' : 'undo'); }
    if (key === 's') { event.preventDefault(); save(); }
  } else if (state && key === 'c') hold(true);
  else if (state && key === 'z') toggleZoom();
});
addEventListener('keyup', (event) => { if (event.key.toLowerCase() === 'c') hold(false); });
addEventListener('beforeunload', (event) => { if (state?.undo) event.preventDefault(); });

const ready = (async () => {
  if (!navigator.gpu) throw new Error('This browser has no WebGPU. Use Chrome, or Safari 26 or later.');
  await init();
  menu = JSON.parse(Editor.menu());
  editor = await Editor.create(canvas);
})();
ready.catch(fail);
