import { useId } from "react";
import type { McpClient } from "@/bindings";

/** A small, simplified mark for each AI app Recall can connect to, so the
 * list reads at a glance. Drawn here (not fetched) to stay offline and light;
 * Claude's two apps share Claude's mark. */
export function AppMark({ client }: { client: McpClient }) {
  const id = useId();
  return (
    <svg
      className="app-mark"
      viewBox="0 0 20 20"
      width="20"
      height="20"
      aria-hidden="true"
    >
      {mark(client, id)}
    </svg>
  );
}

function mark(client: McpClient, id: string) {
  switch (client) {
    case "claude_desktop":
    case "claude_code":
      return <ClaudeBurst />;
    case "gemini_cli":
      return (
        <>
          <defs>
            <linearGradient id={id} x1="2" y1="18" x2="18" y2="2">
              <stop offset="0" stopColor="#1C7DFF" />
              <stop offset="0.55" stopColor="#8E6FE0" />
              <stop offset="1" stopColor="#E0687A" />
            </linearGradient>
          </defs>
          <path
            fill={`url(#${id})`}
            d="M10 1.5c.7 4.6 3.9 7.8 8.5 8.5-4.6.7-7.8 3.9-8.5 8.5-.7-4.6-3.9-7.8-8.5-8.5 4.6-.7 7.8-3.9 8.5-8.5Z"
          />
        </>
      );
    case "antigravity":
      return (
        <>
          <defs>
            <linearGradient id={id} x1="3" y1="16" x2="17" y2="16">
              <stop offset="0" stopColor="#3B82F6" />
              <stop offset="0.35" stopColor="#22B07D" />
              <stop offset="0.7" stopColor="#F2B530" />
              <stop offset="1" stopColor="#EA5A47" />
            </linearGradient>
          </defs>
          <path
            fill="none"
            stroke={`url(#${id})`}
            strokeWidth="2.6"
            strokeLinecap="round"
            d="M3.5 16.5C5 9.5 7.2 4 10 4s5 5.5 6.5 12.5"
          />
        </>
      );
    case "codex":
      return (
        <>
          <rect width="20" height="20" rx="5" className="app-mark-tile" />
          <path
            className="app-mark-ink"
            fill="none"
            strokeWidth="1.7"
            strokeLinecap="round"
            strokeLinejoin="round"
            d="m6 7 3 3-3 3M10.5 13.5H14"
          />
        </>
      );
    case "cursor":
      return (
        <>
          <rect width="20" height="20" rx="5" className="app-mark-tile" />
          <path
            className="app-mark-fill"
            d="M6.2 5.4 14.6 9.2 10.8 10.6 9.4 14.4Z"
          />
        </>
      );
  }
}

/** Claude's sunburst: uneven rays from a common centre. */
function ClaudeBurst() {
  const rays = [7.6, 6.2, 7.9, 5.8, 7.4, 6.6, 8, 6, 7.2, 6.4, 7.8, 5.9];
  return (
    <g stroke="#D97757" strokeWidth="1.9" strokeLinecap="round">
      {rays.map((length, i) => {
        const angle = (i / rays.length) * Math.PI * 2 - Math.PI / 2;
        const inner = 1.4;
        return (
          <line
            key={i}
            x1={10 + Math.cos(angle) * inner}
            y1={10 + Math.sin(angle) * inner}
            x2={10 + Math.cos(angle) * length}
            y2={10 + Math.sin(angle) * length}
          />
        );
      })}
    </g>
  );
}
