//! Knowledge documents client (Phase 3). Mirrors `lib/workspace.ts`.
//!
//! The Rust index never moves or rewrites files; the reading view is rendered
//! fresh from disk on every open. The mock keeps the same contract so E2E can
//! exercise suggestion → confirm → read without a filesystem.

import { confirmAction } from '../components/ActionDialog';
import { invoke } from '@tauri-apps/api/core';
import { isTauriRuntime } from './workspace';

export const LOGICAL_TYPES = [
  'general',
  'brief',
  'tasks',
  'progress',
  'architecture',
  'environment',
  'runbook',
  'agent_instructions',
  'decision',
  'implementation',
  'reference',
] as const;

export type LogicalType = (typeof LOGICAL_TYPES)[number];

export const LOGICAL_TYPE_LABELS: Record<LogicalType, string> = {
  general: '未分类',
  brief: '项目简介',
  tasks: '任务',
  progress: '进度',
  architecture: '架构',
  environment: '环境',
  runbook: '运行手册',
  agent_instructions: 'Agent 规则',
  decision: '决策',
  implementation: '实施方案',
  reference: '参考资料',
};

export interface KnowledgeDocument {
  id: string;
  project_id: string;
  relative_path: string;
  logical_type: LogicalType;
  title: string;
  classification_source: 'suggested' | 'confirmed';
  modified_at: number;
  indexed_at: number;
  tombstone: boolean;
}

export interface KnowledgeScanReport {
  scanned: number;
  indexed: number;
  unchanged: number;
  tombstoned: number;
  documents: KnowledgeDocument[];
}

export type KnowledgeLineEnding = 'lf' | 'crlf' | 'mixed';

export interface KnowledgeDocumentContent extends KnowledgeDocument {
  content_html: string;
  /** File text as stored (line endings preserved, BOM removed). */
  content: string;
  /** CAS token: hash of the bytes on disk, returned verbatim on save. */
  base_hash: string;
  line_ending: KnowledgeLineEnding;
  bom: boolean;
  editable: boolean;
  read_only_reason: string | null;
  frontmatter_present: boolean;
  frontmatter: KnowledgeFrontmatterField[];
}

export interface KnowledgeFrontmatterField {
  key: string;
  value: string;
  value_kind: 'scalar' | 'sequence' | 'mapping' | 'block' | 'complex';
  editable: boolean;
  read_only_reason: string | null;
}

export interface KnowledgeFrontmatterEdit {
  key: string;
  value: string;
}

export interface KnowledgeSaveResult {
  document: KnowledgeDocument;
  history_version: number | null;
  indexed: boolean;
}

export interface KnowledgeHistoryEntry {
  version: number;
  at: string;
  relative_path: string;
  op: 'knowledge-edit' | 'knowledge-frontmatter' | 'knowledge-restore';
  bytes: number;
  blob: string;
}

export type KnowledgeWriteError =
  | { kind: 'conflict'; message: string }
  | { kind: 'read_only'; message: string; reason: string }
  | { kind: 'too_large'; message: string; limit: number }
  | { kind: 'invalid_utf8'; message: string }
  | { kind: 'locked'; message: string }
  | { kind: 'not_found'; message: string }
  | { kind: 'io'; message: string };

export interface KnowledgeDiffHunk {
  left_line: number | null;
  right_line: number | null;
  kind: 'context' | 'added' | 'removed';
  text: string;
}

export interface KnowledgeDiff {
  hunks: KnowledgeDiffHunk[];
  added: number;
  removed: number;
}

export interface KnowledgeSearchHit {
  document: KnowledgeDocument;
  snippet: string;
}

async function call<T>(command: string, args?: Record<string, unknown>): Promise<T> {
  return invoke<T>(command, args);
}

/**
 * Cross-component guard for the open editor buffer. Document and project
 * switching happen outside the panel (list handlers, workspace view), so the
 * dirty flag lives here instead of in React state that unmounts with the panel.
 */
