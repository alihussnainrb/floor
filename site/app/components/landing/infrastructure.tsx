import Image from 'next/image';
import './infrastructure.css';

// Traces share the perspective of the rendered base. Reuse the artwork in
// each scene so switching services never has to start another WebGL context.
const traces = [
  'M298 217 179 157H97L5 111',
  'M275 219 151 219 83 185H-5',
  'M274 244 177 244 109 278H-5',
  'M278 262 107 348H-5',
  'M284 275 199 318V348L65 415',
  'M308 288 234 325V383L192 404',
];

function Circuit() {
  return (
    <svg aria-hidden="true" className="f-board-traces" viewBox="0 0 600 400" fill="none">
      {[0, 1].map((side) => (
        <g key={side} transform={side ? 'translate(600 0) scale(-1 1)' : undefined}>
          {traces.map((d, i) => (
            <g key={d}>
              <path d={d} stroke="currentColor" />
              <path
                className="f-signal"
                d={d}
                pathLength="100"
                style={{ animationDelay: (i + side) * 0.13 + 's' }}
              />
            </g>
          ))}
          {[
            [97, 157],
            [83, 185],
            [109, 278],
            [107, 348],
            [199, 348],
            [234, 383],
          ].map(([x, y]) => (
            <circle key={x} cx={x} cy={y} r="2.25" />
          ))}
        </g>
      ))}
    </svg>
  );
}

export type Part =
  | 'manual'
  | 'cloud'
  | 'local'
  | 'core'
  | 'terminal'
  | 'question'
  | 'deploys'
  | 'database'
  | 'auth'
  | 'realtime'
  | 'ai'
  | 'devices';

export function Hardware({ part }: { part: Part }) {
  return (
    <div className="f-hardware" data-part={part} aria-hidden="true">
      {part !== 'question' && part !== 'terminal' && <Circuit key={part} />}
      <Image
        key={part}
        src={'/hardware/' + part + '.webp'}
        alt=""
        width={760}
        height={760}
        loading={part === 'manual' ? 'eager' : 'lazy'}
        draggable={false}
      />
    </div>
  );
}
