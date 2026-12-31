export type Point = [number,number];
export type Stroke = {tool:'pen'|'highlight';width:number;points:Point[]};
const finite=(x:unknown):x is number=>typeof x==='number'&&Number.isFinite(x);
export function validInk(strokes:Stroke[],maxY=365):boolean {
 return Array.isArray(strokes)&&strokes.length<=500&&strokes.reduce((n,s)=>n+(Array.isArray(s?.points)?s.points.length:20001),0)<=20000&&strokes.every(s=>s&&['pen','highlight'].includes(s.tool)&&finite(s.width)&&s.width>=1&&s.width<=32&&Array.isArray(s.points)&&s.points.length>=2&&s.points.length<=1024&&s.points.every(p=>Array.isArray(p)&&p.length===2&&finite(p[0])&&finite(p[1])&&p[0]>=0&&p[0]<=800&&p[1]>=0&&p[1]<=maxY));
}
export function decodeInk(raw:string):Stroke[]{
 const v:unknown=JSON.parse(raw);
 const legacy=Array.isArray(v);
 const data=legacy?v:(v&&typeof v==='object'&&'version'in v&&v.version===2&&'strokes'in v?v.strokes:null);
 if(!Array.isArray(data))throw Error('无效笔迹');
 const strokes=data.map(s=>legacy?{...s,width:s?.tool==='highlight'?13:3.2}:s);
 if(!validInk(strokes))throw Error('无效笔迹');
 return strokes;
}
export function encodeInk(strokes:Stroke[]):string{
 if(!validInk(strokes))throw Error('笔迹超出限制');
 const raw=JSON.stringify({version:2,strokes});
 if(new TextEncoder().encode(raw).length>1024*1024)throw Error('笔迹超出限制');
 return raw;
}
const lerp=(a:Point,b:Point,t:number):Point=>[a[0]+(b[0]-a[0])*t,a[1]+(b[1]-a[1])*t];
function interval(a:Point,b:Point,c:Point,r:number):[number,number]|null{
 let lo=0,hi=1;
 for(let k=0;k<2;k++){
  const d=b[k]-a[k], min=c[k]-r,max=c[k]+r;
  if(Math.abs(d)<1e-10){if(a[k]<min||a[k]>max)return null;continue;}
  const u=(min-a[k])/d,v=(max-a[k])/d;lo=Math.max(lo,Math.min(u,v));hi=Math.min(hi,Math.max(u,v));if(lo>hi)return null;
 }
 return [lo,hi];
}
const same=(a:Point,b:Point)=>Math.abs(a[0]-b[0])<1e-8&&Math.abs(a[1]-b[1])<1e-8;
// Rectangular eraser clips each segment, including sparsely sampled paths. Keep both untouched sides.
export function eraseSquare(strokes:Stroke[],center:Point,size:number):Stroke[]{
 const out:Stroke[]=[];
 for(const stroke of strokes){
  let part:Point[]=[];
  const flush=()=>{if(part.length>=2)out.push({...stroke,points:part});part=[];};
  const add=(a:Point,b:Point)=>{if(!part.length)part.push(a);else if(!same(part.at(-1)!,a)){flush();part.push(a);}if(!same(part.at(-1)!,b)||part.length===1)part.push(b);};
  for(let i=1;i<stroke.points.length;i++){
   const a=stroke.points[i-1],b=stroke.points[i],hit=interval(a,b,center,size/2+stroke.width/2);
   if(!hit){add(a,b);continue;}
   if(hit[0]>0)add(a,lerp(a,b,hit[0]));flush();if(hit[1]<1)add(lerp(a,b,hit[1]),b);
  }
  flush();
 }
 return out;
}
export function sweepErase(strokes:Stroke[],a:Point,b:Point,size:number):Stroke[]{
 const n=Math.max(1,Math.ceil(Math.hypot(b[0]-a[0],b[1]-a[1])/(size/3)));
 let next=strokes;
 for(let i=0;i<=n;i++)next=eraseSquare(next,lerp(a,b,i/n),size);
 return next;
}
