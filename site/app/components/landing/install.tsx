'use client';

import { Check, Copy } from 'lucide-react';
import { useState } from 'react';

const installers = {
  'macOS / Linux': 'curl -fsSL https://usefloor.dev/install.sh | sh',
  Windows: 'irm https://usefloor.dev/install.ps1 | iex',
};

export function Install() {
  const [platform, setPlatform] = useState<keyof typeof installers>('macOS / Linux');
  const [status, setStatus] = useState('');
  const command = installers[platform];

  async function copy() {
    try {
      await navigator.clipboard.writeText(command);
      setStatus('Copied');
    } catch {
      setStatus('Select the command below to copy it manually.');
    }
  }

  return (
    <div className="f-install">
      <div className="f-shell">
        <div className="f-seg" role="group" aria-label="CLI installer">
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
        <button type="button" onClick={copy} aria-label="Copy install command">
          {status === 'Copied' ? <Check size={16} /> : <Copy size={16} />}
        </button>
      </div>
      <span role="status">{status}</span>
      <pre>
        {platform === 'Windows' ? '# PowerShell' : '# Terminal'}
        <code>{command}</code>
      </pre>
      <pre>
        # Open a new terminal
        <code>{'floor login\nfloor projects create street-lights --name "Street lights"'}</code>
      </pre>
    </div>
  );
}
