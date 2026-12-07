import { readFile } from 'node:fs/promises';
import { join } from 'node:path';

// Floor's server installer (deploy/install-server.sh), written once at build time to
// out/install-server.sh, so the landing page serves it:
//   curl -fsSL https://floor.yarrel.com/install-server.sh | sudo bash
export const dynamic = 'force-static';

export async function GET() {
  // The build runs in site/app.
  const script = await readFile(join(process.cwd(), '..', '..', 'deploy', 'install-server.sh'), 'utf8');
  return new Response(script, {
    headers: { 'content-type': 'text/x-shellscript; charset=utf-8' },
  });
}
