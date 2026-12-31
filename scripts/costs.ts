/**
 * Reads from testnet what the recorded transactions of the full batch used, as
 * a share of the limits for one transaction. The public node keeps transactions
 * for about a week.
 */
import { scValToNative } from '@stellar/stellar-sdk';
import record from '../deployments/testnet-full-batch.json' with { type: 'json' };
import { Network, patiently } from '../app/src/lib/network.ts';

const LIMITS = {
  cpu_insn: 400_000_000,
  mem_byte: 41_943_040,
  ledger_write_byte: 132_096,
  emit_event_byte: 16_384,
};
const { server } = new Network();

console.log(`${'share of limit'.padEnd(46)} cpu  memory  writes  events   fee in XLM`);
for (const { what, hash } of record.transactions) {
  if (!/placed order (1|100) in|forced|accepted|paid out/.test(what)) continue;
  const result = await patiently(() => server.getTransaction(hash));
  if (result.status === 'NOT_FOUND') throw new Error(`the node no longer has ${hash}`);
  const used = new Map<string, number>();
  for (const { event } of result.diagnosticEventsXdr ?? []) {
    const [kind, name] = event.body.v0.topics.map((topic) => scValToNative(topic));
    if (kind === 'core_metrics') used.set(name, Number(scValToNative(event.body.v0.data)));
  }
  const shares = Object.entries(LIMITS).map(([name, limit]) =>
    `${((100 * (used.get(name) ?? 0)) / limit).toFixed(1)}%`.padStart(7),
  );
  const fee = Number(result.resultXdr.feeCharged) / 1e7;
  console.log(what.slice(0, 42).padEnd(42), ...shares, fee.toFixed(4).padStart(9));
}
