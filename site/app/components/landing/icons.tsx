import type { ReactNode } from 'react';

const PATHS = {
  // GitHub mark via Simple Icons (CC0).
  github: <path fill="currentColor" stroke="none" d="M12 .297c-6.63 0-12 5.373-12 12 0 5.303 3.438 9.8 8.205 11.385.6.113.82-.258.82-.577 0-.285-.01-1.04-.015-2.04-3.338.724-4.042-1.61-4.042-1.61C4.422 18.07 3.633 17.7 3.633 17.7c-1.087-.744.084-.729.084-.729 1.205.084 1.838 1.236 1.838 1.236 1.07 1.835 2.809 1.305 3.495.998.108-.776.417-1.305.76-1.605-2.665-.3-5.466-1.332-5.466-5.93 0-1.31.465-2.38 1.235-3.22-.135-.303-.54-1.523.105-3.176 0 0 1.005-.322 3.3 1.23.96-.267 1.98-.399 3-.405 1.02.006 2.04.138 3 .405 2.28-1.552 3.285-1.23 3.285-1.23.645 1.653.24 2.873.12 3.176.765.84 1.23 1.91 1.23 3.22 0 4.61-2.805 5.625-5.475 5.92.42.36.81 1.096.81 2.22 0 1.606-.015 2.896-.015 3.286 0 .315.21.69.825.57C20.565 22.092 24 17.592 24 12.297c0-6.627-5.373-12-12-12" />,
  "devices": <><rect x="6" y="6" width="12" height="12" rx="2" /><path d="M9 2v4M15 2v4M9 18v4M15 18v4M2 9h4M2 15h4M18 9h4M18 15h4" /></>,
  "types": <><path d="M14 3H7a2 2 0 0 0-2 2v14a2 2 0 0 0 2 2h10a2 2 0 0 0 2-2V8Z" /><path d="M14 3v5h5M9 13h6M9 17h4" /></>,
  "telemetry": <><path d="M3 12h4l3-8 4 16 3-8h4" /></>,
  "rules": <><path d="M13 2 4 14h7l-1 8 9-12h-7Z" /></>,
  "shield": <><path d="M12 3 5 6v5c0 4.5 3 8.5 7 10 4-1.5 7-5.5 7-10V6Z" /><path d="m9 12 2 2 4-4" /></>,
  "release": <><path d="M12 16V4M7 9l5-5 5 5" /><path d="M5 20h14" /></>,
  "db": <><ellipse cx="12" cy="6" rx="7" ry="3" /><path d="M5 6v12c0 1.7 3.1 3 7 3s7-1.3 7-3V6M5 12c0 1.7 3.1 3 7 3s7-1.3 7-3" /></>,
  "lock": <><rect x="5" y="11" width="14" height="10" rx="2" /><path d="M8 11V8a4 4 0 0 1 8 0v3" /></>,
  "radio": <><circle cx="12" cy="12" r="2" /><path d="M8.5 8.5a5 5 0 0 0 0 7M15.5 8.5a5 5 0 0 1 0 7M5.6 5.6a9 9 0 0 0 0 12.8M18.4 5.6a9 9 0 0 1 0 12.8" /></>,
  "code": <><path d="m8 8-4 4 4 4M16 8l4 4-4 4M13.5 5l-3 14" /></>,
  "clock": <><circle cx="12" cy="12" r="9" /><path d="M12 7v5l3 2" /></>,
  "link": <><path d="M10 14a4 4 0 0 0 5.7 0l3-3a4 4 0 0 0-5.7-5.7l-1 1" /><path d="M14 10a4 4 0 0 0-5.7 0l-3 3a4 4 0 0 0 5.7 5.7l1-1" /></>,
  "chat": <><path d="M21 12a8 8 0 0 1-11.6 7.1L4 20l1-4.6A8 8 0 1 1 21 12Z" /></>,
  "map": <><path d="m3 7 6-3 6 3 6-3v13l-6 3-6-3-6 3Z" /><path d="M9 4v13M15 7v13" /></>,
  "video": <><rect x="3" y="6" width="13" height="12" rx="2" /><path d="m16 10 5-3v10l-5-3Z" /></>,
  "spark": <><path d="M12 3c.6 4.2 2.8 6.4 7 7-4.2.6-6.4 2.8-7 7-.6-4.2-2.8-6.4-7-7 4.2-.6 6.4-2.8 7-7Z" /></>,
  "server": <><rect x="3" y="4" width="18" height="7" rx="2" /><rect x="3" y="13" width="18" height="7" rx="2" /><path d="M7 7.5h.01M7 16.5h.01" /></>,
  "cloud": <><path d="M7 18a5 5 0 1 1 .9-9.9A6 6 0 0 1 19 10a4 4 0 0 1-1 8Z" /></>,
  "terminal": <><rect x="3" y="4" width="18" height="16" rx="2" /><path d="m7 9 3 3-3 3M13 15h4" /></>,
  "book": <><path d="M4 5a2 2 0 0 1 2-2h13v16H6a2 2 0 0 0-2 2Z" /><path d="M4 19V5M8 7h7" /></>,
  "plug": <><path d="M9 7V3M15 7V3M7 7h10v4a5 5 0 0 1-10 0Z" /><path d="M12 16v5" /></>,
  "package": <><path d="m12 3 8 4.5v9L12 21l-8-4.5v-9Z" /><path d="m4 7.5 8 4.5 8-4.5M12 12v9" /></>,
  "braces": <><path d="M8 4c-2 0-3 1-3 3v2c0 1.5-1 3-2 3 1 0 2 1.5 2 3v2c0 2 1 3 3 3M16 4c2 0 3 1 3 3v2c0 1.5 1 3 2 3-1 0-2 1.5-2 3v2c0 2-1 3-3 3" /></>,
  "rocket": <><path d="M5 15c-1 1-1.5 3.5-1.5 5.5 2 0 4.5-.5 5.5-1.5M14 4c3-1 5-1 6 0 1 1 1 3 0 6l-6 6-6-6Z" /><circle cx="15" cy="9" r="1.5" /></>,
  "file": <><path d="M14 3H7a2 2 0 0 0-2 2v14a2 2 0 0 0 2 2h10a2 2 0 0 0 2-2V8Z" /><path d="M14 3v5h5" /></>,
  "down": <><path d="m6 9 6 6 6-6" /></>,
  "right": <><path d="m9 6 6 6-6 6" /></>,
  "arrow": <><path d="M5 12h14M13 6l6 6-6 6" /></>,
  "check": <><path d="m5 12 5 5 9-10" /></>,
  "moon": <><path d="M20 14.5A8 8 0 0 1 9.5 4a8 8 0 1 0 10.5 10.5Z" /></>,
  "plus": <><path d="M12 5v14M5 12h14" /></>,
  "minus": <><path d="M5 12h14" /></>,
  "copy": <><rect x="8" y="8" width="12" height="12" rx="2" /><path d="M16 8V6a2 2 0 0 0-2-2H6a2 2 0 0 0-2 2v8a2 2 0 0 0 2 2h2" /></>,
  "search": <><circle cx="11" cy="11" r="7" /><path d="m20 20-3.5-3.5" /></>,
  "menu": <><path d="M4 8h16M4 16h16" /></>,
  "close": <><path d="M6 6l12 12M18 6 6 18" /></>,
  "thumbup": <><path d="M7 10v11H4V10ZM7 10l4-7c1.7 0 2.5 1 2.2 2.6L12.5 9H19a2 2 0 0 1 2 2.3l-1.2 7A2 2 0 0 1 17.8 20H7" /></>,
  "thumbdown": <><path d="M17 14V3h3v11ZM17 14l-4 7c-1.7 0-2.5-1-2.2-2.6l.7-3.4H5a2 2 0 0 1-2-2.3l1.2-7A2 2 0 0 1 6.2 4H17" /></>,
  "lockkey": <><rect x="5" y="11" width="14" height="10" rx="2" /><path d="M8 11V8a4 4 0 0 1 8 0v3M12 15v2" /></>
} satisfies Record<string, ReactNode>;

