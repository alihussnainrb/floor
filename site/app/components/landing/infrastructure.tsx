// Two projections of the same node, clustered for hosted Floor and stacked for a local server.
function Node({ x, y, count }: { x: number; y: number; count: number }) {
  return (
    <g transform={'translate(' + x + ' ' + y + ')'} strokeLinejoin="round">
      {Array.from({ length: count }, (_, i) => (
        <g key={i} transform={'translate(0 ' + -i * 22 + ')'}>
          <path d="M-60 0 0 30 60 0V17L0 47 -60 17Z" fill="#101623" stroke="#53617b" />
          <path d="M0 30 60 0V17L0 47Z" fill="#192742" stroke="#566589" />
          <path d="M-60 0 0-30 60 0 0 30Z" fill="#242c3a" stroke="#7c889e" />
          <path d="M-60 14 0 44 60 14" stroke="#4893ff" strokeWidth="2" />
          {[-48, -42, -36].map((dx) => (
            <circle key={dx} cx={dx} cy={36 + dx / 2} r="1.4" fill="#8fcdff" />
          ))}
          {Array.from({ length: 16 }, (_, k) => (
            <path
              key={k}
              d={'M' + (8 + k * 3) + ' ' + (29 - k * 1.5) + 'v8'}
              stroke="#6897dc"
              opacity=".65"
            />
          ))}
        </g>
      ))}
      <path
        d="M-31 0 0-15.5 31 0 0 15.5Z"
        transform={'translate(0 ' + -22 * (count - 1) + ')'}
        stroke="#6e9dff"
        fill="#244caa"
      />
    </g>
  );
}

export function Infrastructure({ hosted = false }: { hosted?: boolean }) {
  return (
    <div className="f-hardware" aria-hidden="true">
      <svg viewBox="0 0 560 246" fill="none">
        <g stroke="#425780" opacity=".46" strokeWidth=".8">
          {Array.from({ length: 23 }, (_, i) => (
            <path key={i} d={'M-80 ' + (i * 28 - 350) + 'l720 360 M-80 ' + (i * 28 + 10) + 'l720 -360'} />
          ))}
        </g>
        <g stroke="#5e99ff" strokeWidth="1.4">
          <path d="M-6 219 153 139 210 139 395 46 478 46 574 -2 M13 -8 131 51 207 51 401 148 452 148 564 204" />
          <path
            className="f-connect"
            d="M-6 219 153 139 210 139 395 46 478 46 574 -2 M13 -8 131 51 207 51 401 148 452 148 564 204"
            strokeWidth="3"
            stroke="#cbecff"
            strokeDasharray="14 150"
          />
        </g>
        {hosted ? (
          <>
            <Node x={280} y={78} count={2} />
            <Node x={155} y={132} count={2} />
            <Node x={405} y={132} count={2} />
            <Node x={280} y={186} count={2} />
          </>
        ) : (
          <g transform="translate(280 158) scale(1.36)">
            <Node x={0} y={0} count={4} />
          </g>
        )}
      </svg>
    </div>
  );
}
