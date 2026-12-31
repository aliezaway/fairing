/** Sending transactions to Stellar and reading the answer. */
import {
  Account,
  Address,
  BASE_FEE,
  Contract,
  Keypair,
  Networks,
  type Transaction,
  TransactionBuilder,
  rpc,
  scValToNative,
  xdr,
} from '@stellar/stellar-sdk';

export const TESTNET = {
  rpcUrl: 'https://soroban-testnet.stellar.org',
  passphrase: Networks.TESTNET,
};

export interface Receipt {
  hash: string;
  ledger: number;
  value: xdr.ScVal | undefined;
}

/** A contract refused a call. `code` is the number from the contract's error list. */
export class ContractError extends Error {
  constructor(readonly code: number) {
    super(`contract error #${code}`);
  }
}

interface Outcome extends Receipt {
  status: 'success' | 'failed' | 'expired';
  /** The contract's error code, if that is why the transaction failed. */
  code?: number;
}

/** An account whose owner is asked before every signature, and may decline. */
export interface Wallet {
  publicKey(): string;
  signTransaction(tx: Transaction): Promise<Transaction>;
}

export type Signer = Keypair | Wallet;

/** Seconds a transaction stays valid, and how often an unlucky one is rebuilt. */
const LIFETIME = 40;
const LIFETIME_WITH_WALLET = 300;
const ATTEMPTS = 3;
/** Answers to a broadcast that leave the fate of a transaction open. */
const UNDECIDED = [
  'txBadSeq', // already included, or a node that is behind
  'txTooLate',
  'txInsufficientFee', // the ledger is crowded and others offer more; there may be room soon
];

export interface SubmitOptions {
  /** Further signatures the transaction needs. */
  signers?: Keypair[];
  /**
   * Reserve more resources than the simulation used. Orders of one batch share
   * a ledger entry, so it may have grown by the time the transaction runs.
   * Unused rent and event fees are refunded by the network.
   */
  headroom?: boolean;
}

/**
 * The public endpoint is a group of nodes, and some are a few seconds behind.
 * This class remembers what it has seen and never accepts an older answer.
 */
export class Network {
  readonly server: rpc.Server;
  private newestLedger = 0;
  private readonly usedSequences = new Map<string, bigint>();
  private readonly queues = new Map<string, Promise<unknown>>();

  constructor(readonly config: { rpcUrl: string; passphrase: string } = TESTNET) {
    this.server = new rpc.Server(config.rpcUrl, { timeout: 20_000 });
  }

  link(kind: 'tx' | 'contract', id: string): string {
    return `https://stellar.expert/explorer/testnet/${kind}/${id}`;
  }

  /** Runs a call without sending it and returns its result. */
  async simulate(operation: xdr.Operation, source: string) {
    const tx = this.build(new Account(source, '0'), [operation], 1);
    const result = await this.dryRun(tx);
    if (rpc.Api.isSimulationError(result)) throw toError(result.error);
    return result;
  }

  /**
   * Sends operations and waits for the result. A transaction that expired
   * without being included, or failed because the ledger changed after it was
   * simulated, is built again; the network guarantees that the old one can no
   * longer take effect.
   */
  submit(
    source: Signer,
    operations: xdr.Operation[],
    options: SubmitOptions = {},
  ): Promise<Receipt> {
    return this.inTurn(source.publicKey(), () => this.submitNow(source, operations, options));
  }

  private async submitNow(
    source: Signer,
    operations: xdr.Operation[],
    { signers = [], headroom = false }: SubmitOptions,
  ): Promise<Receipt> {
    for (let attempt = 1; ; attempt++) {
      const account = await this.account(source.publicKey());
      const lifetime = source instanceof Keypair ? LIFETIME : LIFETIME_WITH_WALLET;
      let tx = this.build(account, operations, attempt, lifetime);
      if (operations[0]!.body.type === 'invokeHostFunction') {
        const simulation = await this.dryRun(tx);
        if (rpc.Api.isSimulationError(simulation)) throw toError(simulation.error);
        if (headroom) addHeadroom(simulation);
        tx = rpc.assembleTransaction(tx, simulation).build();
      }
      tx = await signed(tx, source);
      if (signers.length > 0) tx.sign(...signers);
      const outcome = await this.send(tx);
      if (outcome.status === 'success') return outcome;
      if (attempt === ATTEMPTS) throw new Error(`transaction ${outcome.hash} ${outcome.status}`);
    }
  }