export type IconName = keyof typeof PATHS;

export function Icon({ name, size = 18, stroke = 1.7, color = 'currentColor' }: { name: IconName; size?: number; stroke?: number; color?: string }) {
  return (
    <svg width={size} height={size} viewBox="0 0 24 24" fill="none" stroke={color} strokeWidth={stroke} strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
      {PATHS[name]}
    </svg>
  );
}

const BOARDS = "M10 20.5C10 14.7 14.7 10 20.5 10L57 10C58.38 10 59.5 11.12 59.5 12.5L59.5 34C59.5 35.38 58.38 36.5 57 36.5L12.5 36.5C11.12 36.5 10 35.38 10 34ZM63.5 12.5C63.5 11.12 64.62 10 66 10L79.5 10C85.3 10 90 14.7 90 20.5L90 57C90 58.38 88.88 59.5 87.5 59.5L66 59.5C64.62 59.5 63.5 58.38 63.5 57ZM40.5 66C40.5 64.62 41.62 63.5 43 63.5L87.5 63.5C88.88 63.5 90 64.62 90 66L90 79.5C90 85.3 85.3 90 79.5 90L43 90C41.62 90 40.5 88.88 40.5 87.5ZM10 43C10 41.62 11.12 40.5 12.5 40.5L34 40.5C35.38 40.5 36.5 41.62 36.5 43L36.5 87.5C36.5 88.88 35.38 90 34 90L20.5 90C14.7 90 10 85.3 10 79.5Z";
const LIGHT = "M40.5 43.5C40.5 41.84 41.84 40.5 43.5 40.5L56.5 40.5C58.16 40.5 59.5 41.84 59.5 43.5L59.5 56.5C59.5 58.16 58.16 59.5 56.5 59.5L43.5 59.5C41.84 59.5 40.5 58.16 40.5 56.5Z";

/** Floor's mark: four boards woven round a lit tile. */
export function Mark({ size = 24, boards = '#F2F4F7', light = '#4CC38A' }: { size?: number; boards?: string; light?: string }) {
  return (
    <svg width={size} height={size} viewBox="10 10 80 80" aria-hidden="true">
      <path fill={boards} d={BOARDS} />
      <path fill={light} d={LIGHT} />
    </svg>
  );
}
