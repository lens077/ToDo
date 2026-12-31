import { diffChars } from 'diff';
// Map canonical offsets to unmodified raw source offsets. Refuse any edit intersecting normalized syntax.
export function preserveMarkdownEdit(raw:string,before:string,after:string):string|null {
 if(before===after)return raw;
 if(raw===before)return after;
 const map=new Map<number,number|null>();let a=0,b=0;
 const put=(x:number,y:number)=>{const prev=map.get(x);if(prev===undefined)map.set(x,y);else if(prev!==y)map.set(x,null);};
 for(const change of diffChars(before,raw)){
  if(change.added){put(a,b);b+=change.value.length;put(a,b);}
  else if(change.removed){put(a,b);a+=change.value.length;put(a,b);}
  else{for(let i=0;i<=change.value.length;i++)put(a+i,b+i);a+=change.value.length;b+=change.value.length;}
 }
 const edits:{start:number;end:number;text:string}[]=[];let offset=0,hunk:{a:number;b:number;text:string}|null=null;
 const flush=()=>{if(!hunk)return true;const start=map.get(hunk.a),end=map.get(hunk.b);if(start==null||end==null||raw.slice(start,end)!==before.slice(hunk.a,hunk.b))return false;edits.push({start,end,text:hunk.text});hunk=null;return true;};
 for(const c of diffChars(before,after)){
  if(!c.added&&!c.removed){if(!flush())return null;offset+=c.value.length;continue;}
  hunk??={a:offset,b:offset,text:''};
  if(c.removed){offset+=c.value.length;hunk.b=offset;}else hunk.text+=c.value;
 }
 if(!flush())return null;
 let output=raw;for(const h of edits.reverse())output=output.slice(0,h.start)+h.text+output.slice(h.end);
 return output;
}

// A rich editor may append a new block after the canonical terminal newline even when
// the source ended without that newline. Preserve every existing source byte and add
// only the missing separator; caller MUST independently verify canonical equivalence.
export function preserveMarkdownAppend(raw:string,before:string,after:string):string|null {
 const stem=before.replace(/\n+$/,'');
 if(!stem||!after.startsWith(stem))return null;
 const suffix=after.slice(stem.length);
 if(!suffix.startsWith('\n')||!suffix.trim())return null;
 const existing=raw.match(/\n*$/)?.[0].length??0;
 const required=suffix.match(/^\n*/)?.[0].length??0;
 return raw+suffix.slice(Math.min(existing,required));
}
