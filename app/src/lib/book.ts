/** The example market used by the demo script and the website. */
import { RATE_SCALE, type Terms, UNIT } from './solver.ts';

export interface Currency {
  code: string;
  /** Rough value in US dollars. Only used to make up orders and to add up totals. */
  usd: number;
  /** Smallest order in the example market: about ten dollars in every currency. */
  smallest: number;
}

/** Demo tokens. They are issued by throwaway accounts and are not real money. */
export const CURRENCIES: Currency[] = [
  { code: 'USD', usd: 1, smallest: 10 },
  { code: 'EUR', usd: 1.06, smallest: 10 },
  { code: 'ZAR', usd: 0.0555, smallest: 200 },
  { code: 'BRL', usd: 0.17, smallest: 60 },
  { code: 'MXN', usd: 0.052, smallest: 200 },
];

/** The highest rate an order may ask for: 100 times what the smallest orders suggest. */
export function highestRate(sell: number, buy: number): number {
  return (100 * CURRENCIES[buy]!.smallest) / CURRENCIES[sell]!.smallest;
}

/** Stands in for a firm's number in the order of a visitor with a wallet. */
export const VISITOR = -1;

export interface DemoOrder extends Terms {
  /** Which of the example firms placed it, or `VISITOR`. */
  firm: number;
}

/**
 * Orders of payment firms that mostly pass money on in one direction: dollars
 * to euros, euros to rand, and so on round a circle. Few of them match
 * directly. The same seed always gives the same orders.
 */
export function demoOrders(firms: number, perFirm: number, seed = 11): DemoOrder[] {
  const random = generator(seed);
  const n = CURRENCIES.length;
  return Array.from({ length: firms * perFirm }, (_, i) => {
    const sell = i % n;
    const step = random() < 0.72 ? 1 : 2 + Math.floor(random() * (n - 2));
    const buy = (sell + step) % n;
    const usd = Math.round((4_000 + random() ** 2 * 56_000) / 100) * 100;
    const amount = BigInt(Math.round(usd / CURRENCIES[sell]!.usd)) * BigInt(UNIT);
    const fair = CURRENCIES[sell]!.usd / CURRENCIES[buy]!.usd;
    const minRate = toRate(fair * (0.99 + random() * 0.012));
    return { firm: i % firms, sell, buy, amount, minRate };
  });
}

/** What a visitor's order looks like until they change it. */
export function visitorOrder(): DemoOrder {
  const [sell, buy] = [0, 1];
  const fair = CURRENCIES[sell]!.usd / CURRENCIES[buy]!.usd;
  return {
    firm: VISITOR,
    sell,
    buy,
    amount: 5_000n * BigInt(UNIT),
    minRate: toRate(fair * 0.99),
  };
}

export function toRate(rate: number): bigint {
  return BigInt(Math.round(rate * Number(RATE_SCALE)));
}

export function usdValue(asset: number, units: bigint): number {
  return (Number(units) / UNIT) * CURRENCIES[asset]!.usd;
}

export function totalUsd(orders: Terms[], fills: bigint[]): number {
  return orders.reduce((sum, o, i) => sum + usdValue(o.sell, fills[i]!), 0);
}

function generator(seed: number): () => number {
  let state = seed;
  return () => {
    state = (state + 0x6d2b79f5) | 0;
    let t = Math.imul(state ^ (state >>> 15), 1 | state);
    t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t;
    return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
  };
}
