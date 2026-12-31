/**
 * A complete market on testnet with throwaway accounts: demo tokens, a fresh
 * Fairing contract and a group of firms that trade. Used by the demo script
 * and by the website, so both show the same thing.
 */
import { Address, Asset, Keypair, Operation, hash, type xdr } from '@stellar/stellar-sdk';
import { Spec } from '@stellar/stellar-sdk/contract';
import { CURRENCIES, type DemoOrder, VISITOR } from './book.ts';
import { Fairing, type Order } from './fairing.ts';
import { type Network, type Signer, type Wallet, patiently, sleep } from './network.ts';
import { UNIT } from './solver.ts';

export interface Sandbox {
  fairing: Fairing;
  /** Pays for calls that anyone may make: settling and claiming. */
  operator: Keypair;
  firms: Keypair[];
  assets: Asset[];
  /** Trades along with the order marked `VISITOR`. */
  visitor: Wallet | undefined;
}

export type Log = (message: string, transaction?: string) => void;

/** How long the example batch can be settled: about an hour. */
const SETTLE_LEDGERS = 720;
/** The network's limits for one transaction. */
const MAX_OPERATIONS = 100;
const MAX_SIGNATURES = 20;

export async function createSandbox(
  network: Network,
  wasm: Uint8Array,
  orders: DemoOrder[],
  log: Log,
  visitor?: Wallet,
): Promise<Sandbox> {
  const operator = Keypair.random();
  const firms = Array.from({ length: Math.max(...orders.map((o) => o.firm)) + 1 }, () =>
    Keypair.random(),
  );
  const assets = CURRENCIES.map((c) => new Asset(c.code, operator.publicKey()));

  await patiently(() => network.server.requestAirdrop(operator.publicKey()));
  if (visitor) {
    const mine = orders.filter((o) => o.firm === VISITOR);
    await network.ensureFunded(visitor.publicKey());
    const operations = tokensFor(visitor, operator, assets, mine);
    const { hash } = await network.submit(visitor, operations, { signers: [operator] });
    log('Your account received demo tokens', hash);
  }
  for (const group of fundingGroups(operator, firms, assets, orders)) {
    const { hash } = await network.submit(operator, group.operations, { signers: group.firms });
    log(`${group.firms.length} firms funded with demo tokens`, hash);
  }

  const wasmHash = hash(wasm);
  const [, ...tokens] = await Promise.all([
    upload(network, operator, wasm, wasmHash),
    ...assets.map((asset, i) =>
      network.submit(firms[i]!, [Operation.createStellarAssetContract({ asset })]),
    ),
  ]);
  log(`${tokens.length} token contracts deployed`, tokens[0]!.hash);

  const spec = Spec.fromWasm(wasm);
  const deployed = await network.submit(operator, [
    Operation.createCustomContract({
      address: new Address(operator.publicKey()),
      wasmHash,
      constructorArgs: spec.funcArgsToScVals('__constructor', {
        assets: assets.map((asset, i) => ({
          token: asset.contractId(network.config.passphrase),
          min_amount: BigInt(CURRENCIES[i]!.smallest) * BigInt(UNIT),
        })),
        batch_ledgers: openLedgers(firms.length, orders.length),
        settle_ledgers: SETTLE_LEDGERS,
      }),
    }),
  ]);
  const id = Address.fromScVal(deployed.value!).toString();
  log(`Fairing contract ${id} deployed`, deployed.hash);
  return { fairing: new Fairing(network, id, spec), operator, firms, assets, visitor };
}

/**
 * Places every order. Each firm sends one transaction per ledger. The first
 * order opens the batch, so a visitor goes first and can take their time.
 */
export async function placeOrders(
  sandbox: Sandbox,
  orders: DemoOrder[],
  log: Log,
): Promise<number> {
  const { fairing, firms, visitor } = sandbox;
  const batches: number[] = [];
  const placeAll = async (owner: Signer, f: number) => {
    const name = f === VISITOR ? 'You' : `Firm ${letter(f)}`;
    for (const { firm: _, ...terms } of orders.filter((o) => o.firm === f)) {
      const { ticket, hash } = await fairing.place(owner, terms);
      batches.push(ticket.batch);
      log(`${name} placed order ${ticket.index + 1} in batch ${ticket.batch}`, hash);
    }
  };
  if (visitor) await placeAll(visitor, VISITOR);
  await Promise.all(firms.map(placeAll));
  return Math.min(...batches);
}

