'use client';

import { useState } from 'react';
import Image from 'next/image';
import { ChevronLeft, ChevronRight, LampWallDown, Radio } from 'lucide-react';

// Sample readings, positioned on the 1536 × 1024 street scene.
const lights = [
  {
    id: 'GLB-0577',
    label: 'above',
    x: 724,
    y: 351,
    power: 86,
    history: '0,22 7,18 14,19 21,10 28,14 35,10 42,15 49,12 56,14 63,6 70,9 77,4',
  },
  {
    id: 'GLB-0578',
    label: 'end',
    x: 1132,
    y: 382,
    power: 83,
    history: '0,16 7,14 14,9 21,14 28,10 35,16 42,8 49,11 56,6 63,10 70,14 77,12',
  },
  {
    id: 'GLB-0579',
    label: 'below',
    x: 903,
    y: 588,
    power: 88,
    history: '0,20 7,17 14,11 21,16 28,10 35,14 42,8 49,6 56,9 63,5 70,8 77,4',
  },
  {
    id: 'GLB-0580',
    label: 'right',
    x: 450,
    y: 650,
    power: 81,
    history: '0,6 7,10 14,9 21,13 28,8 35,13 42,11 49,16 56,9 63,16 70,14 77,19',
  },
];

function position(light: (typeof lights)[number]) {
  return { left: (light.x / 1536) * 100 + '%', top: (light.y / 1024) * 100 + '%' };
}

export function FleetDemo() {
  const [index, setIndex] = useState(0);
  const selected = lights[index];
  const step = (by: number) => setIndex((i) => (i + by + lights.length) % lights.length);

  return (
    <figure className="f-scene" aria-label="Streetlight fleet demo with sample power readings">
      <div className="f-map">
        <Image alt="" src="/street-lights.webp" width={1536} height={1024} preload />
        {lights.map((light, i) => (
          <button
            key={light.id}
            type="button"
            className="f-lamp"
            style={position(light)}
            aria-label={'Inspect streetlight ' + light.id}
            aria-pressed={index === i}
            onClick={() => setIndex(i)}
          />
        ))}
        <div
          className="f-anchor"
          data-label={selected.label}
          style={position(selected)}
          role="status"
          aria-atomic="true"
        >
          <div key={selected.id} className="f-reading">
            <div className="f-reading-head">
              <LampWallDown size={16} aria-hidden />
              <b className="f-mono">{selected.id}</b>
              <span>Online</span>
            </div>
            <div className="f-reading-value">
              <div>
                <small>Power draw</small>
                {selected.power} <span>W</span>
              </div>
              <svg viewBox="0 0 78 32" width="78" height="32" aria-hidden="true">
                <defs>
                  <linearGradient id="power" x1="0" x2="0" y1="0" y2="1">
                    <stop stopColor="currentColor" stopOpacity=".3" />
                    <stop offset="1" stopColor="currentColor" stopOpacity="0" />
                  </linearGradient>
                </defs>
                <polygon points={'0,32 ' + selected.history + ' 77,32'} fill="url(#power)" />
                <polyline
                  points={selected.history}
                  fill="none"
                  stroke="currentColor"
                  strokeWidth="1.6"
                  strokeLinejoin="round"
                />
              </svg>
            </div>
          </div>
        </div>
      </div>
      <figcaption className="f-demo-controls">
        <Radio size={16} aria-hidden />
        <span>
          Street lights <span>/</span> Demo
        </span>
        <button type="button" onClick={() => step(-1)} aria-label="Previous streetlight">
          <ChevronLeft size={16} />
        </button>
        <button type="button" onClick={() => step(1)} aria-label="Next streetlight">
          <ChevronRight size={16} />
        </button>
      </figcaption>
    </figure>
  );
}
