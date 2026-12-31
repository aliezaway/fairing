import { useCallback, useEffect, useState } from 'react';
import { type CostRow, SIZES, liveCosts } from '../lib/rates.ts';

export function Costs() {
  const [rows, setRows] = useState<CostRow[] | null>(null);
  const [failed, setFailed] = useState(false);

  const load = useCallback(() => {
    setFailed(false);
    liveCosts().then(setRows, () => setFailed(true));
  }, []);
  useEffect(load, [load]);

  return (
    <section>
      <h2>What an exchange costs today</h2>
      <p className="intro">
        The share of your money you lose by swapping on Stellar’s built-in exchange right now,
        compared with the rate for ten units. When few people trade a pair, a larger amount finds
        almost nobody on the other side.
      </p>
      {failed ? (
        <p className="notice">
          Horizon did not answer. <button onClick={load}>Try again</button>
        </p>
      ) : (
        <div className="scroll">
          <table className="costs" aria-busy={!rows}>
            <thead>
              <tr>
                <th scope="col">Swap</th>
                {SIZES.map((size) => (
                  <th scope="col" key={size}>
                    {size.toLocaleString('en-US')}
                  </th>
                ))}
              </tr>
            </thead>
            <tbody>
              {(rows ?? placeholder).map((row, i) => (
                <tr key={i}>
                  <th scope="row">{rows ? `${row.sell} to ${row.buy}` : 'Loading'}</th>
                  {row.loss.map((loss, j) => (
                    <td key={j} style={{ '--share': loss ?? 0 } as React.CSSProperties}>
                      {!rows
                        ? ''
                        : loss === null
                          ? 'no route'
                          : `${(loss * 100).toFixed(loss < 0.1 ? 2 : 0)}%`}
                    </td>
                  ))}
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      )}
      <p className="small">
        Live quotes from Horizon for the classic order book and pools. Contract-based exchanges such
        as Soroswap, Aquarius and Curve are not included and may be cheaper.
      </p>
    </section>
  );
}

const placeholder: CostRow[] = Array.from({ length: 6 }, () => ({
  sell: '',
  buy: '',
  loss: SIZES.map(() => null),
}));
