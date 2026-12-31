import { validInk, type Stroke } from './noteInk';

export type NoteImageMime = 'image/png' | 'image/jpeg' | 'image/webp' | 'image/gif';
export type NoteAsset = { mime: NoteImageMime; base64: string };
/** Content-addressed native BlockSuite image payloads. No URLs are fetched. */
export type NoteAssets = Record<string, NoteAsset>;
/** Native image block id -> editable ink, independent of its raster preview. */
export type NoteInkBlocks = Record<string, Stroke[]>;

const MAX_ASSET = 8 * 1024 * 1024;
const MAX_ALL = 40 * 1024 * 1024;
const MAX_ASSETS = 64;
const object = (x: unknown): x is Record<string, unknown> =>
  Boolean(x) && typeof x === 'object' && !Array.isArray(x);
const validId = (x: string): boolean => Boolean(x) && x.length <= 128 &&
  !['__proto__', 'constructor', 'prototype'].includes(x);

/** BlockSuite sha() uses URL-safe alphabet and retained SHA-256 padding. */
export function validImageSourceId(id: unknown): id is string {
  return typeof id === 'string' && /^[A-Za-z0-9_-]{43}=$/.test(id);
}

function validMime(mime: unknown): mime is NoteImageMime {
  return mime === 'image/png' || mime === 'image/jpeg' ||
    mime === 'image/webp' || mime === 'image/gif';
}

function hasMagic(mime: NoteImageMime, binary: string): boolean {
  return mime === 'image/png'
    ? binary.startsWith('\x89PNG\r\n\x1a\n') && binary.slice(12, 16) === 'IHDR'
    : mime === 'image/jpeg'
      ? binary.startsWith('\xff\xd8\xff')
      : mime === 'image/webp'
        ? binary.startsWith('RIFF') && binary.slice(8, 12) === 'WEBP'
        : binary.startsWith('GIF87a') || binary.startsWith('GIF89a');
}

/** Reject malformed or noncanonical base64, unsupported media and oversized assets. */
function decodeAsset(value: unknown): { mime: NoteImageMime; binary: string } | null {
  if (!object(value) || Object.keys(value).length !== 2 ||
      !validMime(value.mime) || typeof value.base64 !== 'string' ||
      value.base64.length === 0 || value.base64.length > Math.ceil(MAX_ASSET / 3) * 4 ||
      value.base64.length % 4 !== 0 ||
      !/^[A-Za-z0-9+/]*={0,2}$/.test(value.base64)) return null;
  try {
    const binary = atob(value.base64);
    if (binary.length > MAX_ASSET || btoa(binary) !== value.base64 ||
        !hasMagic(value.mime, binary)) return null;
    return { mime: value.mime, binary };
  } catch { return null; }
}

export function isValidAssets(value: unknown): value is NoteAssets {
  if (!object(value) || Object.keys(value).length > MAX_ASSETS) return false;
  let total = 0;
  return Object.entries(value).every(([id, asset]) => {
    const decoded = decodeAsset(asset);
    if (!validImageSourceId(id) || !decoded) return false;
    total += decoded.binary.length;
    return total <= MAX_ALL;
  });
}

export function isValidInkBlocks(value: unknown): value is NoteInkBlocks {
  if (!object(value) || Object.keys(value).length > MAX_ASSETS) return false;
  let total = 0;
  return Object.entries(value).every(([id, strokes]) => {
    if (!validId(id) || !Array.isArray(strokes) || !validInk(strokes, 4096)) return false;
    total += strokes.reduce((n, s) => n + s.points.length, 0);
    return total <= 100_000 && strokes.every(s =>
      Object.keys(s).length === 3 &&
      Object.keys(s).every(k => k === 'tool' || k === 'width' || k === 'points'));
  });
}

export async function blobToAsset(blob: Blob): Promise<NoteAsset> {
  if (!validMime(blob.type) || blob.size === 0 || blob.size > MAX_ASSET)
    throw Error('图片格式或大小不受支持');
  const bytes = new Uint8Array(await blob.arrayBuffer());
  let binary = '';
  for (let i = 0; i < bytes.length; i += 0x8000)
    binary += String.fromCharCode(...bytes.subarray(i, i + 0x8000));
  if (!hasMagic(blob.type, binary)) throw Error('图片格式无效');
  return { mime: blob.type, base64: btoa(binary) };
}

export function assetToBlob(asset: NoteAsset): Blob {
  const decoded = decodeAsset(asset);
  if (!decoded) throw Error('图片数据无效');
  const bytes = new Uint8Array(decoded.binary.length);
  for (let i = 0; i < bytes.length; ++i) bytes[i] = decoded.binary.charCodeAt(i);
  return new Blob([bytes], { type: decoded.mime });
}
