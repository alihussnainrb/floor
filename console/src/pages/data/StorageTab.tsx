import { Card } from '@/components/ui/card'

const parts = [
  {
    title: 'KV namespaces',
    phase: '2b',
    body: 'Durable key-value storage per project in Postgres, read through Valkey.',
  },
  {
    title: 'Blob storage',
    phase: '2b',
    body: 'An S3 bucket prefix per project: Cloudflare R2 in production, Garage when data must stay in Pakistan.',
  },
  {
    title: 'Job queues and cron',
    phase: '2c',
    body: 'Queues with retries and schedules in Postgres, replacing per-product scheduler sidecars.',
  },
  {
    title: 'Backups',
    phase: '2d',
    body: 'Continuous WAL shipping to R2, restore to any point in the last 7 days, and a monthly restore drill.',
  },
]

export function StorageTab() {
  return (
    <div className="grid grid-cols-[repeat(auto-fit,minmax(260px,1fr))] gap-4">
      {parts.map((p) => (
        <Card key={p.title} className="gap-1.5 px-5 py-4">
          <div className="flex items-center justify-between gap-2">
            <h2 className="m-0 text-base font-bold text-heading">{p.title}</h2>
            <span className="text-[12px] font-semibold text-subtle">Phase {p.phase}</span>
          </div>
          <p className="m-0 text-[13px] text-subtle">{p.body}</p>
        </Card>
      ))}
    </div>
  )
}
