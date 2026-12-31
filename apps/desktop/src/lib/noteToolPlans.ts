export const noteTools = [
  { id: 'h1', label: '一级标题', glyph: 'H1', group: '结构' },
  { id: 'h2', label: '二级标题', glyph: 'H2', group: '结构' },
  { id: 'h3', label: '三级标题', glyph: 'H3', group: '结构' },
  { id: 'bold', label: '粗体', glyph: 'B', group: '文字' },
  { id: 'italic', label: '斜体', glyph: 'I', group: '文字' },
  { id: 'underline', label: '下划线', glyph: 'U', group: '文字' },
  { id: 'strike', label: '删除线', glyph: 'S', group: '文字' },
  { id: 'inline-code', label: '行内代码', glyph: 'code-inline', group: '文字' },
  { id: 'bullets', label: '无序列表', glyph: 'list', group: '结构' },
  { id: 'numbered', label: '有序列表', glyph: 'number', group: '结构' },
  { id: 'task', label: '任务清单', glyph: 'checklist', group: '结构' },
  { id: 'quote', label: '引用', glyph: 'quote', group: '结构' },
  { id: 'code', label: '代码块', glyph: 'code', group: '技术' },
  { id: 'divider', label: '分隔线', glyph: 'line', group: '结构' },
  { id: 'table', label: '表格', glyph: 'table', group: '结构' },
  { id: 'link', label: '链接', glyph: 'link', group: '插入' },
  { id: 'image', label: '图片', glyph: 'image', group: '插入' },
  { id: 'ink', label: '插入手写块', glyph: 'pen', group: '插入' },
  { id: 'undo', label: '撤销', glyph: 'undo', group: '历史' },
  { id: 'redo', label: '重做', glyph: 'redo', group: '历史' },
  { id: 'highlight', label: '文字高亮', glyph: 'highlight', group: '文字' },
  { id: 'color', label: '文字颜色', glyph: 'color', group: '文字' },
  { id: 'clear', label: '清除格式', glyph: 'clear', group: '文字' },
  { id: 'fold', label: '折叠段落', glyph: 'fold', group: '结构' },
  { id: 'attach', label: '文件附件', glyph: 'paperclip', group: '插入' },
  { id: 'pdf', label: 'PDF 附件', glyph: 'pdf', group: '插入' },
  { id: 'webcard', label: '网页卡片', glyph: 'card', group: '插入' },
  { id: 'language', label: '代码语法高亮', glyph: 'code', group: '技术' },
  { id: 'mermaid', label: 'Mermaid 图', glyph: 'diagram', group: '技术' },
  { id: 'math', label: 'KaTeX 公式', glyph: 'math', group: '技术' },
  { id: 'footnote', label: '脚注', glyph: 'footnote', group: '技术' },
  { id: 'mdx', label: '预定义 MDX 组件', glyph: 'mdx', group: '技术' },
  { id: 'toc', label: '文档目录', glyph: 'note', group: '导航' },
  { id: 'find', label: '查找替换', glyph: 'search', group: '导航' },
  { id: 'source', label: '源码 / 实时预览', glyph: 'source', group: '导航' },
  { id: 'backlinks', label: '双链', glyph: 'link', group: '导航' },
  { id: 'history', label: '版本历史', glyph: 'clock', group: '历史' },
] as const;
export type NoteToolId = typeof noteTools[number]['id'];
export interface NoteToolPlan { id: string; name: string; order: NoteToolId[]; enabled: NoteToolId[] }
export interface NoteToolPlans { version: 1; defaultId: string; currentId?: string; plans: NoteToolPlan[] }
export const notePlanStorageKey = 'virgo.note-tool-plans.v1';
const ids = noteTools.map(t => t.id);
const makePlan = (id: string, name: string, order: NoteToolId[]): NoteToolPlan => ({ id, name, order: [...order, ...ids.filter(x => !order.includes(x))], enabled: [...order] });
export const createNoteToolPlans = (): NoteToolPlans => ({
  version: 1, defaultId: 'recommended', currentId: 'recommended', plans: [
    makePlan('recommended', '推荐方案', ['h2','h3','bold','italic','bullets','task','quote','link','code','ink','image','undo','redo']),
    makePlan('daily', '日常随记', ['bold','h2','task','bullets','image','ink','link','undo','redo']),
    makePlan('technical', '技术笔记', ['h2','h3','code','inline-code','quote','link','undo','redo']),
    makePlan('writing', '长文阅读 / 写作', ['h2','h3','bold','italic','quote','link','divider','undo','redo']),
  ],
});
const legacyIds = ids.slice(0,20);
const legacyPlans = [
  {id:'recommended',name:'推荐',enabled:['h2','bold','italic','bullets','task','quote','link','image','ink','undo','redo','h1','h3','code','divider','numbered','inline-code','underline','strike','table']},
  {id:'daily',name:'日常随记',enabled:['task','bullets','bold','h2','ink','image','link','undo','redo','quote','divider','numbered']},
  {id:'technical',name:'技术笔记',enabled:['h2','h3','inline-code','code','table','numbered','bullets','link','bold','quote','image','undo','redo']},
  {id:'writing',name:'长文写作',enabled:['h1','h2','h3','bold','italic','quote','divider','numbered','link','image','undo','redo','underline','strike']},
];
const equivalent = (a:unknown,b:unknown) => JSON.stringify(a)===JSON.stringify(b);
function untouchedLegacy(plan:NoteToolPlan):boolean{
  const old=legacyPlans.find(p=>p.id===plan.id);
  return !!old && old.name===plan.name && equivalent(old.enabled,plan.enabled) &&
    equivalent([...old.enabled,...legacyIds.filter(id=>!old.enabled.includes(id))],plan.order);
}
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
      if(untouchedLegacy(plan)){plans.push(createNoteToolPlans().plans.find(p=>p.id===plan.id)!);continue;}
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

/** Enabled rows can move without changing disabled/candidate slots. */
export function moveEnabledNoteTool(order: NoteToolId[], enabled: readonly NoteToolId[], id: NoteToolId, index: number): NoteToolId[] {
  const active = order.filter(x => enabled.includes(x));
  const moved = moveNoteTool(active, id, index);
  let position = 0;
  return order.map(x => active.includes(x) ? moved[position++] : x);
}
