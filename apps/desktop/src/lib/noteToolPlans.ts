export const noteTools = [
  { id: 'h1', label: '一级标题', glyph: 'H1', group: '结构' },
  { id: 'h2', label: '二级标题', glyph: 'H2', group: '结构' },
  { id: 'h3', label: '三级标题', glyph: 'H3', group: '结构' },
  { id: 'bold', label: '粗体', glyph: 'B', group: '文字' },
  { id: 'italic', label: '斜体', glyph: 'I', group: '文字' },
  { id: 'underline', label: '下划线', glyph: 'U', group: '文字' },
  { id: 'strike', label: '删除线', glyph: 'S', group: '文字' },
  { id: 'inline-code', label: '行内代码', glyph: '</>', group: '技术' },
  { id: 'bullets', label: '无序列表', glyph: '•≡', group: '结构' },
  { id: 'numbered', label: '有序列表', glyph: '1≡', group: '结构' },
  { id: 'task', label: '任务列表', glyph: '☑', group: '结构' },
  { id: 'quote', label: '引用', glyph: '❝', group: '结构' },
  { id: 'code', label: '代码块', glyph: '{ }', group: '技术' },
  { id: 'divider', label: '分割线', glyph: '—', group: '结构' },
  { id: 'table', label: '表格', glyph: '▦', group: '结构' },
  { id: 'link', label: '链接', glyph: '↗', group: '插入' },
  { id: 'image', label: '图片', glyph: '▧', group: '插入' },
  { id: 'ink', label: '插入手写块', glyph: '✎', group: '插入' },
  { id: 'undo', label: '撤销', glyph: '↶', group: '历史' },
  { id: 'redo', label: '重做', glyph: '↷', group: '历史' },
] as const;
export type NoteToolId = typeof noteTools[number]['id'];
export interface NoteToolPlan { id: string; name: string; order: NoteToolId[]; enabled: NoteToolId[] }
export interface NoteToolPlans { version: 1; defaultId: string; currentId?: string; plans: NoteToolPlan[] }
export const notePlanStorageKey = 'virgo.note-tool-plans.v1';
const ids = noteTools.map(t => t.id);
const makePlan = (id: string, name: string, order: NoteToolId[]): NoteToolPlan => ({ id, name, order: [...order, ...ids.filter(x => !order.includes(x))], enabled: [...order] });
export const createNoteToolPlans = (): NoteToolPlans => ({
  version: 1, defaultId: 'recommended', currentId: 'recommended', plans: [
    makePlan('recommended', '推荐', ['h2','bold','italic','bullets','task','quote','link','image','ink','undo','redo','h1','h3','code','divider','numbered','inline-code','underline','strike','table']),
    makePlan('daily', '日常随记', ['task','bullets','bold','h2','ink','image','link','undo','redo','quote','divider','numbered']),
    makePlan('technical', '技术笔记', ['h2','h3','inline-code','code','table','numbered','bullets','link','bold','quote','image','undo','redo']),
    makePlan('writing', '长文写作', ['h1','h2','h3','bold','italic','quote','divider','numbered','link','image','undo','redo','underline','strike']),
  ],
});
const isTool = (value: unknown): value is NoteToolId => typeof value === 'string' && (ids as readonly string[]).includes(value);
function uniqueTools(value: unknown): NoteToolId[] {
  return Array.isArray(value) ? [...new Set(value.filter(isTool))] : [];
}
export function parseNoteToolPlans(raw: string | null): NoteToolPlans {
  if (!raw) return createNoteToolPlans();
  try {
    const data = JSON.parse(raw) as Partial<NoteToolPlans>;
    if (data.version !== 1 || !Array.isArray(data.plans)) return createNoteToolPlans();
    const seen = new Set<string>();
    const plans: NoteToolPlan[] = [];
    for (const plan of data.plans) {
      if (!plan || typeof plan.id !== 'string' || !plan.id || seen.has(plan.id) || typeof plan.name !== 'string' || !plan.name.trim()) continue;
      seen.add(plan.id);
      const order = uniqueTools(plan.order);
      plans.push({ id: plan.id, name: plan.name.trim().slice(0, 40), order: [...order, ...ids.filter(id => !order.includes(id))], enabled: uniqueTools(plan.enabled) });
    }
    if (!plans.length) return createNoteToolPlans();
    const defaultId = plans.some(p => p.id === data.defaultId) ? data.defaultId! : plans[0].id;
    return { version: 1, defaultId, currentId: plans.some(p => p.id === data.currentId) ? data.currentId : defaultId, plans };
  } catch { return createNoteToolPlans(); }
}
export function readNoteToolPlans(): NoteToolPlans {
  try { return parseNoteToolPlans(localStorage.getItem(notePlanStorageKey)); } catch { return createNoteToolPlans(); }
}
export function writeNoteToolPlans(value: NoteToolPlans): void {
  localStorage.setItem(notePlanStorageKey, JSON.stringify(value));
}
export function moveNoteTool(order: NoteToolId[], id: NoteToolId, index: number): NoteToolId[] {
  const from = order.indexOf(id);
  if (from < 0 || index === from) return order;
  const next = order.filter(item => item !== id);
  next.splice(Math.max(0, Math.min(index, next.length)), 0, id);
  return next;
}
export function removeNoteToolPlan(value: NoteToolPlans, id: string): NoteToolPlans {
  if (value.plans.length <= 1) return value;
  const plans = value.plans.filter(plan => plan.id !== id);
  const defaultId = value.defaultId === id ? plans[0].id : value.defaultId;
  return { ...value, plans, defaultId, currentId: value.currentId === id ? defaultId : value.currentId };
}
