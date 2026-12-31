import { readFileSync } from 'node:fs';
import { beforeAll, describe, expect, it } from 'vitest';
import { CURRENCIES, demoOrders, totalUsd } from '../src/lib/book.ts';
import { CHEATS, findVictim } from '../src/lib/cheats.ts';
import { RATE_SCALE, type Solution, Solver, type Terms } from '../src/lib/solver.ts';

/**
 * The contract's four rules, written a second time from the description in
 * docs/design.md. It shares no code with the Rust version on purpose.
 */
function brokenRule(orders: Terms[], { prices, groups, fills }: Solution): string | null {
  const pot = prices.map(() => 0n);
  for (const [i, order] of orders.entries()) {
    const fill = fills[i]!;
    const [sell, buy] = [prices[order.sell]!, prices[order.buy]!];
    if (fill < 0n || fill > order.amount) return 'BadFill';
    const [from, to] = [groups[order.sell]!, groups[order.buy]!];
    if (from > to || (from < to && fill > 0n)) return 'BadGroups';
    if (from < to) continue;
    if (fill > 0n && sell * RATE_SCALE < order.minRate * buy) return 'WorseThanLimit';
    const [out, all] = [(fill * sell) / buy, (order.amount * sell) / buy];
    if (out >= 2n ** 63n) return 'BadFill';
    const beaten = all * RATE_SCALE * 9_990n > order.minRate * order.amount * 10_000n;
    if (fill < order.amount && beaten && all < 2n ** 63n) return 'OrderSkipped';
    pot[order.sell]! += fill;
    pot[order.buy]! -= out;
  }
  return pot.some((left) => left < 0n) ? 'NotFunded' : null;
}

let solver: Solver;
beforeAll(async () => {
  solver = await Solver.load(readFileSync(new URL('../public/solver.wasm', import.meta.url)));
});

describe('solver', () => {
  it('finds a fair result for 300 different books', () => {
    for (let seed = 1; seed <= 300; seed++) {
      const orders = demoOrders(12, 2, seed);
      const solution = solver.solve(CURRENCIES.length, orders);
      expect(solution, `seed ${seed}`).not.toBeNull();
      expect(brokenRule(orders, solution!), `seed ${seed}`).toBeNull();
    }
  });

  it('matches a circle of three firms where no two of them match', () => {
    const order = (sell: number, buy: number): Terms => ({
      sell,
      buy,
      amount: 1_000_0000000n,
      minRate: (RATE_SCALE * 99n) / 100n,
    });
    const orders = [order(0, 1), order(1, 2), order(2, 0)];
    expect(solver.solvePairByPair(3, orders)).toEqual([0n, 0n, 0n]);
    const { fills } = solver.solve(3, orders)!;
    for (const fill of fills) expect(Number(fill)).toBeGreaterThan(990_0000000);
  });

  it('is not disturbed by orders for something nobody sells', () => {
    for (let seed = 1; seed <= 100; seed++) {
      const book = demoOrders(12, 3, seed).filter((o) => o.sell < 3 && o.buy < 3);
      const hopeless: Terms[] = [
        { sell: 0, buy: 3, amount: 1_000_0000000n, minRate: 1n },
        { sell: 3, buy: 4, amount: 1_0000000n, minRate: 1n },
      ];
      const { fills } = solver.solve(CURRENCIES.length, [...book, ...hopeless])!;
      expect(fills, `seed ${seed}`).toEqual([
        ...solver.solve(CURRENCIES.length, book)!.fills,
        0n,
        0n,
      ]);
    }
  });

  it('refuses numbers that do not fit', () => {
    const order = { minRate: RATE_SCALE, amount: 1n };
    const orders: Terms[] = [
      { sell: 0, buy: 1, ...order, amount: 2n ** 64n + 1n },
      { sell: 1, buy: 0, ...order },
    ];
    expect(solver.solve(2, orders)).toBeNull();
  });

  /** A known limit, described under "Other risks" in docs/design.md. */
  it('can be blocked by a circle of absurd limits', () => {
    const [any, million] = [1n, 1_000_000n * RATE_SCALE];
    const absurd = (sell: number, buy: number, minRate: bigint): Terms => ({
      sell,
      buy,
      amount: 1_0000000n,
      minRate,
    });
    const circle = [absurd(0, 3, any), absurd(3, 0, million)];
    circle.push(absurd(3, 4, any), absurd(4, 3, million));
    let blocked = 0;
    for (let seed = 1; seed <= 100; seed++) {
      const book = demoOrders(12, 3, seed).filter((o) => o.sell < 3 && o.buy < 3);
      if (!solver.solve(CURRENCIES.length, [...book, ...circle])) blocked++;
    }
    console.log(`${blocked} of 100 batches blocked`);
    expect(blocked).toBeGreaterThan(0);
  });

  it('trades about three times as much in one batch as pair by pair', () => {
    const shares = Array.from({ length: 300 }, (_, i) => {
      const orders = demoOrders(12, 2, i + 1);
      const share = (fills: bigint[]) =>
        totalUsd(orders, fills) /
        totalUsd(
          orders,
          orders.map((o) => o.amount),
        );
      return {
        alone: share(solver.solvePairByPair(CURRENCIES.length, orders)),
        together: share(solver.solve(CURRENCIES.length, orders)!.fills),
      };
    });
    const average = (values: number[]) => values.reduce((a, b) => a + b) / values.length;
    expect(average(shares.map((s) => s.alone))).toBeCloseTo(0.21, 1);
    expect(average(shares.map((s) => s.together))).toBeCloseTo(0.63, 1);
    for (const { alone, together } of shares) expect(together).toBeGreaterThanOrEqual(alone);
  });
});

describe('cheats', () => {
  it('finds nobody to cheat in a batch where nobody can trade', () => {
    const picky = { amount: 1_000_0000000n, minRate: 5n * RATE_SCALE };
    const orders: Terms[] = [
      { sell: 0, buy: 1, ...picky },
      { sell: 1, buy: 0, ...picky },
    ];
    const honest = solver.solve(2, orders)!;
    expect(honest.fills).toEqual([0n, 0n]);
    expect(findVictim(orders, honest)).toBe(-1);
  });

  it.each(CHEATS)('"$title" breaks a rule', ({ apply }) => {
    for (let seed = 1; seed <= 100; seed++) {
      const orders = demoOrders(12, 2, seed);
      const honest = solver.solve(CURRENCIES.length, orders)!;
      const victim = findVictim(orders, honest);
      expect(brokenRule(orders, apply(honest, orders, victim)), `seed ${seed}`).not.toBeNull();
    }
  });
});
