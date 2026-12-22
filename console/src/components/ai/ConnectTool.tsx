import { useState } from 'react'

import { AiToolLogo } from '@/components/brand/AiToolLogos'
import { CopyBlock } from '@/components/CopyBlock'
import { Card, CardHeader, CardTitle } from '@/components/ui/card'
import { Select } from '@/components/ui/select'
import { ToggleGroup, ToggleGroupItem } from '@/components/ui/toggle-group'
import { TOOLS, type Tool, setup } from '@/lib/ai-tools'
import { FLOOR_DOCS } from '@/lib/floor'

const BRANDS: Partial<Record<Tool, Parameters<typeof AiToolLogo>[0]['brand']>> = {
  claude: 'claude-code',
  codex: 'codex',
  cursor: 'cursor',
  opencode: 'opencode',
  gemini: 'gemini',
  windsurf: 'windsurf',
}

function ToolLabel({ id, label }: { id: Tool; label: string }) {
  const brand = BRANDS[id]
  return (
    <span className="flex items-center gap-2">
      {brand ? <AiToolLogo brand={brand} className="size-3.5" /> : null}
      {label}
    </span>
  )
}

/** Floor's MCP server, set up in the AI tool someone uses: signing in with their browser, or with a token. */
export function ConnectTool({ endpoint }: { endpoint: string }) {
  const [tool, setTool] = useState<Tool>('claude')
  const [way, setWay] = useState<'browser' | 'token'>('browser')
  const url = `${endpoint}/mcp`
  const s = setup(tool, url)
  return (
    <Card aria-labelledby="connect-tool" className="gap-0 overflow-hidden p-0">
      <CardHeader className="border-b border-divider">
        <CardTitle id="connect-tool">Connect a tool</CardTitle>
        <ToggleGroup type="single" variant="segment" size="sm" value={way} onValueChange={(v) => v && setWay(v as 'browser' | 'token')} aria-label="How it signs in">
          <ToggleGroupItem value="browser">Browser sign-in</ToggleGroupItem>
          <ToggleGroupItem value="token">Token</ToggleGroupItem>
        </ToggleGroup>
      </CardHeader>
      <div className="flex flex-col gap-3 px-4 py-4">
        <ToggleGroup type="single" variant="segment" size="sm" value={tool} onValueChange={(v) => v && setTool(v as Tool)} aria-label="Which tool" className="self-start @max-[700px]/pane:hidden">
          {TOOLS.map((t) => (
            <ToggleGroupItem key={t.id} value={t.id}>
              <ToolLabel id={t.id} label={t.label} />
            </ToggleGroupItem>
          ))}
        </ToggleGroup>
        {/* Eight in one control don't fit a phone. */}
        <div className="@min-[700px]/pane:hidden">
          <Select aria-label="Which tool" value={tool} onValueChange={(v) => setTool(v as Tool)} className="w-full" options={TOOLS.map((t) => ({ value: t.id, label: <ToolLabel id={t.id} label={t.label} /> }))} />
        </div>
        <CopyBlock text={way === 'browser' ? s.browser : s.token} label="the setup" />
        <p className="m-0 text-[13.5px] text-muted-foreground">
          {way === 'browser' ? (
            <>{s.browserNote} Floor opens in your browser and asks what it may do.</>
          ) : (
            <>
              Make a Look only token unless the tool should change things. <code className="font-mono text-[13px]">floor mcp config</code> prints this too.
            </>
          )}{' '}
          To check it, ask the tool to call <code className="font-mono text-[13px]">whoami</code>.{' '}
          <a href={`${FLOOR_DOCS}/build/mcp`} target="_blank" rel="noreferrer">
            The guide, tool by tool
          </a>
        </p>
      </div>
    </Card>
  )
}
