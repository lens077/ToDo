import type { SVGProps } from 'react';

export type IconName =
  | 'board'
  | 'grid'
  | 'calendar'
  | 'capture'
  | 'folder'
  | 'plus'
  | 'refresh'
  | 'check'
  | 'chevron'
  | 'chevron-right'
  | 'move'
  | 'trash'
  | 'command'
  | 'close'
  | 'alert'
  | 'arrow'
  | 'target'
  | 'half'
  | 'panel-right'
  | 'panel-right-collapsed'
  | 'panel-bottom'
  | 'panel-bottom-collapsed'
  | 'minus'
  | 'settings'
  | 'sparkle'
  | 'download'
  | 'inbox'
  | 'book'
  | 'link'
  | 'highlighter'
  | 'save'
  | 'copy'
  | 'external'
  | 'pen' | 'eraser' | 'undo' | 'redo' | 'hand' | 'more' | 'back';

const paths: Record<IconName, React.ReactNode> = {
  grid: <path d="M4 4h6v6H4zM14 4h6v6h-6zM4 14h6v6H4zM14 14h6v6h-6z" />,
  board: (
    <>
      <rect x="3" y="4" width="7" height="16" rx="1" />
      <rect x="14" y="4" width="7" height="10" rx="1" />
    </>
  ),
  calendar: (
    <>
      <rect x="3" y="5" width="18" height="16" rx="2" />
      <path d="M8 3v4M16 3v4M3 10h18M8 14h.01M12 14h.01M16 14h.01M8 18h.01M12 18h.01" />
    </>
  ),
  capture: (
    <>
      <path d="M5 4h14v16H5zM8 8h8M8 12h8M8 16h5" />
      <path d="M3 7V2h5M21 17v5h-5" />
    </>
  ),
  folder: <path d="M3 6h7l2 2h9v11H3zM3 10h18" />,
  plus: <path d="M12 5v14M5 12h14" />,
  refresh: <path d="M20 7v5h-5M4 17v-5h5M6.1 9a7 7 0 0 1 11.6-2L20 12M4 12l2.3 5a7 7 0 0 0 11.6-2" />,
  check: <path d="m5 12 4 4L19 6" />,
  chevron: <path d="m8 10 4 4 4-4" />,
  'chevron-right': <path d="m10 8 4 4-4 4" />,
  move: <path d="M12 3v18M3 12h18M12 3l-3 3M12 3l3 3M21 12l-3-3M21 12l-3 3M12 21l-3-3M12 21l3-3M3 12l3-3M3 12l3 3" />,
  trash: <path d="M4 7h16M9 7V4h6v3M7 7l1 13h8l1-13M10 11v5M14 11v5" />,
  command: <path d="M9 7V5a3 3 0 1 0-3 3h12a3 3 0 1 0-3-3v14a3 3 0 1 0 3-3H6a3 3 0 1 0 3 3z" />,
  close: <path d="m6 6 12 12M18 6 6 18" />,
  alert: (
    <>
      <path d="M12 3 2.8 20h18.4z" />
      <path d="M12 9v5M12 17h.01" />
    </>
  ),
  arrow: <path d="M5 12h14M14 7l5 5-5 5" />,
  target: (
    <>
      <circle cx="12" cy="12" r="9" />
      <circle cx="12" cy="12" r="4.5" />
      <path d="M12 3v3M12 18v3M3 12h3M18 12h3" />
    </>
  ),
  // Half-filled disc: the ◐ partial-progress token drawn in the icon stroke.
  half: (
    <>
      <circle cx="12" cy="12" r="8.5" />
      <path d="M12 3.5v17A8.5 8.5 0 0 0 12 3.5z" fill="currentColor" stroke="none" />
    </>
  ),
  'panel-right': (
    <>
      <rect x="3" y="4" width="18" height="16" rx="1.5" />
      <path d="M15 4v16" />
    </>
  ),
  'panel-right-collapsed': (
    <>
      <rect x="3" y="4" width="18" height="16" rx="1.5" />
      <path d="M15 4v16" />
      <path d="M17 12h2M8 12h4M10 9.5 12 12l-2 2.5" />
    </>
  ),
  'panel-bottom': (
    <>
      <rect x="3" y="4" width="18" height="16" rx="1.5" />
      <path d="M3 15h18" />
    </>
  ),
  'panel-bottom-collapsed': (
    <>
      <rect x="3" y="4" width="18" height="16" rx="1.5" />
      <path d="M3 15h18" />
      <path d="M12 7v4M9.5 9l2.5 2.5L14.5 9" />
    </>
  ),
  minus: <path d="M6 12h12" />,
  book: (
    <>
      <path d="M4 5.5A2.5 2.5 0 0 1 6.5 3H20v15H6.5A2.5 2.5 0 0 0 4 20.5z" />
      <path d="M4 20.5A2.5 2.5 0 0 1 6.5 18H20" />
      <path d="M9 7h7M9 11h5" />
    </>
  ),
  link: (
    <>
      <path d="M10 14a4 4 0 0 0 5.7 0l3-3a4 4 0 0 0-5.7-5.7l-1.5 1.5" />
      <path d="M14 10a4 4 0 0 0-5.7 0l-3 3a4 4 0 0 0 5.7 5.7l1.5-1.5" />
    </>
  ),
  highlighter: (
    <>
      <path d="m9 11 4-4 6 6-4 4z" />
      <path d="m5 15 4-4 6 6-2 2H7z" />
      <path d="M3 21h18" />
    </>
  ),
  save: (
    <>
      <path d="M15 3H6a1 1 0 0 0-1 1v16a1 1 0 0 0 1 1h12a1 1 0 0 0 1-1V7l-4-4z" />
      <path d="M15 3v4h4" />
      <path d="M8 13h8v8H8z" />
    </>
  ),
  external: (
    <>
      <path d="M14 4h6v6" />
      <path d="M20 4 10 14" />
      <path d="M18 13v6H5V6h6" />
    </>
  ),
  copy: (
    <>
      <rect x="9" y="9" width="11" height="11" rx="1.5" />
      <path d="M5 15V5.5A1.5 1.5 0 0 1 6.5 4H15" />
    </>
  ),
  settings: (
    <>
      <circle cx="12" cy="12" r="3" />
      <path d="M12 2.5v3M12 18.5v3M2.5 12h3M18.5 12h3M5.3 5.3l2.1 2.1M16.6 16.6l2.1 2.1M5.3 18.7l2.1-2.1M16.6 7.4l2.1-2.1" />
    </>
  ),
  // A four-point star for the agent feed: the same stroke, no fill.
  sparkle: (
    <>
      <path d="M12 3c.6 4.6 3.4 7.4 8 8-4.6.6-7.4 3.4-8 8-.6-4.6-3.4-7.4-8-8 4.6-.6 7.4-3.4 8-8z" />
      <path d="M19 15v4M17 17h4" />
    </>
  ),
  pen: <><path d="m14 5 5 5M4 20l5-1L21 7l-5-5L4 15z"/></>,
  eraser: <><path d="m7 20-5-5 11-11 8 8-8 8H7zM7 11l8 8M12 20h9"/></>,
  undo: <path d="m9 14-5-5 5-5M4 9h10a6 6 0 0 1 6 6v3"/>,
  redo: <path d="m15 14 5-5-5-5M20 9H10a6 6 0 0 0-6 6v3"/>,
  hand: <path d="M8 13V5a1.5 1.5 0 0 1 3 0v6-8a1.5 1.5 0 0 1 3 0v8-6a1.5 1.5 0 0 1 3 0v7-4a1.5 1.5 0 0 1 3 0v6c0 5-3 8-7 8s-6-4-9-8a1.5 1.5 0 0 1 2-2l2 1Z"/>,
  more: <><circle cx="5" cy="12" r="1"/><circle cx="12" cy="12" r="1"/><circle cx="19" cy="12" r="1"/></>,
  back: <path d="m14 6-6 6 6 6"/>,
  download: <path d="M12 4v11M8 11l4 4 4-4M5 20h14" />,
  inbox: <><path d="M3 13V5.5A1.5 1.5 0 0 1 4.5 4h15A1.5 1.5 0 0 1 21 5.5V13"/><path d="M3 13h5l2 3h4l2-3h5v5.5A1.5 1.5 0 0 1 19.5 20h-15A1.5 1.5 0 0 1 3 18.5V13Z"/></>,
};

export function Icon({ name, ...props }: { name: IconName } & SVGProps<SVGSVGElement>) {
  return (
    <svg
      aria-hidden="true"
      viewBox="0 0 24 24"
      fill="none"
      stroke="currentColor"
      strokeWidth="1.7"
      strokeLinecap="round"
      strokeLinejoin="round"
      {...props}
    >
      {paths[name]}
    </svg>
  );
}
