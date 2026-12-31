/** Prints today's cost of exchanging stablecoins on Stellar's built-in exchange. */
import { SIZES, liveCosts } from '../app/src/lib/rates.ts';

const rows = await liveCosts();
console.log(`${new Date().toISOString()}  loss against the rate for 10 units\n`);
console.log(
  ['swap'.padEnd(14), ...SIZES.map((s) => s.toLocaleString('en-US').padStart(10))].join(''),
);
for (const { sell, buy, loss } of rows) {
  const cells = loss.map((l) =>
    (l === null ? 'no route' : `${(l * 100).toFixed(2)}%`).padStart(10),
  );
  console.log([`${sell} > ${buy}`.padEnd(14), ...cells].join(''));
}
console.log('\nClassic order book and pools only. Contract-based exchanges are not included.');
