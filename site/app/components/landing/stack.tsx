'use client';

import { useEffect, useRef, useState } from 'react';
import { Layers, Pause, Play, Rotate3D, RotateCcw } from 'lucide-react';
import type { Controls, createStack } from './stack-scene';

const paths = [
  'M-70 120 173 242 245 242 455 347',
  'M0 198 128 262 188 262 421 379',
  'M-48 497 207 369 288 369 485 271',
  'M4 579 175 493 175 445 390 338',
  'M66 660 290 548 290 503 452 422',
  'M180 703 322 632 322 585 512 490',
  'M527 432 655 496 712 496 979 630',
  'M525 395 760 513 834 513 1010 601',
  'M547 345 770 233 770 197 1025 69',
  'M580 378 763 286 852 286 1123 150',
  'M514 253 714 153 784 153 982 54',
  'M603 312 772 397 856 397 1076 507',
  'M461 248 320 178 320 128 88 12',
];

export function Circuit() {
  return (
    <svg className="f-circuit" viewBox="0 0 1000 700" aria-hidden="true" fill="none">
      {paths.map((d, i) => (
        <g key={d}>
          <path d={d} stroke="currentColor" strokeWidth="1.15" />
          <path
            d={d}
            className="f-pulse"
            pathLength={100}
            style={{ animationDelay: -i * 1.7 + 's', animationDuration: 5 + (i % 3) * 1.3 + 's' }}
          />
        </g>
      ))}
      {[
        [175, 493],
        [128, 262],
        [207, 369],
        [290, 548],
        [320, 128],
        [322, 585],
        [712, 496],
        [770, 197],
        [852, 286],
        [784, 153],
        [772, 397],
        [834, 513],
      ].map(([x, y]) => (
        <g key={x} transform={'translate(' + x + ' ' + y + ')'}>
          <circle r="9" fill="var(--spark)" opacity=".11" />
          <circle r="3" fill="var(--spark)" />
        </g>
      ))}
    </svg>
  );
}

export function Stack() {
  const canvas = useRef<HTMLCanvasElement>(null);
  const engine = useRef<ReturnType<typeof createStack> | null>(null);
  const controls = useRef<Controls>({ open: true, angle: 0, moving: false, paused: false });
  const pointer = useRef({ x: 0, angle: 0 });
  const [ready, setReady] = useState(false);
  const [open, setOpen] = useState(true);
  const [paused, setPaused] = useState(false);

  useEffect(() => {
    const el = canvas.current!;
    let active = true;
    function lost() {
      engine.current?.dispose();
      engine.current = null;
      setReady(false);
    }
    el.addEventListener('webglcontextlost', lost);
    if (window.WebGL2RenderingContext) {
      void import('./stack-scene')
        .then(({ createStack }) => {
          if (active) engine.current = createStack(el, controls.current, () => setReady(true));
        })
        .catch(lost);
    }
    return () => {
      active = false;
      el.removeEventListener('webglcontextlost', lost);
      engine.current?.dispose();
      engine.current = null;
    };
  }, []);

  function rotate(angle: number) {
    controls.current.angle = angle;
    engine.current?.wake();
  }
  function stop() {
    controls.current.moving = false;
  }
  return (
    <div className="f-stage" data-ready={ready} data-paused={paused || !ready}>
      <Circuit />
      <div
        className="f-machine"
        role="img"
        aria-label="Three layers of the Floor backend, from runtime to services to data"
      >
        <canvas
          ref={canvas}
          aria-hidden="true"
          onPointerDown={(e) => {
            if (e.button !== 0 || !ready) return;
            e.currentTarget.setPointerCapture(e.pointerId);
            controls.current.moving = true;
            pointer.current = { x: e.clientX, angle: controls.current.angle };
          }}
          onPointerMove={(e) => {
            if (controls.current.moving)
              rotate(pointer.current.angle + (e.clientX - pointer.current.x) * 0.012);
          }}
          onPointerCancel={stop}
          onLostPointerCapture={stop}
          onPointerUp={stop}
        />
      </div>
      {ready && (
        <div className="f-model-controls" role="group" aria-label="3D model">
          <button
            type="button"
            onClick={() => rotate(controls.current.angle + Math.PI / 2)}
            title="Drag the model or rotate 90°"
          >
            <Rotate3D size={16} />
            Rotate
          </button>
          <button
            type="button"
            onClick={() => {
              controls.current.open = !open;
              setOpen(!open);
              engine.current?.wake();
            }}
          >
            <Layers size={15} />
            {open ? 'Assemble' : 'Expand'}
          </button>
          <button type="button" aria-label="Reset rotation" title="Reset rotation" onClick={() => rotate(0)}>
            <RotateCcw size={14} />
          </button>
          <button
            type="button"
            className="f-play"
            aria-label={paused ? 'Play motion' : 'Pause motion'}
            title={paused ? 'Play motion' : 'Pause motion'}
            onClick={() => {
              controls.current.paused = !paused;
              setPaused(!paused);
              engine.current?.wake();
            }}
          >
            {paused ? <Play size={14} /> : <Pause size={14} />}
          </button>
        </div>
      )}
    </div>
  );
}
