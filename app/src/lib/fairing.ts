/** Typed access to a deployed Fairing contract. */
import { Contract, type Keypair, type xdr } from '@stellar/stellar-sdk';
import { Spec } from '@stellar/stellar-sdk/contract';
import {
  ContractError,
  type Network,
  type Receipt,
  type Signer,
  type SubmitOptions,
} from './network.ts';
import type { Solution, Terms } from './solver.ts';

export interface Order extends Terms {
  owner: string;
}

export interface Batch {
  closesAt: number;
  orders: Order[];
}

export interface Ticket {
  batch: number;
  index: number;
}

interface RawOrder {
  owner: string;
  sell: number;
  buy: number;
  amount: bigint;
  min_rate: bigint;
}

export class Fairing {
  private readonly contract: Contract;

  constructor(
    readonly network: Network,
    readonly id: string,
    private readonly spec: Spec,
  ) {
    this.contract = new Contract(id);
  }

  async place(owner: Signer, order: Terms): Promise<Receipt & { ticket: Ticket }> {
    const args = { owner: owner.publicKey(), ...toRaw(order) };
    const receipt = await this.send(owner, 'place', args, { headroom: true });
    return { ...receipt, ticket: this.read<Ticket>('place', receipt.value!) };
  }

  settle(source: Keypair, batch: number, solution: Solution): Promise<Receipt> {
    return this.send(source, 'settle', { batch, ...solution });
  }

  /**
   * Pays the owners of these orders. At most about 25 fit into one call.
   * `refused` counts payments that a token did not allow, for example to a
   * frozen account. They can be claimed again.
   */
  async claim(
    source: Keypair,
    batch: number,
    indexes: number[],
  ): Promise<Receipt & { refused: number }> {
    const receipt = await this.send(source, 'claim', { batch, indexes }, { headroom: true });
    return { ...receipt, refused: this.read<number>('claim', receipt.value!) };
  }

  /** Asks the contract whether it would accept a settlement, without sending it. */
  async verdict(source: string, batch: number, solution: Solution): Promise<string> {
    return this.outcome(this.network.simulate(this.call('settle', { batch, ...solution }), source));
  }

  /** The same question for any list of orders, whether or not they were placed. */
  async check(source: string, orders: Order[], solution: Solution): Promise<string> {
    const raw = orders.map((o) => ({ owner: o.owner, ...toRaw(o) }));
    const call = this.call('check', { orders: raw, ...solution });
    return this.outcome(this.network.simulate(call, source));
  }

  /** Puts a settlement on the ledger that is known to be invalid. */
  submitInvalid(source: Keypair, batch: number, bad: Solution, good: Solution) {
    return this.network.submitDoomed(
      source,
      this.call('settle', { batch, ...bad }),
      this.call('settle', { batch, ...good }),
    );
  }

  async batch(source: string, batch: number): Promise<Batch | null> {
    const raw = await this.view<{ closes_at: number; orders: RawOrder[] } | undefined>(
      source,
      'batch',
      { batch },
    );
    if (!raw) return null;
    const orders = raw.orders.map(({ min_rate, ...o }) => ({ ...o, minRate: min_rate }));
    return { closesAt: raw.closes_at, orders };
  }

  /** The contract's name for an error code, for example `OrderSkipped`. */
  errorName(code: number): string {
    const found = this.spec.errorCases().find((c) => Number(c.value) === code);
    return found ? String(found.name) : `Error #${code}`;
  }

  private async outcome(call: Promise<unknown>): Promise<string> {
    try {
      await call;
      return 'accepted';
    } catch (error) {
      if (error instanceof ContractError) return this.errorName(error.code);
      throw error;
    }
  }

  private call(method: string, args: object): xdr.Operation {
    return this.contract.call(method, ...this.spec.funcArgsToScVals(method, args));
  }

  private send(source: Signer, method: string, args: object, options?: SubmitOptions) {
    return this.network.submit(source, [this.call(method, args)], options);
  }

  private async view<T>(source: string, method: string, args: object): Promise<T> {
    const { result } = await this.network.simulate(this.call(method, args), source);
    return this.read<T>(method, result!.retval);
  }

  private read<T>(method: string, value: xdr.ScVal): T {
    const native = this.spec.funcResToNative(method, value);
    // Functions that can fail are wrapped in the SDK's Result type.
    return typeof native?.unwrap === 'function' ? native.unwrap() : native;
  }
}

function toRaw({ sell, buy, amount, minRate }: Terms) {
  return { sell, buy, amount, min_rate: minRate };
}
