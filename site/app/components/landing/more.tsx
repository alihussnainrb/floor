import { ArrowUp, ArrowUpRight, GitPullRequest } from 'lucide-react';
import { FloorLogo } from '@/components/logo';
import { siteKind } from '@/lib/seo';
import { REPO, SIGN_IN, START, services } from './data';

const links = {
  Platform: services.map(({ name, href }) => [name, href]),
  Developers: [
    ['Documentation', '/docs'],
    ['Quickstart', '/docs/start/first-backend'],
    ['CLI reference', '/docs/reference/cli'],
    ['MCP server', '/docs/build/mcp'],
    ['Self-hosting', '/docs/ship/self-host'],
    ['llms.txt', '/docs/llms.txt'],
  ],
  Floor: [
    ['Get started', START],
    ['Sign in', SIGN_IN],
    ['Pricing', '/pricing'],
    ['Blog', '/blog'],
    ['Changelog', '/changelog'],
    ['Request a feature', '/feedback'],
    ['GitHub', REPO],
  ],
};

export function Footer() {
  return (
    <footer className="f-footer">
      <div className="f-wrap">
        <div className="f-foot-top">
          <div>
            <a href="/" aria-label="Floor home">
              <FloorLogo className="f-logo" />
            </a>
            <p>
              {siteKind},
              <br />
              built with Rust and Postgres.
            </p>
            <a className="f-contribute" href={REPO + '/pulls'}>
              <GitPullRequest size={15} />
              View pull requests <ArrowUpRight size={13} />
            </a>
          </div>
          {Object.entries(links).map(([heading, list]) => (
            <div key={heading}>
              <h2>{heading}</h2>
              {list.map(([text, url]) => (
                <a key={url} href={url}>
                  {text}
                  {url.startsWith('http') && <ArrowUpRight size={13} />}
                </a>
              ))}
            </div>
          ))}
        </div>
        <div className="f-credit">
          <span>© {new Date().getFullYear()} Floor</span>
          <a href={REPO + '/blob/main/LICENSE'}>Apache 2.0</a>
          <a href="#main">
            Back to top <ArrowUp size={14} />
          </a>
        </div>
      </div>
    </footer>
  );
}
