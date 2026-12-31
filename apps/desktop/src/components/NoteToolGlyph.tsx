import * as React from "react";
import { Icon } from "./Icon";

const symbols: Record<string, React.ReactNode> = {
  'plus': <> <path d="M12 5v14M5 12h14"/> </>,
  'copy': <> <rect x="8" y="8" width="12" height="12" rx="2"/><path d="M15 8V4H4v11h4"/> </>,
  'rename': <> <path d="m4 20 2-7L16 3l5 5-10 10-7 2zM14 5l5 5"/> </>,
  'trash': <> <path d="M3 6h18M9 6V3h6v3M6 6l1 15h10l1-15M10 10v7M14 10v7"/> </>,
  'note': <> <rect x="4" y="3" width="16" height="18" rx="2"/><path d="M8 7h8M8 11h8M8 15h5"/> </>,
  'list': <> <circle cx="4" cy="6" r="1"/><circle cx="4" cy="12" r="1"/><circle cx="4" cy="18" r="1"/><path d="M8 6h13M8 12h13M8 18h13"/> </>,
  'number': <> <path d="M3 3h1v6M2 9h4M2 14q4-2 4 1l-4 4h4M10 6h11M10 12h11M10 18h11"/> </>,
  'checklist': <> <rect x="3" y="4" width="6" height="6" rx="1"/><path d="m4.5 7 1.5 1.5 2.5-3M12 7h9"/><rect x="3" y="14" width="6" height="6" rx="1"/><path d="M12 17h9"/> </>,
  'quote': <> <path d="M4 7h6v7H4v-4q0-4 4-6M14 7h6v7h-6v-4q0-4 4-6"/> </>,
  'code': <> <path d="m8 6-6 6 6 6m8-12 6 6-6 6M14 3l-4 18"/> </>,
  'link': <> <path d="m8 16 8-8M8 17l-1 1a4 4 0 0 1-6-6l5-5a4 4 0 0 1 6 0m4 0 1-1a4 4 0 0 1 6 6l-5 5a4 4 0 0 1-6 0" transform="translate(1 0) scale(.92)"/> </>,
  'image': <> <rect x="3" y="4" width="18" height="16" rx="2"/><circle cx="8" cy="9" r="2"/><path d="m4 18 5-5 4 3 4-6 4 4"/> </>,
  'pen': <> <path d="m4 20 2-7L16 3l5 5-10 10-7 2zM14 5l5 5"/> </>,
  'paperclip': <> <path d="m8 14 8-8a3 3 0 0 1 4 4l-9 9a5 5 0 0 1-7-7l8-8M7 15l8-8"/> </>,
  'pdf': <> <path d="M5 3h10l4 4v14H5zM14 3v5h5M8 13h8M8 17h6"/> </>,
  'table': <> <rect x="3" y="4" width="18" height="16" rx="2"/><path d="M3 9h18M3 14h18M9 4v16M15 4v16"/> </>,
  'search': <> <circle cx="10.5" cy="10.5" r="6.5"/><path d="m16 16 5 5"/> </>,
  'undo': <> <path d="m8 4-5 5 5 5M3 9h10a7 7 0 0 1 7 7"/> </>,
  'redo': <> <path d="m16 4 5 5-5 5M21 9H11a7 7 0 0 0-7 7"/> </>,
  'clock': <> <circle cx="12" cy="12" r="9"/><path d="M12 6v6l4 2"/> </>,
  'more': <> <circle cx="5" cy="12" r="1"/><circle cx="12" cy="12" r="1"/><circle cx="19" cy="12" r="1"/> </>,
  'grip': <> <path d="M9 5h.1M15 5h.1M9 12h.1M15 12h.1M9 19h.1M15 19h.1" strokeWidth="3"/> </>,
  'up': <> <path d="m6 14 6-6 6 6"/> </>,
  'down': <> <path d="m6 10 6 6 6-6"/> </>,
  'x': <> <path d="m6 6 12 12M6 18 18 6"/> </>,
  'check': <> <path d="m4 12 5 5L20 6"/> </>,
  'star': <> <path d="m12 3 3 6 7 1-5 5 1 7-6-3-6 3 1-7-5-5 7-1z"/> </>,
  'book': <> <path d="M12 5c-3-2-6-2-10 0v15c4-2 7-2 10 0 3-2 6-2 10 0V5c-4-2-7-2-10 0zm0 0v15"/> </>,
  'line': <> <path d="M3 12h18"/> </>,
  'fold': <> <path d="m5 5 6 6-6 6M14 6h7M14 12h7M14 18h7"/> </>,
  'diagram': <> <rect x="2" y="3" width="7" height="6" rx="1"/><rect x="15" y="15" width="7" height="6" rx="1"/><path d="M9 6h9v9M15 12l3 3 3-3"/> </>,
  'source': <> <rect x="3" y="4" width="18" height="16" rx="2"/><path d="M12 4v16m-4-11-3 3 3 3m8-6 3 3-3 3"/> </>,
  'card': <> <rect x="3" y="5" width="18" height="14" rx="2"/><path d="M7 9h5M7 13h10M7 16h7"/> </>,
  'highlight': <> <path d="m4 20 2-5L16 5l5 5-10 10H4zM14 7l5 5M2 22h9"/> </>,
  'color': <> <path d="m5 18 7-15 7 15M8 12h8M3 21h18"/> </>,
};

export function NoteToolGlyph({ glyph }: {glyph:string}) {
  if (glyph === "more") return <Icon name="more" />;
  if (glyph === "B" || glyph === "I" || glyph === "U" || glyph === "S" || /^H[123]$/.test(glyph)) return <span className={"note-letter letter-"+glyph} aria-hidden="true">{glyph}</span>;
  if (glyph === "math" || glyph === "mdx" || glyph === "footnote") return <span className="note-letter" aria-hidden="true">{glyph==="math"?"∑":glyph==="mdx"?"MDX":"¹"}</span>;
  if (glyph === "clear") return <span className="note-letter" aria-hidden="true">Tx</span>;
  if (glyph === "code-inline") return <svg viewBox="0 0 24 24" aria-hidden="true" fill="none" stroke="currentColor" strokeWidth="1.7" strokeLinecap="round" strokeLinejoin="round"><path d="m8 6-6 6 6 6m8-12 6 6-6 6M14 5l-4 14"/></svg>;
  return <svg viewBox="0 0 24 24" aria-hidden="true" fill="none" stroke="currentColor" strokeWidth="1.7" strokeLinecap="round" strokeLinejoin="round">{symbols[glyph] ?? symbols.note}</svg>;
}
