import { useEffect, useMemo, useState } from 'react';
import deployment from '../../../deployments/testnet.json';
import { CURRENCIES, type DemoOrder, VISITOR, demoOrders, visitorOrder } from '../lib/book.ts';
import type { Wallet } from '../lib/network.ts';
import { Solver } from '../lib/solver.ts';
import { summarize } from '../lib/story.ts';
import { Cheating } from './Cheating.tsx';
import { Costs } from './Costs.tsx';
import { LiveRun } from './LiveRun.tsx';
import { Orders } from './Orders.tsx';
import { Ring, type View } from './Ring.tsx';

interface Files {
  solver: Solver;
  contract: Uint8Array;
}

async function loadFiles(): Promise<Files> {
  const load = async (name: string) => (await fetch(`./${name}`)).arrayBuffer();
  const [solver, contract] = await Promise.all([load('solver.wasm'), load('fairing.wasm')]);
  return { solver: await Solver.load(solver), contract: new Uint8Array(contract) };
}

export function App() {
  const [files, setFiles] = useState<Files | null>(null);
  const [failed, setFailed] = useState(false);
  const [orders, setOrders] = useState<DemoOrder[]>(() => demoOrders(12, 2));
  const [view, setView] = useState<View>('together');
  const [wallet, setWallet] = useState<Wallet>();

  useEffect(() => {
    loadFiles().then(setFiles, () => setFailed(true));
  }, []);

  const result = useMemo(() => {
    if (!files) return null;
    const solution = files.solver.solve(CURRENCIES.length, orders);
    if (!solution) return null;
    return {
      solution,
      alone: files.solver.solvePairByPair(CURRENCIES.length, orders),
      summary: summarize(files.solver, orders, solution.fills),
    };
  }, [files, orders]);

  /** A connected wallet always has exactly one order, the first in the table. */
  const changeWallet = (next: Wallet | undefined) => {
    setWallet(next);
    setOrders((all) => {
      const firms = all.filter((o) => o.firm !== VISITOR);
      return next ? [visitorOrder(), ...firms] : firms;
    });
  };

  return (
    <>
      <header className="hero">
        <p className="brand">Fairing</p>
        <h1>Everyone trades at the same price. The contract makes sure.</h1>
        <p className="lead">
          Fairing clears a whole batch of currency orders at once, so three firms can trade in a
          circle even when no two of them match. Anyone may work out the prices, because the
          contract on Stellar checks every order. If a single customer is skipped, pushed below
          their limit or left unpaid, the whole result is thrown out.
        </p>
      </header>

      <main>
        <Costs />

        <section>
          <h2>Clear a batch</h2>
          <p className="intro">
            Twelve example firms want to exchange demo currencies, mostly round a circle from
            dollars to euros, rand, reais, pesos and back. Change any order and the batch is solved
            again in your browser.
          </p>
          {failed && (
            <p className="notice">The solver could not be loaded. Please reload the page.</p>
          )}
          {files && !result && (
            <p className="notice">
              No settlement was found for these orders. On the network, everyone would get their
              tokens back.
            </p>
          )}
          <div className="batch">
            <Ring orders={orders} result={result} view={view} onView={setView} />
            <Orders orders={orders} solution={result?.solution ?? null} onChange={setOrders} />
          </div>
        </section>

        {files && result && (
          <>
            <Cheating
              contractId={deployment.contract}
              account={deployment.account}
              contract={files.contract}
              orders={orders}
              honest={result.solution}
            />
            <LiveRun
              contract={files.contract}
              solver={files.solver}
              orders={orders}
              wallet={wallet}
              onWallet={changeWallet}
            />
          </>
        )}
      </main>

      <footer>
        <p>
          Testnet only and not audited. The demo tokens are issued by throwaway accounts and have no
          value. The orders are made up; the costs at the top are live mainnet quotes.
        </p>
      </footer>
    </>
  );
}