  /**
   * Sends `operation` with the resources of a different, valid call. This is
   * how a proposal that every wallet would refuse to send reaches the ledger,
   * where the contract itself has to reject it.
   */
  submitDoomed(source: Keypair, operation: xdr.Operation, valid: xdr.Operation) {
    return this.inTurn(source.publicKey(), () => this.submitDoomedNow(source, operation, valid));
  }

  private async submitDoomedNow(source: Keypair, operation: xdr.Operation, valid: xdr.Operation) {
    for (let attempt = 1; ; attempt++) {
      const simulation = await this.simulate(valid, source.publicKey());
      addHeadroom(simulation);
      const account = await this.account(source.publicKey());
      const tx = rpc
        .assembleTransaction(this.build(account, [operation], attempt), simulation)
        .build();
      tx.sign(source);
      const outcome = await this.send(tx);
      if (outcome.status !== 'expired' || attempt === ATTEMPTS) return outcome;
    }
  }

  /** Creates the account with test XLM if it does not exist yet. */
  async ensureFunded(address: string): Promise<void> {
    if ((await this.sequence(address)) === null) {
      await patiently(() => this.server.requestAirdrop(address));
    }
  }

  async latestLedger(): Promise<number> {
    const { sequence } = await patiently(() => this.server.getLatestLedger());
    this.newestLedger = Math.max(this.newestLedger, sequence);
    return this.newestLedger;
  }

  /** What an account or a contract holds of a token. `source` is any account. */
  async balance(token: string, holder: string, source: string): Promise<bigint> {
    const call = new Contract(token).call('balance', new Address(holder).toScVal());
    const { result } = await this.simulate(call, source);
    return scValToNative(result!.retval) as bigint;
  }

  private dryRun(tx: Transaction) {
    return this.upToDate(() => this.server.simulateTransaction(tx));
  }

  private async upToDate<T extends { latestLedger: number }>(read: () => Promise<T>): Promise<T> {
    for (let tries = 0; tries < 120; tries++) {
      const answer = await patiently(read);
      if (answer.latestLedger >= this.newestLedger) {
        this.newestLedger = answer.latestLedger;
        return answer;
      }
      await sleep(500);
    }
    throw new Error('the node has been behind the network for a minute');
  }

  /** Each transaction of an account needs the number after the previous one. */
  private inTurn<T>(address: string, task: () => Promise<T>): Promise<T> {
    const result = (this.queues.get(address) ?? Promise.resolve()).then(task);
    this.queues.set(
      address,
      result.catch(() => {}),
    );
    return result;
  }

  private async account(address: string): Promise<Account> {
    for (let tries = 0; tries < 20; tries++) {
      const found = await this.sequence(address);
      if (found !== null) {
        const used = this.usedSequences.get(address) ?? 0n;
        return new Account(address, String(used > found ? used : found));
      }
      // A new account takes a moment to reach every node.
      await sleep(1000);
    }
    throw new Error(`account ${address} does not exist`);
  }

  /** The last sequence number of an account, or null if there is no such account. */
  private async sequence(address: string): Promise<bigint | null> {
    const accountId = Keypair.fromPublicKey(address).xdrPublicKey();
    const key = xdr.LedgerKey.account(new xdr.LedgerKeyAccount({ accountId }));
    const { entries } = await this.upToDate(() => this.server.getLedgerEntries(key));
    const data = entries[0]?.val;
    return data?.type === 'account' ? BigInt(data.value.seqNum.toString()) : null;
  }

  /** Each further attempt offers a higher fee, in case the network is crowded. */
  private build(
    account: Account,
    operations: xdr.Operation[],
    attempt: number,
    lifetime = LIFETIME,
  ): Transaction {
    const builder = new TransactionBuilder(account, {
      fee: String(Number(BASE_FEE) * 100 * 5 ** (attempt - 1)),
      networkPassphrase: this.config.passphrase,
    });
    operations.forEach((operation) => builder.addOperation(operation));
    return builder.setTimeout(lifetime).build();
  }

