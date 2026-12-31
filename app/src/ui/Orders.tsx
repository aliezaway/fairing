import {
  CURRENCIES,
  type DemoOrder,
  VISITOR,
  demoOrders,
  highestRate,
  toRate,
} from '../lib/book.ts';
import { letter } from '../lib/sandbox.ts';
import { RATE_SCALE, type Solution, UNIT } from '../lib/solver.ts';
import { NumberField } from './NumberField.tsx';

interface Props {
  orders: DemoOrder[];
  solution: Solution | null;
  onChange(orders: DemoOrder[]): void;
}

/** Keeps the live run within a minute or two. */
const MOST = 36;
const FIRMS = 12;

export function Orders({ orders, solution, onChange }: Props) {
  const change = (index: number, patch: Partial<DemoOrder>) =>
    onChange(orders.map((o, i) => (i === index ? { ...o, ...patch } : o)));

  const changeCurrency = (index: number, side: 'sell' | 'buy', asset: number) => {
    const next = { ...orders[index]!, [side]: asset };
    // Choosing the currency on the other side swaps the two.
    if (next.sell === next.buy) next[side === 'sell' ? 'buy' : 'sell'] = orders[index]![side];
    const fair = CURRENCIES[next.sell]!.usd / CURRENCIES[next.buy]!.usd;
    const amount = toAmount(Number(next.amount) / UNIT, next.sell);
    change(index, { ...next, amount, minRate: toRate(fair * 0.995) });
  };

  const mine = orders.filter((o) => o.firm === VISITOR);

  const add = () => {
    const extra = demoOrders(FIRMS, 1, Date.now())[orders.length % FIRMS]!;
    onChange([...orders, { ...extra, firm: orders.length % FIRMS }]);
  };

  return (
    <div className="orders">
      <div className="bar">
        <button onClick={() => onChange([...mine, ...demoOrders(FIRMS, 2, Date.now())])}>
          New random orders
        </button>
        <button onClick={add} disabled={orders.length >= MOST}>
          Add an order
        </button>
        <button onClick={() => onChange([...mine, ...demoOrders(FIRMS, 2)])}>Reset</button>
      </div>
      <div className="scroll tall">
        <table>
          <thead>
            <tr>
              <th scope="col">Firm</th>
              <th scope="col">Sells</th>
              <th scope="col">For</th>
              <th scope="col">Lowest rate</th>
              <th scope="col">Batch rate</th>
              <th scope="col">Filled</th>
            </tr>
          </thead>
          <tbody>
            {orders.map((order, i) => {
              const name = `order ${i + 1}`;
              const matched = solution?.groups[order.sell] === solution?.groups[order.buy];
              const rate =
                solution &&
                Number(solution.prices[order.sell]) / Number(solution.prices[order.buy]);
              const filled = solution ? Number(solution.fills[i]) / Number(order.amount) : 0;
              return (
                <tr key={i} className={order.firm === VISITOR ? 'mine' : undefined}>
                  <th scope="row">{letter(order.firm)}</th>
                  <td>
                    <div className="amount">
                      <NumberField
                        label={`Amount, ${name}`}
                        value={Number(order.amount) / UNIT}
                        digits={12}
                        onCommit={(v) => change(i, { amount: toAmount(v, order.sell) })}
                      />
                      <Currency
                        label={`Sells, ${name}`}
                        value={order.sell}
                        onChange={(a) => changeCurrency(i, 'sell', a)}
                      />
                    </div>
                  </td>
                  <td>
                    <Currency
                      label={`Buys, ${name}`}
                      value={order.buy}
                      onChange={(a) => changeCurrency(i, 'buy', a)}
                    />
                  </td>
                  <td className="rate">
                    <NumberField
                      label={`Lowest rate, ${name}`}
                      value={Number(order.minRate) / Number(RATE_SCALE)}
                      digits={5}
                      onCommit={(v) =>
                        change(i, {
                          minRate: toRate(clamp(v, 1e-9, highestRate(order.sell, order.buy))),
                        })
                      }
                    />
                  </td>
                  <td className="number">{matched ? rate?.toPrecision(5) : 'no seller'}</td>
                  <td className="number">
                    <meter value={filled} aria-label={`Filled, ${name}`} />
                    {solution && `${Math.floor(filled * 100)}%`}
                  </td>
                </tr>
              );
            })}
          </tbody>
        </table>
      </div>
    </div>
  );
}

function Currency({
  label,
  value,
  onChange,
}: {
  label: string;
  value: number;
  onChange(asset: number): void;
}) {
  return (
    <select aria-label={label} value={value} onChange={(e) => onChange(Number(e.target.value))}>
      {CURRENCIES.map(({ code }, i) => (
        <option key={code} value={i}>
          {code}
        </option>
      ))}
    </select>
  );
}

/** Whole tokens, and never less than the market's smallest order. */
function toAmount(tokens: number, asset: number): bigint {
  return BigInt(Math.round(clamp(tokens, CURRENCIES[asset]!.smallest, 1e9))) * BigInt(UNIT);
}

function clamp(value: number, low: number, high: number): number {
  return Math.min(Math.max(value, low), high);
}
