// Ephemeral recovery queue, not a second note store. The reading database is authoritative.
// One serialized writer per note, surviving view changes until all pending edits are saved.
export const NOTE_MAX_BYTES = 24 * 1024 * 1024;
type Status = 'saved' | 'waiting' | 'saving' | 'error';
type Snapshot = { text: string; status: Status; error: string; rich?:string };
export type RichRevision={rich:string;expectedRich:string|null};
type Persist = (text: string, expected: string, rich?:RichRevision) => Promise<boolean>;
const entries = new Map<string, NoteDraft>();
export class NoteDraft {
  private listeners = new Set<() => void>();
  private state: Snapshot;
  private committed: string;
  private committedRich:string|null=null;
  private timer: ReturnType<typeof setTimeout> | undefined;
  private running: Promise<boolean> | undefined;
  private persist: Persist;
  constructor(text: string, persist: Persist) {
    this.state = { text, status: 'saved', error: '' }; this.committed = text; this.persist = persist;
  }
  snapshot = () => this.state;
  subscribe = (fn: () => void) => { this.listeners.add(fn); return () => { this.listeners.delete(fn); }; };
  get dirty() { return this.state.text !== this.committed || (this.state.rich??null)!==this.committedRich || this.running !== undefined; }
  private publish(status: Status, error = '') {
    this.state = { ...this.state, status, error }; this.listeners.forEach(fn => fn());
  }
  setPersist(persist: Persist) { this.persist = persist; }
  acceptServer(text: string) {
    if (this.dirty || this.state.text === text) return;
    this.committed = text;this.committedRich=null; this.state = { text, status: 'saved', error: '' };
    this.listeners.forEach(fn => fn());
  }
  replaceWithServer(text: string) {
    if (this.running) return;
    clearTimeout(this.timer); this.timer = undefined;
    this.committed = text;this.committedRich=null;
    this.state = { text, status: 'saved', error: '' };
    this.listeners.forEach(fn => fn());
  }
  acceptRich(rich:string|null) { if(!this.dirty){this.committedRich=rich;this.state={...this.state,rich:rich??undefined};this.listeners.forEach(fn=>fn());} }
  edit(text: string,rich?:string) {
    if (this.state.text === text && this.state.rich===rich) return;
    this.state = { ...this.state, text,rich };
    this.publish(this.running ? 'saving' : 'waiting');
    clearTimeout(this.timer);
    this.timer = setTimeout(() => { void this.flush(); }, 500);
  }
  flush = (): Promise<boolean> => {
    clearTimeout(this.timer); this.timer = undefined;
    if (this.running) return this.running;
    if (this.state.text === this.committed && (this.state.rich??null)===this.committedRich) { this.publish('saved'); return Promise.resolve(true); }
    // Defer until the running identity has been installed (including synchronous failures).
    this.running = Promise.resolve().then(async () => {
      while (this.state.text !== this.committed || (this.state.rich??null)!==this.committedRich) {
        const next = this.state.text, rich=this.state.rich;
        if (!next.trim()) { this.publish('error', '随记不能为空，当前文字尚未保存。'); return false; }
        if (new TextEncoder().encode(next).length > NOTE_MAX_BYTES) {
          this.publish('error', '正文超过 24 MiB，当前文字尚未保存。'); return false;
        }
        this.publish('saving');
        let ok = false;
        try { ok = await this.persist(next, this.committed,rich===undefined?undefined:{rich,expectedRich:this.committedRich}); } catch { /* failure is visible; draft retained */ }
        if (!ok) { this.publish('error', '保存失败，文字仍在当前会话；请重试或复制备份。'); return false; }
        this.committed = next;this.committedRich=rich??null;
      }
      clearTimeout(this.timer); this.timer = undefined;
      this.publish('saved');
      return true;
    }).finally(() => { this.running = undefined; });
    return this.running;
  };
}
export function noteDraftFor(id: string, text: string, persist: Persist) {
  let entry = entries.get(id);
  if (!entry) { entry = new NoteDraft(text, persist); entries.set(id, entry); }
  entry.setPersist(persist);
  return entry;
}
const mounted = new Map<string, number>();
export function attachNoteDraft(id: string, entry: NoteDraft) {
  mounted.set(id,(mounted.get(id)??0)+1);
  return ()=>{
    mounted.set(id,Math.max(0,(mounted.get(id)??1)-1));
    const release=()=>{if(!mounted.get(id)&&!entry.dirty&&entries.get(id)===entry){entries.delete(id);mounted.delete(id);}};
    if(entry.dirty)void entry.flush().then(()=>queueMicrotask(release));else queueMicrotask(release);
  };
}
export function discardNoteDraft(id: string) { entries.delete(id); }
export function pendingNoteDraft(id: string): NoteDraft | undefined { return entries.get(id); }
const editorGuards=new Map<string,()=>boolean>();
export function registerNoteEditor(id:string,dirty:()=>boolean){editorGuards.set(id,dirty);return()=>{if(editorGuards.get(id)===dirty)editorGuards.delete(id);};}
export function hasUnsavedNoteDrafts() { return Array.from(entries.values()).some(entry => entry.dirty)||Array.from(editorGuards.values()).some(dirty=>dirty()); }
// A navigation or process shutdown must not silently promise that a pending native IPC was persisted.
if (typeof window !== 'undefined') window.addEventListener('beforeunload', event => {
  if (hasUnsavedNoteDrafts()) { event.preventDefault(); event.returnValue = ''; }
});
