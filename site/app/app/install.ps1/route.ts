import { readFile } from 'node:fs/promises';
import { join } from 'node:path';

// The floor CLI's installer for Windows (deploy/install-floor.ps1), written once at build time
// to out/install.ps1, so the site serves it:
//   irm https://floor.yarrel.com/install.ps1 | iex
export const dynamic = 'force-static';

export async function GET() {
  // The build runs in site/app.
  const script = await readFile(join(process.cwd(), '..', '..', 'deploy', 'install-floor.ps1'), 'utf8');
  return new Response(script, {
    headers: { 'content-type': 'text/plain; charset=utf-8' },
  });
}
