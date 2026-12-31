// Virgo R4 A — only product asset outputs; no bundling, signing or deployment.
import { chromium } from '@playwright/test';
import { createHash } from 'node:crypto';
import { mkdir, readFile, writeFile } from 'node:fs/promises';
import { resolve, relative, dirname } from 'node:path';
import { fileURLToPath } from 'node:url';

const root = fileURLToPath(new URL('../', import.meta.url));
const desktop = 'apps/desktop';
const android = desktop + '/src-tauri/gen/android/app/src/main/res';
const source = desktop + '/icon/source';
const check = process.argv.includes('--check');
if (process.argv.slice(2).some((arg) => arg !== '--check')) throw Error('Usage: generate-brand-icons.mjs [--check]');
const palette = {light: '#f5f4f1', dark: '#182330'};
const masters = new Map(), outputs = new Map(), pngCache = new Map();
const hash = (body) => createHash('sha256').update(body).digest('hex');
const provenance = (await readFile(resolve(root, source, 'source.sha256'), 'utf8')).trimEnd().split('\n');
for (const line of provenance) {
  const match = /^(\w{64})  (virgo-r4-a-(?:light|dark)(?:-mono)?(?:-micro16)?\.svg)$/.exec(line);
  if (!match) throw Error('Invalid mother asset manifest entry');
  const svg = await readFile(resolve(root, source, match[2]), 'utf8');
  if (hash(svg) !== match[1]) throw Error('Mother asset hash drift: ' + match[2]);
  masters.set(match[2].slice(11, -4), svg.trim());
}
if (masters.size !== 8) throw Error('Expected all eight R4 A masters');
const browser = await chromium.launch({ headless: true });
try {
  const page = await browser.newPage();
  const put = (path, bytes) => outputs.set(path, Buffer.from(bytes));
  const png = async (size, { mode = 'light', mono = false, micro = false, shell = 'tile' } = {}) => {
    const key = [size, mode, mono, micro, shell].join('/');
    if (pngCache.has(key)) return pngCache.get(key);
    const svg = masters.get(mode + (mono ? '-mono' : '') + (micro ? '-micro16' : ''));
    if (!svg) throw Error('Missing master: ' + key);
    const base64 = await page.evaluate(async ({ svg, size, color, shell }) => {
      const canvas = document.createElement('canvas');
      canvas.width = canvas.height = size;
      const ctx = canvas.getContext('2d');
      ctx.fillStyle = color;
      let scale = 1;
      if (shell === 'tile' || shell === 'circle') {
        const circle = shell === 'circle';
        const inset = size * (circle ? .015 : .06);
        ctx.beginPath();
        if (circle) ctx.arc(size / 2, size / 2, size / 2 - inset, 0, 2 * Math.PI);
        else ctx.roundRect(inset, inset, size - 2 * inset, size - 2 * inset, size * .207);
        ctx.fill();
        scale = circle ? .83 : .9;
      } else if (shell === 'full' || shell === 'maskable') {
        ctx.fillRect(0, 0, size, size);
        scale = shell === 'maskable' ? .82 : .9;
      } else if (shell === 'adaptive') {
        scale = .62;
      } else if (shell !== 'none') throw Error('Unknown icon shell: ' + shell);
      const img = new Image();
      img.src = 'data:image/svg+xml;charset=utf-8,' + encodeURIComponent(svg);
      await img.decode();
      const span = size * scale;
      ctx.drawImage(img, (size - span) / 2, (size - span) / 2, span, span);
      // Check every visible pixel of the mark, not just its axis-aligned box.
      if (shell === 'adaptive' || shell === 'maskable') {
        const probe = document.createElement('canvas');
        probe.width = probe.height = size;
        const pctx = probe.getContext('2d');
        pctx.drawImage(img, (size - span) / 2, (size - span) / 2, span, span);
        const data = pctx.getImageData(0, 0, size, size).data;
        const radius = size * (shell === 'adaptive' ? 33 / 108 : .4);
        for (let y = 0; y < size; y++) for (let x = 0; x < size; x++) {
          if (data[(y * size + x) * 4 + 3] > 1 && Math.hypot(x + .5 - size / 2, y + .5 - size / 2) > radius) {
            throw Error('Mark exceeds the safe area at ' + x + ',' + y + ' (' + size + 'px)');
          }
        }
      }
      return canvas.toDataURL('image/png').split(',')[1];
    }, { svg, size, color: palette[mode], shell });
    const bytes = Buffer.from(base64, 'base64');
    pngCache.set(key, bytes);
    return bytes;
  };
  // Owner selected the deployed light ICO and its R4-A source as the sole
  // appearance. Preserve exact approved exports; only render sizes/shells that
  // do not already exist in that approved asset set.
  for (const [path, size, micro, shell, expected] of [
    ['apps/desktop/icon/icon-light-1024.png', 1024, false, 'tile', 'd7b88cdeff64717c31098f66e1b720d6e0ab4db54437089d34f93a5e84c0111d'],
    ['apps/desktop/public/brand-mark-light.png', 44, true, 'tile', '5c11d912c6f3f9490b33434f618052e92a7bac615320b51daf454f6cd83034ec'],
    ['web/public/brand-mark-light.png', 84, false, 'tile', '9137ef11354ad12dfc58ef187ef5807823a161d8a018e27100445481e6b143a9'],
    ['web/public/favicon.png', 16, true, 'tile', 'f871d984be8c2bbc69fd486ac203ea4921d8d2df9ae973338495016794b4ab18'],
  ]) {
    const bytes = await readFile(resolve(root, path));
    if (hash(bytes) !== expected) throw Error('Approved raster changed: ' + path);
    pngCache.set([size, 'light', false, micro, shell].join('/'), bytes);
  }
  const approvedIco = await readFile(resolve(root, 'web/public/favicon.ico'));
  if (hash(approvedIco) !== '7a7e0a3a9f6dc111ed7e4f558d51f3eae4f23147885dd986b0575a4dcf13d68d') throw Error('Approved live ICO changed');
  for (let i = 0; i < approvedIco.readUInt16LE(4); i++) {
    const pos = 6 + 16 * i, size = approvedIco[pos] || 256;
    const offset = approvedIco.readUInt32LE(pos + 12), length = approvedIco.readUInt32LE(pos + 8);
    pngCache.set([size, 'light', false, size <= 24, 'tile'].join('/'), approvedIco.subarray(offset, offset + length));
  }
  const putPng = async (path, size, opts) => put(path, await png(size, opts));
  const ico = async (sizes, mode) => {
    const header = Buffer.alloc(6 + sizes.length * 16);
    header.writeUInt16LE(1, 2);
    header.writeUInt16LE(sizes.length, 4);
    const frames = [];
    let next = header.length;
    for (const [i, n] of sizes.entries()) {
      const bytes = await png(n, { mode, micro: n <= 24 });
      const pos = 6 + i * 16;
      header[pos] = header[pos + 1] = n === 256 ? 0 : n;
      header.writeUInt16LE(1, pos + 4);
      header.writeUInt16LE(32, pos + 6);
      header.writeUInt32LE(bytes.length, pos + 8);
      header.writeUInt32LE(next, pos + 12);
      next += bytes.length;
      frames.push(bytes);
    }
    return Buffer.concat([header, ...frames]);
  };
  const icns = async () => {
    const entries = [['icp4', 16], ['icp5', 32], ['icp6', 64], ['ic07', 128], ['ic08', 256], ['ic09', 512], ['ic10', 1024],
      ['ic11', 32], ['ic12', 64], ['ic13', 256], ['ic14', 512]];
    const frames = [];
    for (const [kind, n] of entries) {
      const frame = await png(n, { micro: kind === 'icp4' || kind === 'ic11' });
      const chunk = Buffer.alloc(8);
      chunk.write(kind, 'ascii');
      chunk.writeUInt32BE(8 + frame.length, 4);
      frames.push(chunk, frame);
    }
    const head = Buffer.alloc(8);
    head.write('icns', 'ascii');
    head.writeUInt32BE(8 + frames.reduce((sum, b) => sum + b.length, 0), 4);
    return Buffer.concat([head, ...frames]);
  };
  for (const mode of ['light', 'dark']) {
    await putPng(desktop + '/icon/icon-' + mode + '-1024.png', 1024, { mode: 'light' });
    await putPng(desktop + '/public/brand-mark-' + mode + '.png', 44, { mode: 'light', micro: true });
    await putPng('web/public/brand-mark-' + mode + '.png', 84, { mode: 'light' });
    for (const dir of [desktop + '/public', 'web/public']) {
      await putPng(dir + '/favicon-' + mode + '.png', 16, { mode: 'light', micro: true });
    }
  }
  for (const dir of [desktop + '/public', 'web/public']) {
    await putPng(dir + '/favicon.png', 16, { mode: 'light', micro: true });
  }
  put('web/public/favicon.ico', await ico([16, 32, 48], 'light'));
  await putPng('web/public/favicon-512.png', 512);
  await putPng('web/public/apple-touch-icon.png', 180, { shell: 'full' });
  await putPng(desktop + '/public/icon-192.png', 192);
  await putPng(desktop + '/public/icon-512.png', 512);
  await putPng(desktop + '/public/icon-maskable-512.png', 512, { shell: 'maskable' });
  await putPng(desktop + '/public/apple-touch-icon.png', 180, { shell: 'full' });
  const bundle = desktop + '/src-tauri/icons/';
  await putPng(desktop + '/icon/icon-1024.png', 1024); // compatibility entry aliases the default appearance
  for (const [name, size] of Object.entries({ '32x32': 32, '128x128': 128, '128x128@2x': 256, icon: 512 })) {
    await putPng(bundle + name + '.png', size);
  }
  put(bundle + 'icon.icns', await icns());
  put(bundle + 'icon.ico', await ico([16, 24, 32, 48, 64, 128, 256], 'light'));

  const ns = 'xmlns:android="http://schemas.android.com/apk/res/android"';
  const xml = (body) => '<?xml version="1.0" encoding="utf-8"?>\n<!-- Generated from Virgo R4 A; see scripts/generate-brand-icons.mjs. -->\n' + body + '\n';
  put(android + '/drawable/ic_launcher_background.xml', xml(`<vector ${ns}
    android:width="108dp" android:height="108dp" android:viewportWidth="108" android:viewportHeight="108">
    <path android:fillColor="${palette.light}" android:pathData="M0,0H108V108H0Z" />
</vector>`));
  const mono = masters.get('light-mono');
  const paths = [...mono.matchAll(/<path d="([^"]+)" fill="none" stroke="(#[0-9a-f]{6})" stroke-width="([\d.]+)" stroke-linecap="round" stroke-linejoin="round"\s*\/>/g)];
  if (paths.length !== 4 || new Set(paths.map(([, , stroke]) => stroke)).size !== 1) throw Error('Unexpected Android mono source');
  put(android + '/drawable-v24/ic_launcher_foreground.xml', xml(`<vector ${ns}
    android:width="108dp" android:height="108dp" android:viewportWidth="108" android:viewportHeight="108">
    <group android:scaleX="0.6696" android:scaleY="0.6696" android:translateX="20.52" android:translateY="20.52">
${paths.map(([, d, color, width]) => `        <path android:pathData="${d}" android:fillColor="#00000000" android:strokeColor="${color}" android:strokeWidth="${width}" android:strokeLineCap="round" android:strokeLineJoin="round" />`).join('\n')}
    </group>
</vector>`));
  for (const level of [26, 33]) {
    const payload = xml(`<adaptive-icon ${ns}>
    <background android:drawable="@drawable/ic_launcher_background" />
    <foreground android:drawable="@mipmap/ic_launcher_foreground" />${level === 33 ? '\n    <monochrome android:drawable="@drawable/ic_launcher_foreground" />' : ''}
</adaptive-icon>`);
    for (const name of ['ic_launcher', 'ic_launcher_round']) put(android + '/mipmap-anydpi-v' + level + '/' + name + '.xml', payload);
  }
  for (const [dpi, factor] of Object.entries({ mdpi: 1, hdpi: 1.5, xhdpi: 2, xxhdpi: 3, xxxhdpi: 4 })) {
    const dir = android + '/mipmap-' + dpi + '/';
    await putPng(dir + 'ic_launcher.png', 48 * factor);
    await putPng(dir + 'ic_launcher_round.png', 48 * factor, { shell: 'circle' });
    await putPng(dir + 'ic_launcher_foreground.png', 108 * factor, { shell: 'adaptive' });
  }
  const mismatches = [];
  for (const [path, bytes] of outputs) {
    const full = resolve(root, path);
    if (check) {
      const disk = await readFile(full).catch((err) => { if (err.code === 'ENOENT') return null; throw err; });
      if (!disk?.equals(bytes)) mismatches.push(relative(root, full));
    } else {
      const disk = await readFile(full).catch((err) => { if (err.code === 'ENOENT') return null; throw err; });
      if (!disk?.equals(bytes)) {
        await mkdir(dirname(full), { recursive: true });
        await writeFile(full, bytes);
      }
    }
  }
  if (mismatches.length) throw Error('Generated assets differ:\n' + mismatches.join('\n'));
  console.log(`Virgo R4 A: ${masters.size} source hashes OK; ${outputs.size} ${check ? 'byte-identical outputs' : 'outputs generated'}; Android/PWA safe-area checks passed`);
} finally {
  await browser.close();
}
