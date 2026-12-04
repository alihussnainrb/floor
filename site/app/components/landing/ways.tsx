'use client';

import { useState } from 'react';
import { FloorArt } from './floor-art';
import { Icon } from './icons';
import { AgentMock, ConsoleMock } from './mocks';

/** One project, two ways in: the console, or an agent through MCP. */
export function Ways() {
  const [way, setWay] = useState<'console' | 'agent'>('console');
  return (
    <section className="f-sec" id="product">
      <div className="f-wrap f-center">
        <p className="f-eye">
          <i />
          One project, two ways in
        </p>
        <h2 className="f-h2">
          You use the console. <span>Your agent uses the same Floor.</span>
        </h2>
        <p className="f-sub">
          Both see the same devices and change them the same way. People sign in; agents get a token that
          reaches only what you list.
        </p>
        <div className="f-seg" role="tablist" aria-label="Way in">
          <button
            type="button"
            role="tab"
            id="f-tab-console"
            aria-selected={way === 'console'}
            aria-controls="f-way"
            onClick={() => setWay('console')}
          >
            <Icon name="devices" size={16} />
            Console
          </button>
          <button
            type="button"
            role="tab"
            id="f-tab-agent"
            aria-selected={way === 'agent'}
            aria-controls="f-way"
            onClick={() => setWay('agent')}
          >
            <Icon name="terminal" size={16} />
            Agent
          </button>
        </div>
      </div>
      <div className="f-ways">
        <FloorArt />
        <div className="f-wrap" id="f-way" role="tabpanel" aria-labelledby={way === 'console' ? 'f-tab-console' : 'f-tab-agent'}>
          {way === 'console' ? <ConsoleMock /> : <AgentMock />}
        </div>
      </div>
    </section>
  );
}
