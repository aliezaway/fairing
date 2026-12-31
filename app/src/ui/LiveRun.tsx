import type { Transaction } from '@stellar/stellar-sdk';
import { useState } from 'react';
import type { DemoOrder } from '../lib/book.ts';
import { Network, type Wallet } from '../lib/network.ts';
import type { Solver } from '../lib/solver.ts';
import { type Listener, runStory } from '../lib/story.ts';
import { connectWallet } from '../lib/wallet.ts';

interface Props {
  contract: Uint8Array;
  solver: Solver;
  orders: DemoOrder[];
  wallet: Wallet | undefined;
  onWallet(wallet: Wallet | undefined): void;
}

interface Chapter {
  title: string;
  lines: { text: string; hash: string | undefined }[];
}

type Status = 'idle' | 'running' | 'done' | 'failed';

export function LiveRun({ contract, solver, orders, wallet, onWallet }: Props) {
  const [status, setStatus] = useState<Status>('idle');
  const [chapters, setChapters] = useState<Chapter[]>([]);
  const [note, setNote] = useState('');
  const [connecting, setConnecting] = useState(false);
  const [problem, setProblem] = useState('');
  const network = new Network();
  const running = status === 'running';

  const connect = async () => {
    setConnecting(true);
    setProblem('');
    try {
      onWallet(await connectWallet());
    } catch (error) {
      setProblem(message(error));
    } finally {
      setConnecting(false);
    }
  };

  const start = async () => {
    setStatus('running');
    setChapters([]);
    setNote('');
    try {
      const visitor = wallet && {
        ...wallet,
        signTransaction: (tx: Transaction) => {
          setNote('Varial is waiting for your approval.');
          return wallet.signTransaction(tx).finally(() => setNote(''));
        },
      };
      const listener: Listener = {
        chapter: (title) => {
          setNote('');
          setChapters((all) => [...all, { title, lines: [] }]);
        },
        log: (text, hash) =>
          setChapters((all) => {
            const last = all.at(-1)!;
            return [...all.slice(0, -1), { ...last, lines: [...last.lines, { text, hash }] }];
          }),
        waiting: (left) =>
          setNote(`The batch closes in ${left} ledgers, about ${left * 5} seconds.`),
      };
      const { sandbox } = await runStory(network, contract, solver, orders, listener, visitor);
      setNote(`Finished. Everything above happened on contract ${sandbox.fairing.id}.`);
      setStatus('done');
    } catch (error) {
      setNote(`Stopped: ${message(error)}`);
      setStatus('failed');
    }
  };

  return (
    <section>
      <h2>Run it for real</h2>
      <p className="intro">
        This creates throwaway accounts and a new market on Stellar testnet, places the orders
        above, forces one dishonest result onto the ledger, then settles and pays everyone. It takes
        about a minute and a half and links to the transactions. With the{' '}
        <a href="https://varialwallet.com/" target="_blank" rel="noreferrer">
          Varial
        </a>{' '}
        wallet (formerly Freighter) on Test Net, you can trade along.
      </p>
      <div className="bar">
        <button className="primary" onClick={() => void start()} disabled={running || connecting}>
          {running ? 'Running on testnet' : status === 'idle' ? 'Run on testnet' : 'Run again'}
        </button>
        {wallet ? (
          <button onClick={() => onWallet(undefined)} disabled={running}>
            Leave my wallet out
          </button>
        ) : (
          <button onClick={() => void connect()} disabled={running || connecting}>
            Trade along with Varial
          </button>
        )}
      </div>
      {wallet && (
        <p className="small">
          Connected as {wallet.publicKey().slice(0, 4)}…{wallet.publicKey().slice(-4)}. Your order
          is the first one in the table above, and you can change it there. Varial will ask you
          twice: to accept two demo tokens, and to place the order.
        </p>
      )}
      {problem && (
        <p className="notice" role="alert">
          {problem}
        </p>
      )}
      {chapters.length > 0 && (
        <ol className="story">
          {chapters.map((chapter) => (
            <li key={chapter.title}>
              <h3>{chapter.title}</h3>
              <ul>
                {chapter.lines.map(({ text, hash }, i) => (
                  <li key={i}>
                    {text}{' '}
                    {hash && (
                      <a href={network.link('tx', hash)} target="_blank" rel="noreferrer">
                        transaction
                      </a>
                    )}
                  </li>
                ))}
              </ul>
            </li>
          ))}
        </ol>
      )}
      <p className={status === 'failed' ? 'notice' : 'small'} role="status">
        {note}
      </p>
    </section>
  );
}

function message(error: unknown): string {
  return error instanceof Error ? error.message : String(error);
}
