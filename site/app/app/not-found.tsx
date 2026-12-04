import Link from 'next/link';

export default function NotFound() {
  return (
    <main className="flex flex-1 flex-col items-center justify-center gap-4 p-8 text-center">
      <p className="text-sm font-medium text-floor-accent">404</p>
      <h1 className="text-3xl font-semibold tracking-tight">No such docs page</h1>
      <p className="text-fd-muted-foreground">It may have moved. Search the docs, or start from the top.</p>
      <Link
        href="/docs"
        className="rounded-full bg-fd-primary px-4 py-2 text-sm font-medium text-fd-primary-foreground"
      >
        Floor docs
      </Link>
    </main>
  );
}