  /**
   * Broadcasts a transaction, again and again if necessary, until its fate is
   * known. Only the ledger decides that: an answer to a broadcast may get lost.
   */
  private async send(tx: Transaction): Promise<Outcome> {
    const hash = tx.hash().reduce((hex, byte) => hex + byte.toString(16).padStart(2, '0'), '');
    const expires = Number(tx.timeBounds!.maxTime);
    for (let second = 0; Date.now() / 1000 < expires + 60; second++) {
      if (second % 6 === 0) await this.broadcast(tx);
      await sleep(1000);
      const result = await patiently(() => this.server.getTransaction(hash));
      if (result.status !== rpc.Api.GetTransactionStatus.NOT_FOUND) {
        this.newestLedger = Math.max(this.newestLedger, result.ledger);
        this.usedSequences.set(tx.source, BigInt(tx.sequence));
      }
      if (result.status === rpc.Api.GetTransactionStatus.SUCCESS) {
        return { status: 'success', hash, ledger: result.ledger, value: result.returnValue };
      }
      if (result.status === rpc.Api.GetTransactionStatus.FAILED) {
        const code = contractErrorCode(result.diagnosticEventsXdr ?? []);
        return { status: 'failed', hash, ledger: result.ledger, value: undefined, code };
      }
      if (Number(result.latestLedgerCloseTime) > expires) {
        return { status: 'expired', hash, ledger: result.latestLedger, value: undefined };
      }
    }
    throw new Error(`the network has stopped; transaction ${hash} may still go through`);
  }

  /** Sending the same transaction twice is harmless. */
  private async broadcast(tx: Transaction): Promise<void> {
    const { status, errorResult } = await patiently(() => this.server.sendTransaction(tx));
    const reason = errorResult?.result.type;
    // `send` finds out what happened.
    if (status !== 'ERROR' || (reason && UNDECIDED.includes(reason))) return;
    throw new Error(`the network refused the transaction: ${reason}`);
  }
}

/** Signs `tx`. A wallet must return the transaction it was given and no other. */
export async function signed(tx: Transaction, by: Signer): Promise<Transaction> {
  if (by instanceof Keypair) {
    tx.sign(by);
    return tx;
  }
  const result = await by.signTransaction(tx);
  if (String(result.hash()) !== String(tx.hash())) {
    throw new Error('the wallet returned a different transaction');
  }
  return result;
}

/**
 * Repeats a request while the public node is overloaded or out of reach. That
 * is safe for every request here, including sending the same transaction again.
 */
export async function patiently<T>(request: () => Promise<T>): Promise<T> {
  for (let attempt = 1; ; attempt++) {
    try {
      return await request();
    } catch (error) {
      if (!isTemporary(error) || attempt === 8) throw asError(error);
      await sleep(attempt * 500 * (0.5 + Math.random()));
    }
  }
}

function isTemporary(error: unknown): boolean {
  const { code, response } = error as { code?: unknown; response?: { status: number } };
  // An error message from the node. This one means "queue full; retry later".
  if (typeof code === 'number') return code === -32004;
  // Without a response, the connection failed or took too long.
  return !response || response.status === 429 || response.status >= 500;
}

/** The SDK throws the node's error messages as plain objects. */
function asError(error: unknown): Error {
  if (error instanceof Error) return error;
  return new Error((error as { message?: string }).message ?? String(error));
}

function addHeadroom(simulation: rpc.Api.SimulateTransactionSuccessResponse): void {
  const { resources } = simulation.transactionData.build();
  const fee = BigInt(simulation.minResourceFee) * 2n + 1_000_000n;
  simulation.minResourceFee = fee.toString();
  simulation.transactionData
    .setResources(
      Math.ceil(resources.instructions * 1.5) + 2_000_000,
      resources.diskReadBytes + 5_000,
      resources.writeBytes + 10_000,
    )
    .setResourceFee(fee);
}

/** Finds the contract error among the events a node recorded for a failed call. */
function contractErrorCode(events: xdr.DiagnosticEvent[]): number | undefined {
  for (const { event } of events) {
    const [kind, error] = event.body.v0.topics.map((topic) => scValToNative(topic));
    if (kind === 'error' && error?.type === 'contract') return error.code;
  }
  return undefined;
}

function toError(message: string): Error {
  const code = /Error\(Contract, #(\d+)\)/.exec(message)?.[1];
  return code ? new ContractError(Number(code)) : new Error(message.split('\n')[0]);
}

export function sleep(ms: number): Promise<void> {
  return new Promise((resolve) => setTimeout(resolve, ms));
}
