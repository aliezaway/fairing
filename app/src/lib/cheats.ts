/** Ways a dishonest solver could try to profit, and what each one breaks. */
import { type Solution, type Terms, mustFill } from './solver.ts';

export interface Cheat {
  id: string;
  title: string;
  /** What the cheater does, in one sentence. */
  story: string;
  /** `victim` is the position of the order that is treated unfairly. */
  apply(honest: Solution, orders: Terms[], victim: number): Solution;
}

/**
 * The largest order that is owed a complete fill, or -1. If there is none,
 * nobody in the batch clearly wants to trade, and there is nobody to cheat.
 */
export function findVictim(orders: Terms[], honest: Solution): number {
  let best = -1;
  orders.forEach((o, i) => {
    if (mustFill(o, honest) && (best < 0 || o.amount > orders[best]!.amount)) best = i;
  });
  return best;
}

function replace<T>(values: T[], index: number, value: T): T[] {
  return values.map((old, i) => (i === index ? value : old));
}

export const CHEATS: Cheat[] = [
  {
    id: 'skip',
    title: 'Skip a customer',
    story: 'Leave out one order that qualifies, to make room for a friend.',
    apply: (honest, _, victim) => ({ ...honest, fills: replace(honest.fills, victim, 0n) }),
  },
  {
    id: 'price',
    title: 'Bend a price',
    story: 'Quote the currency a customer sells 3% too low and keep the difference.',
    apply(honest, orders, victim) {
      const { sell } = orders[victim]!;
      return {
        ...honest,
        prices: replace(honest.prices, sell, (honest.prices[sell]! * 97n) / 100n),
      };
    },
  },
  {
    id: 'nothing',
    title: 'Settle with no trades',
    story: 'Close the batch without filling anyone, so customers must go elsewhere.',
    apply: (honest) => ({ ...honest, fills: honest.fills.map(() => 0n) }),
  },
  {
    id: 'exclude',
    title: 'Declare a currency dead',
    story: 'Claim that nobody sells what a customer wants, and leave out everyone who wants it.',
    apply(honest, orders, victim) {
      const { buy } = orders[victim]!;
      const fills = honest.fills.map((fill, i) => (orders[i]!.buy === buy ? 0n : fill));
      return { ...honest, groups: replace(honest.groups, buy, honest.groups.length), fills };
    },
  },
  {
    id: 'overfill',
    title: 'Overfill a friend',
    story: 'Fill one order for 10% more than it offered.',
    apply: (honest, orders, victim) => ({
      ...honest,
      fills: replace(honest.fills, victim, (orders[victim]!.amount * 11n) / 10n + 1n),
    }),
  },
];