let dirtyDocumentPath: string | null = null;

export function setKnowledgeDirty(documentPath: string | null): void {
  dirtyDocumentPath = documentPath;
}

/** Returns true when the caller may proceed; false when the user kept editing. */
export async function confirmDiscardKnowledgeChanges(): Promise<boolean> {
  if (!dirtyDocumentPath) return true;
  const path = dirtyDocumentPath;
  return Boolean(await confirmAction('丢弃未保存的修改？', `「${path}」将保留上次保存的内容。`, '丢弃修改')) && path === dirtyDocumentPath;
}

// ── Mock state ──────────────────────────────────────────────────────────────

interface MockFile {
  relative_path: string;
  markdown: string;
  confirmed_type: LogicalType | null;
}

interface MockSnapshot {
  version: number;
  at: string;
  relative_path: string;
  op: 'knowledge-edit' | 'knowledge-frontmatter' | 'knowledge-restore';
  content: string;
}

const mockFilesByProject: Record<string, MockFile[]> = {};
/** Restore points keyed by document id, mirroring the project-scoped store. */
const mockHistory: Record<string, MockSnapshot[]> = {};
let mockSequence = 1;

/** 53-bit string hash; deterministic in every browser the mock runs in. */
function mockHash(text: string): string {
  let h1 = 0xdeadbeef;
  let h2 = 0x41c6ce57;
  for (let index = 0; index < text.length; index += 1) {
    const code = text.charCodeAt(index);
    h1 = Math.imul(h1 ^ code, 2654435761);
    h2 = Math.imul(h2 ^ code, 1597334677);
  }
  h1 = Math.imul(h1 ^ (h1 >>> 16), 2246822507) ^ Math.imul(h2 ^ (h2 >>> 13), 3266489909);
  h2 = Math.imul(h2 ^ (h2 >>> 16), 2246822507) ^ Math.imul(h1 ^ (h1 >>> 13), 3266489909);
  return `${(h2 >>> 0).toString(16).padStart(8, '0')}${(h1 >>> 0).toString(16).padStart(8, '0')}`;
}

interface MockFormat {
  bom: boolean;
  lineEnding: KnowledgeLineEnding;
}

function mockFormat(markdown: string): MockFormat {
  const bom = markdown.startsWith('\uFEFF');
  const body = bom ? markdown.slice(1) : markdown;
  const crlf = (body.match(/\r\n/g) ?? []).length;
  const loneCr = (body.match(/\r/g) ?? []).length - crlf;
  const loneLf = (body.match(/\n/g) ?? []).length - crlf;
  const lineEnding: KnowledgeLineEnding =
    loneCr > 0 || (crlf > 0 && loneLf > 0) ? 'mixed' : crlf > 0 ? 'crlf' : 'lf';
  return { bom, lineEnding };
}

function mockApply(format: MockFormat, content: string): string {
  const body = format.bom ? content.replace(/^\uFEFF/, '') : content;
  const unified = body.replace(/\r\n/g, '\n').replace(/\r/g, '\n');
  const converted = format.lineEnding === 'crlf' ? unified.replace(/\n/g, '\r\n') : unified;
  return format.bom ? `\uFEFF${converted}` : converted;
}

type MockFrontmatterStyle = 'plain' | 'double' | 'single' | 'empty';

interface MockFrontmatterField extends KnowledgeFrontmatterField {
  start: number;
  end: number;
  style: MockFrontmatterStyle;
  trailing_space: boolean;
}

interface MockFrontmatterResult {
  present: boolean;
  fields: MockFrontmatterField[];
  body_start: number;
}

const MOCK_KNOWN_KEYS = ['name', 'description', 'tags'];

function mockStripLineEnding(line: string): string {
  return line.endsWith('\r') ? line.slice(0, -1) : line;
}

