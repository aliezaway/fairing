import {
  Account,
  Keypair,
  Networks,
  Operation,
  type Transaction,
  TransactionBuilder,
  rpc,
} from '@stellar/stellar-sdk';
import { describe, expect, it, vi } from 'vitest';
import { Network, type Wallet, patiently, signed } from '../src/lib/network.ts';

it('repeats a request while the node is overloaded', async () => {
  const request = vi
    .fn<() => Promise<string>>()
    .mockRejectedValueOnce({ code: -32004, message: 'preflight queue full; retry later' })
    .mockResolvedValueOnce('answer');
  await expect(patiently(request)).resolves.toBe('answer');
  expect(request).toHaveBeenCalledTimes(2);
});

it('reports any other failure at once, as an Error', async () => {
  const request = vi.fn(() => Promise.reject({ code: -32602, message: 'invalid parameters' }));
  await expect(patiently(request)).rejects.toThrow(new Error('invalid parameters'));
  expect(request).toHaveBeenCalledTimes(1);
});

describe('a wallet', () => {
  const owner = Keypair.random();
  const build = (fee: string) =>
    new TransactionBuilder(new Account(owner.publicKey(), '1'), {
      fee,
      networkPassphrase: Networks.TESTNET,
    })
      .addOperation(Operation.bumpSequence({ bumpTo: '5' }))
      .setTimeout(0)
      .build();
  /** Passes the transaction through its text form, as a browser extension does. */
  const wallet = (choose: (tx: Transaction) => Transaction): Wallet => ({
    publicKey: () => owner.publicKey(),
    async signTransaction(tx) {
      const own = TransactionBuilder.fromXDR(choose(tx).toXDR(), Networks.TESTNET) as Transaction;
      own.sign(owner);
      return own;
    },
  });

  it('signs the transaction it is given', async () => {
    const result = await signed(
      build('100'),
      wallet((tx) => tx),
    );
    expect(result.signatures).toHaveLength(1);
  });

  it('cannot slip in a different transaction', async () => {
    const swapped = signed(
      build('100'),
      wallet(() => build('200')),
    );
    await expect(swapped).rejects.toThrow('different transaction');
  });
});

describe('sending', () => {
  const owner = Keypair.random();
  const bump = [Operation.bumpSequence({ bumpTo: '5' })];
  const { SUCCESS } = rpc.Api.GetTransactionStatus;

  /** A network whose node includes every transaction, whatever it answers. */
  function network(answer: object, account: { sequence: bigint | null }) {
    const net = new Network();
    const sent: Transaction[] = [];
    vi.spyOn(net.server, 'getLedgerEntries').mockImplementation(async () => {
      const value = { seqNum: account.sequence };
      const entries = account.sequence === null ? [] : [{ val: { type: 'account', value } }];
      return { latestLedger: 1, entries } as never;
    });
    vi.spyOn(net.server, 'sendTransaction').mockImplementation(async (tx) => {
      sent.push(tx as Transaction);
      return answer as never;
    });
    vi.spyOn(net.server, 'getTransaction').mockImplementation(async () => {
      return { status: SUCCESS, ledger: 1 } as never;
    });
    return { net, sent };
  }

  it('believes the ledger when the answer to a broadcast says otherwise', async () => {
    const refused = { status: 'ERROR', errorResult: { result: { type: 'txBadSeq' } } };
    const { net } = network(refused, { sequence: 100n });
    await expect(net.submit(owner, bump)).resolves.toMatchObject({ status: 'success' });
  });

  it('tries again with a higher fee when the network is crowded', async () => {
    const refused = { status: 'ERROR', errorResult: { result: { type: 'txInsufficientFee' } } };
    const { net, sent } = network(refused, { sequence: 100n });
    const expired = { status: rpc.Api.GetTransactionStatus.NOT_FOUND, latestLedgerCloseTime: 1e12 };
    vi.mocked(net.server.getTransaction).mockResolvedValueOnce(expired as never);
    await expect(net.submit(owner, bump)).resolves.toMatchObject({ status: 'success' });
    expect(sent.map((tx) => Number(tx.fee))).toEqual([10_000, 50_000]);
  });

  it('gives transactions of one account different numbers', async () => {
    const { net, sent } = network({ status: 'PENDING' }, { sequence: 100n });
    await Promise.all([net.submit(owner, bump), net.submit(owner, bump)]);
    expect(sent.map((tx) => tx.sequence)).toEqual(['101', '102']);
  });

  it('waits for a new account to appear', async () => {
    const account: { sequence: bigint | null } = { sequence: null };
    const { net, sent } = network({ status: 'PENDING' }, account);
    setTimeout(() => (account.sequence = 7n), 500);
    await net.submit(owner, bump);
    expect(sent[0]!.sequence).toBe('8');
  });
});

it('repeats a request after the connection failed', async () => {
  const request = vi
    .fn<() => Promise<string>>()
    .mockRejectedValueOnce(new TypeError('fetch failed'))
    .mockResolvedValueOnce('answer');
  await expect(patiently(request)).resolves.toBe('answer');
});
