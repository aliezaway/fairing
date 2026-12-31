import { readFileSync } from 'node:fs';
import { Spec } from '@stellar/stellar-sdk/contract';
import { expect, it } from 'vitest';
import { Fairing } from '../src/lib/fairing.ts';
import { Network } from '../src/lib/network.ts';
import deployment from '../../deployments/testnet.json';

const spec = Spec.fromWasm(readFileSync(new URL('../public/fairing.wasm', import.meta.url)));

it('reads error names from the compiled contract', () => {
  const fairing = new Fairing(new Network(), deployment.contract, spec);
  const names = [1, 2, 3, 4, 5, 6].map((code) => fairing.errorName(code));
  expect(names).toEqual([
    'BadPrice',
    'BadFill',
    'WorseThanLimit',
    'OrderSkipped',
    'NotFunded',
    'BadGroups',
  ]);
});