function mockCommentStart(text: string): number {
  for (let index = 0; index < text.length; index += 1) {
    if (text[index] === '#' && (index === 0 || text[index - 1] === ' ' || text[index - 1] === '\t')) {
      return index;
    }
  }
  return -1;
}

function mockScanDouble(text: string): { end: number; value: string } | null {
  let value = '';
  for (let index = 1; index < text.length; index += 1) {
    const ch = text[index];
    if (ch === '"') return { end: index + 1, value };
    if (ch === '\\') {
      const next = text[index + 1];
      if (next === undefined) return null;
      if (next === 'n') value += '\n';
      else if (next === 't') value += '\t';
      else if (next === 'r') value += '\r';
      else if (next === '"') value += '"';
      else if (next === '\\') value += '\\';
      else value += `\\${next}`;
      index += 1;
    } else {
      value += ch;
    }
  }
  return null;
}

function mockScanSingle(text: string): { end: number; value: string } | null {
  let value = '';
  for (let index = 1; index < text.length; index += 1) {
    if (text[index] === "'") {
      if (text[index + 1] === "'") {
        value += "'";
        index += 1;
      } else {
        return { end: index + 1, value };
      }
    } else {
      value += text[index];
    }
  }
  return null;
}

function mockParseFrontmatter(markdown: string): MockFrontmatterResult {
  const bom = markdown.startsWith('\uFEFF') ? 1 : 0;
  const body = markdown.slice(bom);
  const lines = body.split('\n');
  if (lines.length === 0 || mockStripLineEnding(lines[0]) !== '---') {
    return { present: false, fields: [], body_start: 0 };
  }
  const starts: number[] = [];
  let position = 0;
  for (const line of lines) {
    starts.push(position);
    position += line.length + 1;
  }
  let closer = -1;
  for (let index = 1; index < lines.length; index += 1) {
    const text = mockStripLineEnding(lines[index]);
    if (text === '---' || text === '...') {
      closer = index;
      break;
    }
  }
  if (closer < 0) return { present: false, fields: [], body_start: 0 };

  const bodyStart = Math.min(markdown.length, bom + starts[closer] + lines[closer].length + 1);
  const fields: MockFrontmatterField[] = [];
  const seen = new Set<string>();
  for (let index = 1; index < closer; index += 1) {
    const content = mockStripLineEnding(lines[index]);
    if (!content || content.startsWith('#') || content.startsWith(' ') || content.startsWith('\t')) continue;
    const colon = content.indexOf(':');
    if (colon <= 0) continue;
    const key = content.slice(0, colon);
    if (!/^[A-Za-z0-9_.-]+$/.test(key) || !MOCK_KNOWN_KEYS.includes(key) || seen.has(key)) continue;
    seen.add(key);

    const afterColon = bom + starts[index] + colon + 1;
    const rest = content.slice(colon + 1);
    const trimmed = rest.replace(/^[ \t]+/, '');
    const lead = rest.length - trimmed.length;
    const first = trimmed[0];
    const base = {
      key,
      value: '',
      value_kind: 'scalar' as const,
      editable: true,
      read_only_reason: null,
      trailing_space: false,
      style: 'plain' as MockFrontmatterStyle,
    };
    if (first === undefined) {
      fields.push({ ...base, style: 'empty', start: afterColon, end: afterColon + rest.length });
    } else if (first === '#') {
      fields.push({ ...base, style: 'empty', start: afterColon, end: afterColon + lead, trailing_space: true });
    } else if (first === '[') {
      fields.push({ ...base, value_kind: 'sequence', editable: false, read_only_reason: 'sequence 值请用源码编辑', start: afterColon, end: afterColon });
    } else if (first === '{') {
      fields.push({ ...base, value_kind: 'mapping', editable: false, read_only_reason: 'mapping 值请用源码编辑', start: afterColon, end: afterColon });
    } else if (first === '|' || first === '>') {
      fields.push({ ...base, value_kind: 'block', editable: false, read_only_reason: 'block 值请用源码编辑', start: afterColon, end: afterColon });
    } else if (first === '&' || first === '*' || first === '!') {
      fields.push({
        ...base,
        value_kind: 'complex',
        editable: false,
        read_only_reason: '锚点 / 别名 / 标签请用源码编辑',
        start: afterColon,
        end: afterColon,
      });
    } else if (first === '"') {
      const scanned = mockScanDouble(trimmed);
      fields.push(
        scanned
          ? { ...base, value: scanned.value, style: 'double', start: afterColon, end: afterColon + lead + scanned.end }
          : { ...base, editable: false, read_only_reason: '未闭合的双引号', start: afterColon, end: afterColon },
      );
    } else if (first === "'") {
      const scanned = mockScanSingle(trimmed);
      fields.push(
        scanned
          ? { ...base, value: scanned.value, style: 'single', start: afterColon, end: afterColon + lead + scanned.end }
          : { ...base, editable: false, read_only_reason: '未闭合的单引号', start: afterColon, end: afterColon },
      );
    } else {
      const comment = mockCommentStart(trimmed);
      const end = comment < 0 ? trimmed.length : comment;
      fields.push({
        ...base,
        value: trimmed.slice(0, end).replace(/[ \t]+$/, ''),
        style: 'plain',
        start: afterColon,
        end: afterColon + lead + end,
        trailing_space: comment >= 0,
      });
    }
  }
  return { present: true, fields, body_start: bodyStart };
}

