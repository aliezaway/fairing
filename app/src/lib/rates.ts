/**
 * What it costs to exchange stablecoins on Stellar's built-in exchange right
 * now, from Horizon's public quotes. Covers the classic order book and classic
 * pools only, not contract-based exchanges such as Soroswap, Aquarius or Curve.
 */
const HORIZON = 'https://horizon.stellar.org';

/** Each issuer is listed in the stellar.toml of the company's own domain. */
const ISSUERS: Record<string, string> = {
  USDC: 'GA5ZSEJYB37JRC5AVCIA5MOP4RHTM335X2KGX3IHOJAPP5RE34K4KZVN',
  EURC: 'GDHU6WRG4IEQXM5NZ4BMPKOXHW76MZM4Y2IEMFDVXBSDP6SJY4ITNPP2',
  AUDD: 'GDC7X2MXTYSAKUUGAIQ7J7RPEIM7GXSAIWFYWWH4GLNFECQVJJLB2EEU',
  ZARZ: 'GAROH4EV3WVVTRQKEY43GZK3XSRBEYETRVZ7SVG5LHWOAANSMCTJBB3U',
};

export const SIZES = [1_000, 10_000, 50_000, 100_000];
const REFERENCE = 10;

const DIRECTIONS: [string, string][] = [
  ['USDC', 'EURC'],
  ['EURC', 'USDC'],
  ['USDC', 'AUDD'],
  ['AUDD', 'USDC'],
  ['USDC', 'ZARZ'],
  ['ZARZ', 'USDC'],
];

export interface CostRow {
  sell: string;
  buy: string;
  /** Share lost against the rate for ten units, per entry of `SIZES`. Null: no route. */
  loss: (number | null)[];
}

export function liveCosts(): Promise<CostRow[]> {
  return Promise.all(
    DIRECTIONS.map(async ([sell, buy]) => {
      const [reference, ...quotes] = await Promise.all(
        [REFERENCE, ...SIZES].map((amount) => quote(sell, buy, amount)),
      );
      const rate = (reference ?? 0) / REFERENCE;
      const loss = quotes.map((got, i) =>
        got === null || rate === 0 ? null : Math.max(0, 1 - got / (SIZES[i]! * rate)),
      );
      return { sell, buy, loss };
    }),
  );
}

async function quote(sell: string, buy: string, amount: number): Promise<number | null> {
  const query = new URLSearchParams({
    source_asset_type: 'credit_alphanum4',
    source_asset_code: sell,
    source_asset_issuer: ISSUERS[sell]!,
    source_amount: amount.toFixed(7),
    destination_assets: `${buy}:${ISSUERS[buy]}`,
  });
  const response = await fetch(`${HORIZON}/paths/strict-send?${query}`);
  if (!response.ok) throw new Error(`Horizon answered ${response.status}`);
  const body = (await response.json()) as {
    _embedded: { records: { destination_amount: string }[] };
  };
  const amounts = body._embedded.records.map((r) => Number(r.destination_amount));
  return amounts.length ? Math.max(...amounts) : null;
}
