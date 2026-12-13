'use client';

import { ArrowRight, Check, Copy, Terminal, Braces, CodeXml, Workflow } from 'lucide-react';
import { useState } from 'react';
import { Hardware } from './infrastructure';

const installers = {
  'macOS / Linux': 'curl -fsSL https://usefloor.dev/install.sh | sh',
  Windows: 'irm https://usefloor.dev/install.ps1 | iex',
};

const examples = [
  {
    label: 'CLI',
    icon: Terminal,
    file: 'Terminal',
    snippet: [
      '# Check the installation',
      'floor --version',
      '',
      '# Create a project locally',
      'floor new orbit',
      'cd orbit',
    ],
    link: '/docs/start/install',
    action: 'Installation guide',
  },
  {
    label: 'Rust',
    icon: CodeXml,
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
    icon: Braces,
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
    icon: Workflow,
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
  const copyLabel = cli ? 'Copy install command' : 'Copy code';
  const shell = item.file === 'Terminal';
  const lines = cli ? ['# Install the Floor CLI', installers[platform], '', ...item.snippet] : item.snippet;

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
          <Hardware part="terminal" />
          <h2 className="f-h2">
            From terminal <em>to production.</em>
          </h2>
          <p>
            Write a route in Rust and get a typed TypeScript client. Run your project locally, connect your
            editor, and deploy with the CLI.
          </p>
          <a className="f-link" href="/docs/start/first-backend">
            Build your first backend <ArrowRight size={16} />
          </a>
        </div>
        <div className="f-ide">
          <div className="f-tabs f-tab-strip" role="group" aria-label="Code examples">
            {examples.map(({ label, icon: Icon }, i) => (
              <button
                type="button"
                aria-pressed={index === i}
                key={label}
                onClick={() => {
                  setIndex(i);
                  setStatus('');
                }}
              >
                <Icon size={18} />
                {label}
              </button>
            ))}
          </div>
          <div className="f-file">
            <span className="f-dots" aria-hidden="true">
              <i />
              <i />
              <i />
            </span>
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
              <span className="f-filename">{item.file}</span>
            )}
            <button type="button" className="f-copy" onClick={copy} title={copyLabel} aria-label={copyLabel}>
              {status === 'Copied' ? <Check size={16} /> : <Copy size={16} />}
            </button>
          </div>
          <pre key={item.label + platform} data-shell={shell}>
            <code>
              {lines.map((line, i) => (
                <span
                  className="f-line"
                  key={i}
                  data-prefix={shell ? (line && !line.startsWith('#') ? '$' : '') : i + 1}
                >
                  {highlight(line)}
                  {shell && i === lines.length - 1 && <span className="f-caret" />}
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