function mockEscapeDouble(value: string): string {
  return value
    .replace(/\\/g, '\\\\')
    .replace(/"/g, '\\"')
    .replace(/\n/g, '\\n')
    .replace(/\r/g, '\\r')
    .replace(/\t/g, '\\t');
}

function mockPlainSafe(value: string): boolean {
  if (!value || value.trim() !== value) return false;
  if (/[\n\r\t]/.test(value) || value.includes(': ') || value.includes(' #') || value.endsWith(':')) {
    return false;
  }
  if ('-?:,[]{}#&*!|>\'"%@`'.includes(value[0]!)) return false;
  if (['null', '~', 'true', 'false', 'yes', 'no', 'on', 'off'].includes(value.toLowerCase())) return false;
  return Number.isNaN(Number(value));
}

function mockFormatFrontmatterValue(
  value: string,
  style: MockFrontmatterStyle,
  trailingSpace: boolean,
): string {
  const trailing = trailingSpace ? ' ' : '';
  if (!value) return ` ${trailing}`;
  const formatted =
    style === 'double'
      ? `"${mockEscapeDouble(value)}"`
      : style === 'single'
        ? `'${value.replace(/'/g, "''")}'`
        : mockPlainSafe(value)
          ? value
          : `"${mockEscapeDouble(value)}"`;
  return ` ${formatted}${trailing}`;
}

function mockApplyFrontmatter(markdown: string, edits: KnowledgeFrontmatterEdit[]): string {
  const parsed = mockParseFrontmatter(markdown);
  const replacements: Array<{ start: number; end: number; text: string }> = [];
  const seen = new Set<string>();
  for (const edit of edits) {
    if (seen.has(edit.key)) {
      mockWriteError('read_only', `frontmatter 字段重复: ${edit.key}`, { reason: '重复字段' });
    }
    seen.add(edit.key);
    const field = parsed.fields.find((candidate) => candidate.key === edit.key);
    if (!field || !field.editable) {
      mockWriteError('read_only', `frontmatter 字段不可编辑: ${edit.key}`, {
        reason: field?.read_only_reason ?? '复杂结构',
      });
    }
    if (field.value === edit.value) continue;
    replacements.push({
      start: field.start,
      end: field.end,
      text: mockFormatFrontmatterValue(edit.value, field.style, field.trailing_space),
    });
  }
  replacements.sort((left, right) => left.start - right.start);
  let output = markdown;
  for (const replacement of [...replacements].reverse()) {
    output = output.slice(0, replacement.start) + replacement.text + output.slice(replacement.end);
  }
  return output;
}

function mockFind(documentId: string): { projectId: string; file: MockFile } | null {
  for (const [projectId, files] of Object.entries(mockFilesByProject)) {
    const file = files.find((candidate) => `kdoc-${candidate.relative_path}` === documentId);
    if (file) return { projectId, file };
  }
  return null;
}

declare global {
  interface Window {
    /**
     * Mock-only hook used by Playwright to simulate an edit made outside the
     * app (another editor, an agent). Never defined in a Tauri runtime.
     */
    __virgoKnowledgeTest?: {
      overwrite(documentId: string, markdown: string): boolean;
    };
  }
}

if (typeof window !== 'undefined' && !isTauriRuntime()) {
  window.__virgoKnowledgeTest = {
    overwrite(documentId, markdown) {
      const found = mockFind(documentId);
      if (!found) return false;
      found.file.markdown = markdown;
      return true;
    },
  };
}

function mockWriteError(kind: string, message: string, extra: Record<string, unknown> = {}): never {
  throw { kind, message, ...extra };
}

function mockRenderedContent(file: MockFile): Omit<KnowledgeDocumentContent, keyof KnowledgeDocument> {
  const format = mockFormat(file.markdown);
  const readOnlyReason =
    format.lineEnding === 'mixed' ? '混合行尾（v1 仅支持纯 LF 或纯 CRLF）' : null;
  const frontmatter = mockParseFrontmatter(file.markdown);
  return {
    content_html: mockRender(file.markdown.slice(frontmatter.body_start)),
    content: file.markdown.startsWith('\uFEFF') ? file.markdown.slice(1) : file.markdown,
    base_hash: mockHash(file.markdown),
    line_ending: format.lineEnding,
    bom: format.bom,
    editable: readOnlyReason === null,
    read_only_reason: readOnlyReason,
    frontmatter_present: frontmatter.present,
    frontmatter: frontmatter.fields.map(
      ({ key, value, value_kind, editable, read_only_reason }) => ({
        key,
        value,
        value_kind,
        editable,
        read_only_reason,
      }),
    ),
  };
}

function mockRecord(documentId: string, file: MockFile, op: MockSnapshot['op']): number {
  const history = (mockHistory[documentId] ??= []);
  const version = history.length + 1;
  history.push({
    version,
    at: new Date().toISOString(),
    relative_path: file.relative_path,
    op,
    content: file.markdown,
  });
  return version;
}

/** Minimal LCS line diff, mirroring `history::diff_lines` on the Rust side. */
function mockDiff(before: string, after: string): KnowledgeDiff {
  const left = before.split('\n');
  const right = after.split('\n');
  const table: number[][] = Array.from({ length: left.length + 1 }, () =>
    new Array<number>(right.length + 1).fill(0),
  );
  for (let i = left.length - 1; i >= 0; i -= 1) {
    for (let j = right.length - 1; j >= 0; j -= 1) {
      table[i][j] = left[i] === right[j] ? table[i + 1][j + 1] + 1 : Math.max(table[i + 1][j], table[i][j + 1]);
    }
  }
  const hunks: KnowledgeDiffHunk[] = [];
  let i = 0;
  let j = 0;
  while (i < left.length && j < right.length) {
    if (left[i] === right[j]) {
      hunks.push({ left_line: i + 1, right_line: j + 1, kind: 'context', text: left[i] });
      i += 1;
      j += 1;
    } else if (table[i + 1][j] >= table[i][j + 1]) {
      hunks.push({ left_line: i + 1, right_line: null, kind: 'removed', text: left[i] });
      i += 1;
    } else {
      hunks.push({ left_line: null, right_line: j + 1, kind: 'added', text: right[j] });
      j += 1;
    }
  }
  while (i < left.length) {
    hunks.push({ left_line: i + 1, right_line: null, kind: 'removed', text: left[i] });
    i += 1;
  }
  while (j < right.length) {
    hunks.push({ left_line: null, right_line: j + 1, kind: 'added', text: right[j] });
    j += 1;
  }
  return {
    hunks,
    added: hunks.filter((hunk) => hunk.kind === 'added').length,
    removed: hunks.filter((hunk) => hunk.kind === 'removed').length,
  };
}

function mockSuggest(relativePath: string): LogicalType {
  const lower = relativePath.toLowerCase();
  const stem = lower.split('/').pop()!.replace(/\.md$/, '');
  if (stem === 'todo' || stem === 'tasks') return 'tasks';
  if (stem === 'readme' || stem === 'project') return 'brief';
  if (stem === 'changelog' || stem === 'progress') return 'progress';
  if (lower.includes('adr') || lower.includes('decision')) return 'decision';
  if (lower.includes('architecture')) return 'architecture';
  return 'general';
}

function mockTitle(markdown: string, relativePath: string): string {
  const heading = markdown.split('\n').map((line) => line.trim()).find((line) => line.startsWith('# '));
  return heading ? heading.slice(2).trim() : relativePath;
}

function mockDocument(projectId: string, file: MockFile): KnowledgeDocument {
  const suggested = mockSuggest(file.relative_path);
  return {
    id: `kdoc-${file.relative_path}`,
    project_id: projectId,
    relative_path: file.relative_path,
    logical_type: file.confirmed_type ?? suggested,
    title: mockTitle(file.markdown, file.relative_path),
    classification_source: file.confirmed_type ? 'confirmed' : 'suggested',
    modified_at: Date.now(),
    indexed_at: Date.now(),
    tombstone: false,
  };
}

function escapeHtml(text: string): string {
  return text.replace(/&/g, '&amp;').replace(/</g, '&lt;').replace(/>/g, '&gt;');
}

/** Minimal Markdown → HTML for the mock: headings, bold, lists, code fences. */
function mockRender(markdown: string): string {
  const lines = markdown.split('\n');
  const out: string[] = [];
  let inCode = false;
  for (const line of lines) {
    if (line.startsWith('```')) {
      out.push(inCode ? '</code></pre>' : '<pre><code>');
      inCode = !inCode;
      continue;
    }
    if (inCode) {
      out.push(escapeHtml(line));
      continue;
    }
    const heading = /^(#{1,6}) (.*)$/.exec(line);
    if (heading) {
      const level = heading[1].length;
      out.push(`<h${level}>${escapeHtml(heading[2])}</h${level}>`);
    } else if (/^\s*[-*] /.test(line)) {
      out.push(`<ul><li>${escapeHtml(line.replace(/^\s*[-*] /, ''))}</li></ul>`);
    } else if (line.trim() === '') {
      out.push('');
    } else {
      out.push(`<p>${escapeHtml(line).replace(/\*\*(.+?)\*\*/g, '<strong>$1</strong>')}</p>`);
    }
  }
  return out.join('\n');
}

export function seedKnowledgeMock(projectId: string, files: Array<{ path: string; markdown: string }>): void {
  mockFilesByProject[projectId] = files.map((file) => ({
    relative_path: file.path,
    markdown: file.markdown,
    confirmed_type: null,
  }));
}

export function resetKnowledgeMock(): void {
  for (const key of Object.keys(mockFilesByProject)) delete mockFilesByProject[key];
  mockSequence = 1;
}

export const knowledge = {
  async search(projectId: string, query: string): Promise<KnowledgeSearchHit[]> {
    if (isTauriRuntime()) return call<KnowledgeSearchHit[]>('knowledge_search', { projectId, query });
    const trimmed = query.trim();
    if (!trimmed) return [];
    const files = mockFilesByProject[projectId] ?? [];
    return files
      .filter((file) => file.markdown.includes(trimmed) || file.relative_path.includes(trimmed))
      .slice(0, 20)
      .map((file) => {
        const index = file.markdown.indexOf(trimmed);
        const start = Math.max(0, index - 24);
        const fragment = file.markdown.slice(start, index + trimmed.length + 24).replace(/\s+/g, ' ').trim();
        return {
          document: mockDocument(projectId, file),
          snippet: fragment.replace(trimmed, `【${trimmed}】`),
        };
      });
  },

  async scan(projectId: string): Promise<KnowledgeScanReport> {
    if (isTauriRuntime()) return call<KnowledgeScanReport>('knowledge_scan', { projectId });
    // Browser mock: seed a small demo corpus so the E2E can drive the flow
    // without a filesystem. Real projects always come from a real scan.
    const files = (mockFilesByProject[projectId] ??= [
      {
        relative_path: 'README.md',
        markdown:
          '---\nname: demo\ndescription: 演示项目说明\ntags: [demo, e2e]\n---\n# 演示项目\n\n目标与范围。\n',
        confirmed_type: null,
      },
      { relative_path: 'docs/adr/0003-storage.md', markdown: '# ADR 3 选择 SQLite\n\n背景与后果。\n', confirmed_type: null },
      { relative_path: 'docs/notes.md', markdown: '# 随手记\n\n待整理。\n', confirmed_type: null },
    ]);
    return {
      scanned: files.length,
      indexed: files.length,
      unchanged: 0,
      tombstoned: 0,
      documents: files.map((file) => mockDocument(projectId, file)),
    };
  },

  async list(projectId: string): Promise<KnowledgeDocument[]> {
    if (isTauriRuntime()) return call<KnowledgeDocument[]>('knowledge_list', { projectId });
    const files = mockFilesByProject[projectId];
    return files ? files.map((file) => mockDocument(projectId, file)) : [];
  },

  async confirm(documentId: string, logicalType: LogicalType): Promise<KnowledgeDocument> {
    if (isTauriRuntime()) return call<KnowledgeDocument>('knowledge_confirm', { documentId, logicalType });
    if (!LOGICAL_TYPES.includes(logicalType)) throw { name: 'KnowledgeError', message: `未知文档类型: ${logicalType}` };
    for (const files of Object.values(mockFilesByProject)) {
      const file = files.find((candidate) => `kdoc-${candidate.relative_path}` === documentId);
      if (file) {
        file.confirmed_type = logicalType;
        return mockDocument('', file);
      }
    }
    throw { name: 'KnowledgeError', message: `文档不存在: ${documentId}` };
  },

  async read(documentId: string): Promise<KnowledgeDocumentContent> {
    if (isTauriRuntime()) return call<KnowledgeDocumentContent>('knowledge_read', { documentId });
    const found = mockFind(documentId);
    if (found) {
      return { ...mockDocument(found.projectId, found.file), ...mockRenderedContent(found.file) };
    }
    throw { name: 'KnowledgeError', message: `文档不存在: ${documentId}` };
  },

  async save(documentId: string, baseHash: string, content: string): Promise<KnowledgeSaveResult> {
    if (isTauriRuntime()) return call<KnowledgeSaveResult>('knowledge_save', { documentId, baseHash, content });
    const found = mockFind(documentId);
    if (!found) mockWriteError('not_found', `文档不存在: ${documentId}`);
    const { projectId, file } = found;
    const format = mockFormat(file.markdown);
    if (format.lineEnding === 'mixed') {
      mockWriteError('read_only', '混合行尾（v1 仅支持纯 LF 或纯 CRLF）', {
        reason: '混合行尾（v1 仅支持纯 LF 或纯 CRLF）',
      });
    }
    if (mockHash(file.markdown) !== baseHash) {
      mockWriteError('conflict', '文件已在外部修改，保存被拒绝。');
    }
    const normalized = mockApply(format, content);
    if (normalized === file.markdown) {
      return { document: mockDocument(projectId, file), history_version: null, indexed: true };
    }
    const historyVersion = mockRecord(documentId, file, 'knowledge-edit');
    file.markdown = normalized;
    return { document: mockDocument(projectId, file), history_version: historyVersion, indexed: true };
  },

  async saveFrontmatter(
    documentId: string,
    baseHash: string,
    fields: KnowledgeFrontmatterEdit[],
  ): Promise<KnowledgeSaveResult> {
    if (isTauriRuntime()) {
      return call<KnowledgeSaveResult>('knowledge_save_frontmatter', { documentId, baseHash, fields });
    }
    const found = mockFind(documentId);
    if (!found) mockWriteError('not_found', `文档不存在: ${documentId}`);
    const { projectId, file } = found;
    if (mockFormat(file.markdown).lineEnding === 'mixed') {
      mockWriteError('read_only', '混合行尾（v1 仅支持纯 LF 或纯 CRLF）', {
        reason: '混合行尾（v1 仅支持纯 LF 或纯 CRLF）',
      });
    }
    if (mockHash(file.markdown) !== baseHash) {
      mockWriteError('conflict', '文件已在外部修改，保存被拒绝。');
    }
    const updated = mockApplyFrontmatter(file.markdown, fields);
    if (updated === file.markdown) {
      return { document: mockDocument(projectId, file), history_version: null, indexed: true };
    }
    const historyVersion = mockRecord(documentId, file, 'knowledge-frontmatter');
    file.markdown = updated;
    return { document: mockDocument(projectId, file), history_version: historyVersion, indexed: true };
  },

  async preview(content: string): Promise<string> {
    if (isTauriRuntime()) return call<string>('knowledge_preview', { content });
    return mockRender(content);
  },

  async history(documentId: string): Promise<KnowledgeHistoryEntry[]> {
    if (isTauriRuntime()) return call<KnowledgeHistoryEntry[]>('knowledge_history', { documentId });
    const found = mockFind(documentId);
    return (mockHistory[documentId] ?? []).map((snapshot) => ({
      version: snapshot.version,
      at: snapshot.at,
      relative_path: snapshot.relative_path,
      op: snapshot.op,
      bytes: new TextEncoder().encode(snapshot.content).length,
      blob: `v${String(snapshot.version).padStart(6, '0')}.snap`,
    }));
  },

  async diff(documentId: string, version: number): Promise<KnowledgeDiff> {
    if (isTauriRuntime()) return call<KnowledgeDiff>('knowledge_history_diff', { documentId, version });
    const found = mockFind(documentId);
    const snapshot = found ? (mockHistory[documentId] ?? []).find((entry) => entry.version === version) : undefined;
    if (!found || !snapshot) mockWriteError('not_found', `还原点不存在: ${version}`);
    return mockDiff(found!.file.markdown, snapshot!.content);
  },

  async restore(documentId: string, version: number, baseHash: string): Promise<KnowledgeSaveResult> {
    if (isTauriRuntime()) return call<KnowledgeSaveResult>('knowledge_restore', { documentId, version, baseHash });
    const found = mockFind(documentId);
    if (!found) mockWriteError('not_found', `文档不存在: ${documentId}`);
    const { projectId, file } = found;
    if (mockHash(file.markdown) !== baseHash) {
      mockWriteError('conflict', '文件已在外部修改，保存被拒绝。');
    }
    const snapshot = (mockHistory[documentId] ?? []).find((entry) => entry.version === version);
    if (!snapshot) mockWriteError('not_found', `还原点不存在: ${version}`);
    if (snapshot.content === file.markdown) {
      return { document: mockDocument(projectId, file), history_version: null, indexed: true };
    }
    const historyVersion = mockRecord(documentId, file, 'knowledge-restore');
    file.markdown = snapshot.content;
    return { document: mockDocument(projectId, file), history_version: historyVersion, indexed: true };
  },
};
