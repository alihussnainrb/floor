'use client';

import { ArrowRight, Check, Copy, Terminal } from 'lucide-react';
import { useState } from 'react';

const installers = {
  'macOS / Linux': 'curl -fsSL https://usefloor.dev/install.sh | sh',
  Windows: 'irm https://usefloor.dev/install.ps1 | iex',
};

const examples = [
  {
    label: 'CLI',
    file: 'Terminal',
    snippet: [
      '# Check the installation',
      'floor --version',
      '',
      '# Create a project locally',
      'floor new trails',
      'cd trails',
    ],
    link: '/docs/start/install',
    action: 'Installation guide',
  },
  {
    label: 'Rust',
    file: 'api/hello.rs',
    snippet: [
      'use floor::prelude::*;',
      '',
      '#[get(public)]',
      'pub async fn get(_cx: Cx) -> Result<String> {',
      '    Ok("Hello from Floor".into())',
      '}',
    ],
    link: '/docs/build/routes',
    action: 'Write your first route',
  },
  {
    label: 'TypeScript',
    file: 'web/src/app.ts',
    snippet: [
      "import { api } from './floor.gen'",
      '',
      '// Call the public Rust route',
      'const greeting = await api.hello.get()',
      '',
      'console.log(greeting)',
    ],
    link: '/docs/build/dashboard-client',
    action: 'Generate a client',
  },
  {
    label: 'MCP',
    file: 'Terminal',
    snippet: [
      '# Connect Claude Code',
      'claude mcp add --transport http floor https://app.usefloor.dev/mcp',
      '',
      '# See settings for other tools',
      'floor mcp config',
    ],
    link: '/docs/build/mcp',
    action: 'Connect your editor',
  },
];

function highlight(line: string) {
  if (/^(# |\/\/)/.test(line)) return <span className="f-comment">{line}</span>;
  return line
    .split(/("[^"]*"|'[^']*'|\b(?:use|pub|async|fn|const|await|from|import|floor|curl|irm|claude|cd)\b)/g)
    .map((word, i) =>
      i % 2 ? (
        <span className={/^["']/.test(word) ? 'f-string' : 'f-keyword'} key={i}>
          {word}
        </span>
      ) : (
        word
      ),
    );
}

export function Developer() {
  const [index, setIndex] = useState(0);
  const [platform, setPlatform] = useState<keyof typeof installers>('macOS / Linux');
  const [status, setStatus] = useState('');
  const item = examples[index];
  const cli = index === 0;
  const lines = cli ? [installers[platform], '', ...item.snippet] : item.snippet;

  async function copy() {
    try {
      await navigator.clipboard.writeText(cli ? installers[platform] : lines.join('\n'));
      setStatus('Copied');
    } catch {
      setStatus('Select the code to copy it manually.');
    }
  }

  return (
    <section className="f-dev" id="developers">
      <div className="f-wrap f-section">
        <div className="f-dev-copy">
          <h2 className="f-h2">
            From terminal <em>to production.</em>
          </h2>
          <p>
            Write a Rust route and Floor generates a typed client for your frontend. Run locally, connect your
            editor, and ship from the CLI.
          </p>
          <a className="f-link" href="/docs/start/first-backend">
            Build your first backend <ArrowRight size={16} />
          </a>
        </div>
        <div className="f-ide">
          <div className="f-tabs" role="group" aria-label="Code examples">
            {examples.map(({ label }, i) => (
              <button
                type="button"
                aria-pressed={index === i}
                key={label}
                onClick={() => {
                  setIndex(i);
                  setStatus('');
                }}
              >
                {label}
              </button>
            ))}
          </div>
          <div className="f-file">
            <Terminal size={17} />
            {cli ? (
              <div role="group" aria-label="CLI installer">
                {(Object.keys(installers) as (keyof typeof installers)[]).map((os) => (
                  <button
                    key={os}
                    type="button"
                    aria-pressed={platform === os}
                    onClick={() => {
                      setPlatform(os);
                      setStatus('');
                    }}
                  >
                    {os}
                  </button>
                ))}
              </div>
            ) : (
              item.file
            )}
            <button
              type="button"
              className="f-copy"
              onClick={copy}
              aria-label={cli ? 'Copy install command' : 'Copy code'}
            >
              {status === 'Copied' ? <Check size={16} /> : <Copy size={16} />}
            </button>
          </div>
          <pre>
            <code>
              {lines.map((line, i) => (
                <span className="f-line" key={i}>
                  {highlight(line)}
                  {'\n'}
                </span>
              ))}
            </code>
          </pre>
          <div className="f-code-foot">
            <a href={item.link}>
              {item.action} <ArrowRight size={14} />
            </a>
            <span role="status">{status}</span>
          </div>
        </div>
      </div>
    </section>
  );
}
