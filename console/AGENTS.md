# Floor console

- The components are the shadcn ui-sdk base (`components.json`): built on `@ui-sdk/react`, in `src/components/ui`, in Floor's look (the tokens in `src/index.css`). Add one with `bunx shadcn@latest add <name>`, then re-skin it with those tokens. Keep a wrapper's props as pages use them.
- Before using ui-sdk, follow the ui-sdk skill if it's installed, and read `node_modules/@ui-sdk/react/docs/llms.txt`. To build a new component, also search `node_modules/@ui-sdk/react/docs/core.md` by heading, and read `rendering.md` next to it.
- The assistant works the page through the UI SDK's agent bridge (`src/lib/agent.ts`), so a control should have an accessible name (a `Label`, a `Field` or an `aria-label`), and a `Select` its options. Mark what a person must press `data-agent-confirm="what it does"` (a red `Button` already is), and what the assistant must not read `data-agent-secret` (one-time secrets, keys) or `data-agent-hidden`.
- `window.agent.snapshot()` in the browser console (development) lists what the assistant sees.
