import { useState } from 'react';
import { CURRENCIES, type DemoOrder, usdValue } from '../lib/book.ts';
import type { Solution } from '../lib/solver.ts';
import { type Summary, dollars } from '../lib/story.ts';

export type View = 'alone' | 'together';

interface Props {
  orders: DemoOrder[];
  result: { solution: Solution; alone: bigint[]; summary: Summary } | null;
  view: View;
  onView(view: View): void;
}

interface Point {
  x: number;
  y: number;
}

const SIZE = 480;
const RADIUS = 178;
const NODE = 32;
const WIDEST = 24;

/** Money flowing between currencies: gray is what firms offered, blue is what trades. */
export function Ring({ orders, result, view, onView }: Props) {
  const [hovered, setHovered] = useState<string | null>(null);
  const fills = view === 'together' ? result?.solution.fills : result?.alone;
  const flows = collect(orders, fills);
  const largest = Math.max(...flows.map((f) => f.offered), 1);
  const active = flows.find((f) => f.id === hovered);
  const share = (value: number) =>
    result ? `${((value / result.summary.offered) * 100).toFixed(0)}%` : '';

  return (
    <div className="ring">
      <div className="views" role="radiogroup" aria-label="How the orders are matched">
        <button role="radio" aria-checked={view === 'alone'} onClick={() => onView('alone')}>
          Each pair alone
          <strong>{share(result?.summary.pairByPair ?? 0)}</strong>
          <span>{result && dollars(result.summary.pairByPair)} trades</span>
        </button>
        <button role="radio" aria-checked={view === 'together'} onClick={() => onView('together')}>
          One batch
          <strong>{share(result?.summary.together ?? 0)}</strong>
          <span>{result && dollars(result.summary.together)} trades</span>
        </button>
      </div>

      <svg
        viewBox={`0 0 ${SIZE} ${SIZE}`}
        role="img"
        aria-label="Value offered and traded between currencies"
      >
        {flows.map((flow) => {
          const { path, head } = arrow(place(flow.sell), place(flow.buy));
          const width = (value: number) => (value > 0 ? 2 + (WIDEST - 2) * (value / largest) : 0);
          return (
            <g
              key={flow.id}
              className={hovered && hovered !== flow.id ? 'flow dim' : 'flow'}
              onPointerEnter={() => setHovered(flow.id)}
              onPointerLeave={() => setHovered(null)}
            >
              <path className="target" d={path} />
              <path className="offered" d={path} style={{ strokeWidth: width(flow.offered) }} />
              <path className="traded" d={path} style={{ strokeWidth: width(flow.traded) }} />
              <path
                className={flow.traded > 0 ? 'head traded' : 'head'}
                d={head(width(flow.offered))}
              />
            </g>
          );
        })}
        {CURRENCIES.map(({ code }, i) => {
          const { x, y } = place(i);
          return (
            <g key={code} className="node">
              <circle cx={x} cy={y} r={NODE} />
              <text x={x} y={y}>
                {code}
              </text>
            </g>
          );
        })}
      </svg>

      <p className="reading" aria-live="polite">
        {active ? (
          <>
            <b>
              {CURRENCIES[active.sell]!.code} to {CURRENCIES[active.buy]!.code}
            </b>
            : {dollars(active.offered)} offered, {dollars(active.traded)} trades
          </>
        ) : (
          <>
            <i className="key offered" /> offered <i className="key traded" /> trades. Point at an
            arrow for amounts.
          </>
        )}
      </p>
    </div>
  );
}

function collect(orders: DemoOrder[], fills: bigint[] | undefined) {
  const flows = new Map<
    string,
    { id: string; sell: number; buy: number; offered: number; traded: number }
  >();
  orders.forEach(({ sell, buy, amount }, i) => {
    const id = `${sell}-${buy}`;
    const flow = flows.get(id) ?? { id, sell, buy, offered: 0, traded: 0 };
    flow.offered += usdValue(sell, amount);
    flow.traded += usdValue(sell, fills?.[i] ?? 0n);
    flows.set(id, flow);
  });
  // Wide arrows first, so that they do not cover the narrow ones.
  return [...flows.values()].sort((a, b) => b.offered - a.offered);
}

function place(index: number): Point {
  const angle = (index / CURRENCIES.length) * 2 * Math.PI - Math.PI / 2;
  return { x: SIZE / 2 + RADIUS * Math.cos(angle), y: SIZE / 2 + RADIUS * Math.sin(angle) + 12 };
}

/** A curve that always bends to the same side, so opposite directions stay apart. */
function arrow(from: Point, to: Point) {
  const dx = to.x - from.x;
  const dy = to.y - from.y;
  const bend = 0.2;
  const control = { x: (from.x + to.x) / 2 + dy * bend, y: (from.y + to.y) / 2 - dx * bend };
  const start = toward(from, control, NODE + 5);
  const tip = toward(to, control, NODE + 5);
  const end = toward(tip, control, 13);
  const path = `M${start.x},${start.y}Q${control.x},${control.y} ${end.x},${end.y}`;
  const head = (width: number) => {
    const half = Math.max(6, width / 2 + 4);
    const length = Math.hypot(tip.x - end.x, tip.y - end.y);
    const nx = -(tip.y - end.y) / length;
    const ny = (tip.x - end.x) / length;
    return `M${tip.x},${tip.y}L${end.x + nx * half},${end.y + ny * half}L${end.x - nx * half},${end.y - ny * half}Z`;
  };
  return { path, head };
}

function toward(from: Point, to: Point, distance: number): Point {
  const length = Math.hypot(to.x - from.x, to.y - from.y);
  return {
    x: from.x + ((to.x - from.x) / length) * distance,
    y: from.y + ((to.y - from.y) / length) * distance,
  };
}
