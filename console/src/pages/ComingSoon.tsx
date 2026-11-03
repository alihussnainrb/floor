import { CheckIcon } from 'lucide-react'
import { Link } from 'react-router'

import { PageHeader } from '@/components/layout/PageHeader'
import { Badge } from '@/components/ui/badge'
import { Card, CardContent, CardHeader, CardTitle } from '@/components/ui/card'
import type { Section } from '@/lib/sections'

/** Placeholder for console sections whose backend module hasn't shipped yet. */
export function ComingSoon({ section }: { section: Section }) {
  return (
    <>
      <PageHeader
        title={section.label}
        description={section.summary}
        actions={<Badge tone="brand">Arrives in Phase {section.phase}</Badge>}
      />
      <Card className="max-w-[720px]">
        <CardHeader>
          <CardTitle>What this section will do</CardTitle>
        </CardHeader>
        <CardContent className="flex flex-col gap-4">
          <ul className="m-0 flex list-none flex-col gap-2.5 p-0">
            {section.bullets?.map((b) => (
              <li key={b} className="flex items-start gap-2.5">
                <CheckIcon className="mt-0.5 size-4 shrink-0 text-brand" aria-hidden="true" />
                <span className="text-foreground">{b}</span>
              </li>
            ))}
          </ul>
          <p className="m-0 border-t border-divider pt-4 text-[13px] text-muted-foreground">
            The screens for this section are designed and approved; they're built when the{' '}
            {section.label.toLowerCase()} module lands in floord, so they show real data from day
            one. Until then, use <Link to="/projects">Projects</Link> and the{' '}
            <span className="font-mono">floor</span> CLI.
          </p>
        </CardContent>
      </Card>
    </>
  )
}