/** Waits until the batch no longer accepts orders and returns it. */
export async function waitUntilClosed(
  { fairing, operator }: Sandbox,
  batch: number,
  onWait: (ledgersLeft: number) => void,
): Promise<Order[]> {
  const found = await fairing.batch(operator.publicKey(), batch);
  if (!found) throw new Error(`batch ${batch} does not exist`);
  for (;;) {
    const left = found.closesAt - (await fairing.network.latestLedger());
    onWait(Math.max(left, 0));
    if (left <= 0) break;
    await sleep(2500);
  }
  return (await fairing.batch(operator.publicKey(), batch))!.orders;
}

/** Pays out every order of a settled batch. */
export async function claimAll(
  { fairing, operator }: Sandbox,
  batch: number,
  count: number,
  log: Log,
) {
  const size = 20;
  for (let first = 0; first < count; first += size) {
    const indexes = Array.from({ length: Math.min(size, count - first) }, (_, i) => first + i);
    const { hash, refused } = await fairing.claim(operator, batch, indexes);
    log(`Orders ${first + 1} to ${first + indexes.length} paid out`, hash);
    if (refused > 0) log(`${refused} payments were refused and can be claimed later`);
  }
}

/** What the contract still holds per asset after everyone was paid. */
export function leftovers(sandbox: Sandbox): Promise<bigint[]> {
  return Promise.all(sandbox.assets.map((_, i) => holdings(sandbox, i, sandbox.fairing.id)));
}

export function holdings(
  { fairing, assets, operator }: Sandbox,
  asset: number,
  holder: string,
): Promise<bigint> {
  const token = assets[asset]!.contractId(fairing.network.config.passphrase);
  return fairing.network.balance(token, holder, operator.publicKey());
}

/** A, B, C and so on; after Z comes A2. */
export function letter(firm: number): string {
  if (firm === VISITOR) return 'You';
  const round = Math.floor(firm / 26);
  return String.fromCharCode(65 + (firm % 26)) + (round > 0 ? round + 1 : '');
}

/** How long the batch has to stay open for every order to arrive. */
function openLedgers(firms: number, orders: number): number {
  // A full batch closes by itself, so there is no harm in allowing plenty.
  if (orders >= 100) return 60;
  // Two ledgers per order of a firm, and more if many firms share a ledger.
  return 4 + 2 * Math.ceil(orders / firms) + Math.floor(firms / 6);
}

/** Creates the firms and hands each exactly the tokens its orders sell. */
function fundingGroups(issuer: Keypair, firms: Keypair[], assets: Asset[], orders: DemoOrder[]) {
  const groups: { firms: Keypair[]; operations: xdr.Operation[] }[] = [];
  firms.forEach((firm, f) => {
    const mine = orders.filter((o) => o.firm === f);
    const operations = [
      Operation.createAccount({ destination: firm.publicKey(), startingBalance: '100' }),
      ...tokensFor(firm, issuer, assets, mine),
    ];
    const last = groups.at(-1);
    const fits =
      last &&
      last.operations.length + operations.length <= MAX_OPERATIONS &&
      // The issuer signs as well.
      last.firms.length + 2 <= MAX_SIGNATURES;
    if (fits) {
      last.firms.push(firm);
      last.operations.push(...operations);
    } else {
      groups.push({ firms: [firm], operations });
    }
  });
  return groups;
}

/** Accepts the tokens these orders touch and pays in exactly what they sell. */
function tokensFor(
  owner: Signer,
  issuer: Keypair,
  assets: Asset[],
  orders: DemoOrder[],
): xdr.Operation[] {
  const destination = owner.publicKey();
  const used = [...new Set(orders.flatMap((o) => [o.sell, o.buy]))];
  return [
    ...used.map((a) => Operation.changeTrust({ asset: assets[a]!, source: destination })),
    ...used.flatMap((a) => {
      const units = orders.filter((o) => o.sell === a).reduce((sum, o) => sum + o.amount, 0n);
      const payment = { destination, asset: assets[a]!, amount: toDecimal(units) };
      return units > 0n ? [Operation.payment({ ...payment, source: issuer.publicKey() })] : [];
    }),
  ];
}

export function toDecimal(units: bigint): string {
  const unit = BigInt(UNIT);
  return `${units / unit}.${String(units % unit).padStart(7, '0')}`;
}

async function upload(network: Network, source: Keypair, wasm: Uint8Array, wasmHash: Uint8Array) {
  const known = await network.server.getContractWasmByHash(wasmHash).catch(() => null);
  if (!known) await network.submit(source, [Operation.uploadContractWasm({ wasm })]);
}
