/** Runs the Rust solver (compiled to Wasm) in the browser or in Node. */

/** The part of an order that matters for clearing. */
export interface Terms {
  /** Position of the asset in the market's list. */
  sell: number;
  buy: number;
  /** Units of `sell`, in the token's smallest unit. */
  amount: bigint;
  /** Least units of `buy` per unit of `sell`, times 10^12. */
  minRate: bigint;
}

export interface Solution {
  /** Comparable within a group. */
  prices: bigint[];
  /**
   * Assets that can trade with each other in this batch share a number. Orders
   * to a higher number find nobody on the other side.
   */
  groups: number[];
  fills: bigint[];
}

export const RATE_SCALE = 10n ** 12n;
/** Stellar assets have seven decimals. */
export const UNIT = 10_000_000;
/** What an account can hold of one asset. */
const MOST_UNITS = 2n ** 63n - 1n;

interface Exports {
  memory: WebAssembly.Memory;
  reserve(length: number): number;
  solve(input: number, length: number): number;
  release(output: number): void;
}

export class Solver {
  private constructor(private readonly wasm: Exports) {}

  static async load(bytes: BufferSource): Promise<Solver> {
    const { instance } = await WebAssembly.instantiate(bytes);
    return new Solver(instance.exports as unknown as Exports);
  }

  /** Returns null if no solution was found. */
  solve(assets: number, orders: Terms[]): Solution | null {
    const input = [
      BigInt(assets),
      ...orders.flatMap((o) => [BigInt(o.sell), BigInt(o.buy), o.amount, o.minRate]),
    ];
    // Larger numbers would be cut off silently.
    if (input.some((value) => value !== BigInt.asIntN(64, value))) return null;
    const at = this.wasm.reserve(input.length);
    new BigInt64Array(this.wasm.memory.buffer, at, input.length).set(input);
    // `solve` may grow the memory, so views are created again afterwards.
    const out = this.wasm.solve(at, input.length);
    const length = Number(new BigInt64Array(this.wasm.memory.buffer, out, 1)[0]);
    const [found, ...values] = new BigInt64Array(this.wasm.memory.buffer, out + 8, length);
    this.wasm.release(out);
    if (found !== 1n) return null;
    return {
      prices: values.slice(0, assets),
      groups: values.slice(assets, 2 * assets).map(Number),
      fills: values.slice(2 * assets),
    };
  }

  /** What would trade if every currency pair had to clear on its own. */
  solvePairByPair(assets: number, orders: Terms[]): bigint[] {
    const fills = orders.map(() => 0n);
    for (let a = 0; a < assets; a++) {
      for (let b = a + 1; b < assets; b++) {
        const members = orders.flatMap((o, i) =>
          (o.sell === a && o.buy === b) || (o.sell === b && o.buy === a) ? [i] : [],
        );
        const pair = members.map((i) => {
          const o = orders[i]!;
          return { ...o, sell: o.sell === a ? 0 : 1, buy: o.buy === a ? 0 : 1 };
        });
        this.solve(2, pair)?.fills.forEach((fill, i) => (fills[members[i]!] = fill));
      }
    }
    return fills;
  }
}

/** Whether the contract insists on a complete fill: 99.9% of the payout still beats the limit. */
export function mustFill(order: Terms, { prices, groups }: Solution): boolean {
  const bought = payout(order, order.amount, prices);
  return (
    groups[order.sell] === groups[order.buy] &&
    bought <= MOST_UNITS &&
    bought * RATE_SCALE * 9_990n > order.amount * order.minRate * 10_000n
  );
}

/** Units of `buy` received for `fill` units of `sell`, rounded down as in the contract. */
export function payout(order: Terms, fill: bigint, prices: bigint[]): bigint {
  return (fill * prices[order.sell]!) / prices[order.buy]!;
}
