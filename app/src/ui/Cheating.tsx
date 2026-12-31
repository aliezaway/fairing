import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { Spec } from '@stellar/stellar-sdk/contract';
import { CURRENCIES, type DemoOrder } from '../lib/book.ts';
import { CHEATS, findVictim } from '../lib/cheats.ts';
import { Fairing } from '../lib/fairing.ts';
import { Network } from '../lib/network.ts';
import { letter } from '../lib/sandbox.ts';
import { type Solution, UNIT } from '../lib/solver.ts';
import { NumberField } from './NumberField.tsx';

interface Props {
  contractId: string;
  account: string;
  contract: Uint8Array;
  orders: DemoOrder[];
  honest: Solution;
}

type Answer =
  | { state: 'asking' }
  | { state: 'answered'; verdict: string; milliseconds: number }
  | { state: 'failed' };

const MEANING: Record<string, string> = {
  accepted: 'Every rule holds, so the contract would settle the batch with these numbers.',
  BadPrice: 'A price is missing, zero or out of range.',
  BadFill: 'An order would be filled for less than nothing or for more than it offered.',
  WorseThanLimit: 'An order would trade at a rate below the lowest one it accepts.',
  OrderSkipped:
    'An order clearly beats its lowest rate at these prices, but is not completely filled.',
  NotFunded: 'Buyers of a currency would receive more than its sellers pay in.',
  BadGroups: 'An order was ruled out as impossible to match, although it could be matched.',
};

/** Far beyond anything the contract accepts, but still a valid number to send. */
const LARGEST = 1e30;

export function Cheating({ contractId, account, contract, orders, honest }: Props) {
  const network = useMemo(() => new Network(), []);
  const fairing = useMemo(
    () => new Fairing(network, contractId, Spec.fromWasm(contract)),
    [network, contractId, contract],
  );
  const victim = useMemo(() => findVictim(orders, honest), [orders, honest]);
  const [chosen, setChosen] = useState('honest');
  const [proposal, setProposal] = useState(honest);
  const [answer, setAnswer] = useState<Answer>({ state: 'asking' });
  const latest = useRef(0);

  const ask = useCallback(
    async (solution: Solution) => {
      const turn = ++latest.current;
      const begun = performance.now();
      setProposal(solution);
      setAnswer({ state: 'asking' });
      let next: Answer;
      try {
        const verdict = await fairing.check(
          account,
          orders.map((o) => ({ ...o, owner: account })),
          solution,
        );
        next = { state: 'answered', verdict, milliseconds: performance.now() - begun };
      } catch {
        next = { state: 'failed' };
      }
      // Only the most recent question may change what is on screen.
      if (turn === latest.current) setAnswer(next);
    },
    [fairing, account, orders],
  );

  useEffect(() => {
    setChosen('honest');
    void ask(honest);
  }, [ask, honest]);

  const choose = (id: string) => {
    setChosen(id);
    const cheat = CHEATS.find((c) => c.id === id);
    void ask(cheat ? cheat.apply(honest, orders, victim) : honest);
  };

  const edit = (key: 'prices' | 'fills', index: number, value: number) => {
    setChosen('own');
    const units = BigInt(Math.round(Math.min(Math.max(value, -LARGEST), LARGEST)));
    void ask({ ...proposal, [key]: proposal[key].map((v, i) => (i === index ? units : v)) });
  };

  /** Prices are shown relative to the first currency of the same group: usually USD. */
  const base = (asset: number) =>
    Number(honest.prices[honest.groups.indexOf(honest.groups[asset]!)]);

  return (
    <section>
      <h2>Now try to cheat</h2>
      <p className="intro">
        You are the solver. Propose a dishonest result for the batch above, and the contract on
        Stellar testnet answers. You need no wallet, because the question is only simulated.
      </p>
      <div className="cheating">
        <div className="choices" role="radiogroup" aria-label="Proposal">
          <Choice
            id="honest"
            title="Be honest"
            story="Send what the solver found."
            chosen={chosen}
            onChoose={choose}
          />
          {victim < 0 ? (
            <p className="small">
              No order in this batch clearly beats its lowest rate, so there is nobody to cheat.
              Reset the orders above to try it.
            </p>
          ) : (
            CHEATS.map((c) => <Choice key={c.id} {...c} chosen={chosen} onChoose={choose} />)
          )}
        </div>

        <div className="proposal">
          <Verdict answer={answer} onRetry={() => void ask(proposal)} />
          <p className="small">
            Answered by contract{' '}
            <a href={network.link('contract', contractId)} target="_blank" rel="noreferrer">
              {contractId.slice(0, 6)}…{contractId.slice(-6)}
            </a>
            . If a proposal breaks several rules, it names the first one it finds.
          </p>

          <h3>Prices, in USD</h3>
          <div className="prices">
            {CURRENCIES.map(({ code }, i) => (
              <label key={code}>
                {code}
                <NumberField
                  label={`Price of ${code}`}
                  value={Number(proposal.prices[i]) / base(i)}
                  changed={proposal.prices[i] !== honest.prices[i]}
                  onCommit={(v) => edit('prices', i, v * base(i))}
                />
              </label>
            ))}
          </div>

          <details>
            <summary>Change single fills</summary>
            <div className="fills">
              {orders.map((o, i) => (
                <label key={i}>
                  {letter(o.firm)}, {CURRENCIES[o.sell]!.code} to {CURRENCIES[o.buy]!.code}
                  <NumberField
                    label={`Fill of order ${i + 1}`}
                    value={Number(proposal.fills[i]) / UNIT}
                    digits={12}
                    changed={proposal.fills[i] !== honest.fills[i]}
                    onCommit={(v) => edit('fills', i, v * UNIT)}
                  />
                </label>
              ))}
            </div>
          </details>
        </div>
      </div>
    </section>
  );
}

interface ChoiceProps {
  id: string;
  title: string;
  story: string;
  chosen: string;
  onChoose(id: string): void;
}

function Choice({ id, title, story, chosen, onChoose }: ChoiceProps) {
  return (
    <button role="radio" aria-checked={chosen === id} onClick={() => onChoose(id)}>
      <b>{title}</b>
      <span>{story}</span>
    </button>
  );
}

function Verdict({ answer, onRetry }: { answer: Answer; onRetry(): void }) {
  if (answer.state === 'failed') {
    return (
      <div className="verdict" role="status">
        <b>Testnet did not answer</b>
        <span>
          <button onClick={onRetry}>Ask again</button>
        </span>
      </div>
    );
  }
  if (answer.state === 'asking') {
    return (
      <div className="verdict" role="status">
        <b>Asking the contract</b>
        <span>Waiting for Stellar testnet.</span>
      </div>
    );
  }
  const { verdict, milliseconds } = answer;
  const good = verdict === 'accepted';
  return (
    <div className={good ? 'verdict good' : 'verdict bad'} role="status">
      <b>{good ? '✓ Accepted' : `✕ Rejected: ${verdict}`}</b>
      <span>
        {MEANING[verdict]} Answered in {Math.round(milliseconds)} ms.
      </span>
    </div>
  );
}
