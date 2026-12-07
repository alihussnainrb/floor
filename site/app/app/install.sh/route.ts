import { readFile } from 'node:fs/promises';
import { join } from 'node:path';

// Floor's one installer (deploy/install-floor.sh), written once at build time to out/install.sh,
// so the site serves it: the floor CLI, and with --server a whole Floor server.
//   curl -fsSL https://floor.yarrel.com/install.sh | sh
//   curl -fsSL https://floor.yarrel.com/install.sh | sh -s -- --server
export const dynamic = 'force-static';

export async function GET() {
  // The build runs in site/app.
  const script = await readFile(join(process.cwd(), '..', '..', 'deploy', 'install-floor.sh'), 'utf8');
  return new Response(script, {
    headers: { 'content-type': 'text/x-shellscript; charset=utf-8' },
  });
}
