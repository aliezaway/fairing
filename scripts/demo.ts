/**
 * Deploys a market on testnet, trades, cheats, settles and pays out.
 * Needs no keys and no configuration: `npm run demo`.
 *
 *   --firms 50   5 to 50 firms with two orders each (50 fill a batch completely)
 *   --save name  record the transactions in deployments/<name>.json
 */
import { mkdir, readFile, writeFile } from 'node:fs/promises';
import { parseArgs } from 'node:util';
import { demoOrders } from '../app/src/lib/book.ts';
import { Network } from '../app/src/lib/network.ts';
import { Solver } from '../app/src/lib/solver.ts';
import { runStory } from '../app/src/lib/story.ts';

const file = (name: string) => readFile(new URL(`../app/public/${name}`, import.meta.url));
const { values: options } = parseArgs({
  options: { firms: { type: 'string', default: '12' }, save: { type: 'string' } },
});
const firms = Number(options.firms);
if (!Number.isInteger(firms) || firms < 5 || firms > 50) {
  throw new Error('--firms must be a whole number from 5 to 50');
}
const network = new Network();
const started = Date.now();
const transactions: { what: string; hash: string }[] = [];
let chapters = 0;

const { sandbox, batch } = await runStory(
  network,
  await file('fairing.wasm'),
  await Solver.load(await file('solver.wasm')),
  demoOrders(firms, 2),
  {
    chapter: (title) => console.log(`\n${++chapters}. ${title}`),
    log(message, hash) {
      const seconds = `${Math.round((Date.now() - started) / 1000)}s`.padStart(5);
      console.log(`${seconds}  ${message}${hash ? `\n       ${network.link('tx', hash)}` : ''}`);
      if (hash) transactions.push({ what: message, hash });
    },
  },
);

const { fairing, operator } = sandbox;
console.log(`\nContract  ${network.link('contract', fairing.id)}`);

if (options.save) {
  const target = new URL(`../deployments/${options.save}.json`, import.meta.url);
  await mkdir(new URL('.', target), { recursive: true });
  const record = { contract: fairing.id, batch, account: operator.publicKey(), transactions };
  await writeFile(target, `${JSON.stringify(record, null, 2)}\n`);
  console.log(`Saved to deployments/${options.save}.json`);
}
