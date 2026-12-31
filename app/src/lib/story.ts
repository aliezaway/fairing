/** The full life of one batch on testnet, told step by step. */
import { CURRENCIES, type DemoOrder, VISITOR, totalUsd } from './book.ts';
import { CHEATS, findVictim } from './cheats.ts';
import type { Network, Wallet } from './network.ts';
import {
  type Log,
  type Sandbox,
  claimAll,
  createSandbox,
  holdings,
  leftovers,
  placeOrders,
  toDecimal,
  waitUntilClosed,
} from './sandbox.ts';
import type { Solver, Terms } from './solver.ts';

export interface Listener {
  chapter(title: string): void;
  log: Log;
  /** Called while the batch is still open. */
  waiting?(ledgersLeft: number): void;
}

export interface Summary {
  offered: number;
  pairByPair: number;
  together: number;
}

export function summarize(solver: Solver, orders: Terms[], fills: bigint[]): Summary {
  return {
    offered: totalUsd(
      orders,
      orders.map((o) => o.amount),
    ),
    pairByPair: totalUsd(orders, solver.solvePairByPair(CURRENCIES.length, orders)),
    together: totalUsd(orders, fills),
  };
}

export async function runStory(
  network: Network,
  wasm: Uint8Array,
  solver: Solver,
  planned: DemoOrder[],
  listener: Listener,
  visitor?: Wallet,
): Promise<{ sandbox: Sandbox; batch: number }> {
  const { log } = listener;

  listener.chapter('Create a market on testnet');
  const sandbox = await createSandbox(network, wasm, planned, log, visitor);
  const { fairing, operator } = sandbox;

  listener.chapter('Firms place orders');
  const batch = await placeOrders(sandbox, planned, log);
  const orders = await waitUntilClosed(sandbox, batch, listener.waiting ?? (() => {}));
  log(`Batch ${batch} closed with ${orders.length} orders`);
  const late = planned.length - orders.length;
  if (late > 0) log(`${late} orders came too late and now wait in the next batch`);

  listener.chapter('Solve off-chain');
  const solution = solver.solve(CURRENCIES.length, orders);
  if (!solution) throw new Error('the solver found no solution');
  const { offered, pairByPair, together } = summarize(solver, orders, solution.fills);
  const share = (value: number) => `${dollars(value)} (${((value / offered) * 100).toFixed(0)}%)`;
  log(`Offered: ${dollars(offered)}`);
  log(`Would trade if every pair cleared alone: ${share(pairByPair)}`);
  log(`Trades in one batch: ${share(together)}`);

  listener.chapter('Try to cheat');
  const victim = findVictim(orders, solution);
  if (victim < 0) {
    log('No order here clearly beats its limit, so there is nobody to cheat');
  } else {
    for (const cheat of CHEATS) {
      const bad = cheat.apply(solution, orders, victim);
      const verdict = await fairing.verdict(operator.publicKey(), batch, bad);
      if (verdict === 'accepted') throw new Error(`the contract accepted "${cheat.title}"`);
      log(`${cheat.title}: ${verdict}`);
    }
    const [first] = CHEATS;
    const bad = first!.apply(solution, orders, victim);
    const rejected = await fairing.submitInvalid(operator, batch, bad, solution);
    if (rejected.status !== 'failed') throw new Error('an invalid settlement went through');
    const reason = rejected.code ? fairing.errorName(rejected.code) : 'transaction failed';
    log(`${first!.title}, forced onto the ledger: ${reason}`, rejected.hash);
  }

  listener.chapter('Settle honestly and pay everyone');
  const settled = await fairing.settle(operator, batch, solution);
  log('Settlement accepted', settled.hash);
  await claimAll(sandbox, batch, orders.length, log);
  const mine = planned.find((o) => o.firm === VISITOR);
  if (visitor && mine) {
    const holds = async (asset: number) => {
      const units = await holdings(sandbox, asset, visitor.publicKey());
      return `${toDecimal(units)} ${CURRENCIES[asset]!.code}`;
    };
    log(`Your account now holds ${await holds(mine.buy)} and ${await holds(mine.sell)}`);
  }
  if (late === 0) {
    const dust = await leftovers(sandbox);
    log(`Left in the contract, in units of 0.0000001: ${dust.join(', ')}`);
  }
  return { sandbox, batch };
}

export function dollars(value: number): string {
  return `$${Math.round(value).toLocaleString('en-US')}`;
}
