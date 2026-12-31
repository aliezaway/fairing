# Fairing

**A hundred currency orders, settled in one transaction, at one set of prices. And nobody has to trust
the one who set them.**

[Try it in your browser](https://aliezaway.github.io/fairing/) ·
[See it on testnet](#proof-on-testnet) · [Read the design](docs/design.md)

Picture three payment companies. Berlin has euros and needs rand. Johannesburg has rand and needs dollars.
New York has dollars and needs euros. No two of them can trade. All three can, at the same moment.

Today each of them goes to market alone and pays for it: on Stellar's built-in exchange, turning 100,000
USDC into the rand token ZARZ loses 96% of the money. Fairing puts their orders into one batch and finds
the prices at which they pay each other. In our example market, 73% of the money on offer trades. Pair
by pair, it would be 17%.

Anyone may work out those prices, because the contract trusts no one. It checks every order and throws
out the whole result if a single customer is skipped, pushed below their limit or left unpaid.

## Try to cheat it

Open the [website](https://aliezaway.github.io/fairing/) and be the crooked solver. Skip a customer, bend
a price, overfill a friend, or type in numbers of your own. The live contract on testnet answers, usually
in well under a second, and names the rule you broke.

Then press **Run on testnet** and watch a whole market go by in about 90 seconds. You need no wallet. If
you have [Varial](https://varialwallet.com/) (formerly Freighter), set it to Test Net and put an order of
your own into the batch.

## How to run

You need Node 22.12 or newer. There are no keys, environment variables or configuration.

```bash
git clone https://github.com/aliezaway/fairing.git
cd fairing
npm install
npm run demo
```

`npm run demo` does in a terminal what the website does in the browser. It deploys a fresh market on
testnet, places 24 orders from twelve firms and tries five ways to cheat. One of them it forces onto the
ledger, so you can watch it fail in public. Then it settles honestly and pays everyone, with links to the
transactions. `npm run dev` starts the website locally.

## Proof on testnet

|                                            | 12 firms, 24 orders                                                                                                          | 50 firms, 100 orders                                                                                                         |
| ------------------------------------------ | ---------------------------------------------------------------------------------------------------------------------------- | ---------------------------------------------------------------------------------------------------------------------------- |
| Contract                                   | [`CDEBVU…GMKXR2`](https://stellar.expert/explorer/testnet/contract/CDEBVUVAJZGEVI6BEJOP7FMR7D55PM7YR5EFHLV2FM3LQN6VMTGMKXR2) | [`CDFUK3…RMNXOH`](https://stellar.expert/explorer/testnet/contract/CDFUK34WKNXED2H7TQIL6VOLQN3NFYZUYQSMFUPL3ICEM3VFWERMNXOH) |
| A dishonest result, rejected on the ledger | [OrderSkipped](https://stellar.expert/explorer/testnet/tx/9890eada17a001522bb38dffced9eb89b4cc6d360b5d543c22354e0d697d0310)  | [OrderSkipped](https://stellar.expert/explorer/testnet/tx/429a43acfef88c17fe6d16ded63d9ecee835e2eeca7156bbe40f28e1d5448492)  |
| The honest result, accepted                | [settlement](https://stellar.expert/explorer/testnet/tx/fd9b0e627ff47c37824180ced55e934013a12f0f2b98a3dc4579b3b099a358ef)    | [settlement](https://stellar.expert/explorer/testnet/tx/84ccc58ea77d096939356581a91a2b4e2ba449157ff6a6dcbdb4856117d98303)    |
| Customers paid                             | [first payout](https://stellar.expert/explorer/testnet/tx/8796f49eb4f6d93e5e046fbd40cf69e8c8d75613bdb813617fab93979bfb2f82)  | [first payout](https://stellar.expert/explorer/testnet/tx/fda0dcbf2dec22b5006de00f1589fddbb74c198478b88dce41c0bb2d8d102977)  |

Settling all 100 orders took one transaction, 1.2% of the computation it may use, and a fee of 0.24 XLM.
Every transaction of both runs is in [`deployments/`](deployments), and `npm run costs` reads the figures
back from testnet for as long as the public node keeps them.

Both contracts run exactly the code in this repository. Check it with the
[Stellar CLI](https://developers.stellar.org/docs/tools/cli):

```bash
stellar contract fetch --network testnet --id CDEBVUVAJZGEVI6BEJOP7FMR7D55PM7YR5EFHLV2FM3LQN6VMTGMKXR2 --out-file deployed.wasm
cmp deployed.wasm app/public/fairing.wasm && echo identical
```

## Thin markets eat the money

For a payment company, money flows mostly one way. One currency runs out while another piles up, and
swapping it back is where the money goes. This is the share lost on Stellar's order book and pools,
compared with the rate for ten units, on 31 December 2026 at 20:22 UTC:

| Swap         | 10,000 | 50,000 | 100,000 |
| ------------ | ------ | ------ | ------- |
| USDC to EURC | 0.14%  | 0.30%  | 15.00%  |
| USDC to AUDD | 51.59% | 84.21% | 91.43%  |
| USDC to ZARZ | 35.94% | 92.46% | 96.08%  |

`npm run market` prints the numbers for this minute. It reads the classic order book and pools, not
contract-based exchanges such as Soroswap, Aquarius and Curve.

The other side of the trade often exists. It just wants a third currency. An exchange that works pair by
pair cannot see that. Fairing can, because it matches needs and not pairs. Across 300 simulated markets
of one-way payment flows, one batch moved 63% of the money on offer. Pair by pair moved 21%. That is
three times as much money, from the same orders.

## How it works

Finding fair prices is hard. Checking them is easy. So Fairing does the hard part off-chain and the part
that matters on-chain.

1. **Collect.** The first order opens a batch. Each order says what it sells, what it wants and the lowest
   rate it accepts. The contract holds the tokens, and turns away tiny orders and absurd limits that could
   spoil the batch for everyone else.
2. **Solve.** Once the batch closes, anyone computes one price per currency and one fill per order.
3. **Check.** The contract goes through the orders once. The first result that passes all four rules is
   final:

   | Rule                                                                               | Otherwise        |
   | ---------------------------------------------------------------------------------- | ---------------- |
   | No order is filled for more than it offered, or paid more than an account can hold | `BadFill`        |
   | No order trades at a price below its lowest rate                                   | `WorseThanLimit` |
   | An order that still beats its lowest rate with 0.1% taken off is filled completely | `OrderSkipped`   |
   | For each currency, sellers pay in at least what buyers take out                    | `NotFunded`      |

4. **Pay.** Everyone gets what they bought, plus whatever they did not sell. If nobody settles in time,
   everyone gets a full refund.

Two orders for the same pair get the same price, whoever came first and whoever they know. Payouts round
down by less than 0.0000001 of a token. If nothing in the batch can pay for an order, the solver may leave
it out, and the contract checks that claim too (`BadGroups`).

There is no owner, no upgrade function and no fee. The rules you see are the rules you get.

## From protocol proposal to working contract

Clearing many assets at one set of prices is the idea behind SPEEDEX. The Stellar Development Foundation
drafted it as [CAP-44](https://github.com/stellar/stellar-protocol/blob/master/core/cap-0044.md) and
[CAP-45](https://github.com/stellar/stellar-protocol/blob/master/core/cap-0045.md), two changes to the
network itself. Fairing needs no change to the network. It verifies prices instead of computing them, and
that fits into an ordinary contract with 98% of the computation to spare.

[CoW Protocol](https://docs.cow.fi/cow-protocol/reference/core/auctions/competition-rules) runs batch
auctions on Ethereum. There, equal prices are a rule that approved, bonded solvers have to follow. In
Fairing the contract enforces them, so anyone can be a solver, with no approval and no bond.

No code was taken from either project.

## Code

The four rules are written once, in Rust, and shared by the contract and the solver. The tests check them
against a second version in TypeScript. On 25,000 random batches of 2 to 100 orders, the solver found a
result for every one.

| Folder                                                  | Content                                                      |
| ------------------------------------------------------- | ------------------------------------------------------------ |
| [`crates/fairing-core`](crates/fairing-core/src/lib.rs) | The four rules, shared by contract and solver                |
| [`contracts/fairing`](contracts/fairing/src/lib.rs)     | The contract                                                 |
| [`crates/solver`](crates/solver/src/lib.rs)             | Finds prices and fills                                       |
| [`crates/solver-wasm`](crates/solver-wasm/src/lib.rs)   | The solver for browser and Node                              |
| [`app/src/lib`](app/src/lib)                            | Testnet client and the demo flow, used by script and website |
| [`app/src/ui`](app/src/ui)                              | The website                                                  |

```bash
npm test            # solver and client, checked against a second version of the rules
npm run test:rust   # rules, contract and solver; needs Rust
```

The compiled contract and solver are in `app/public`. To rebuild them, install the
[Stellar CLI](https://developers.stellar.org/docs/tools/cli) and run `npm run build:contract` and
`npm run build:solver`.

## Status

Fairing runs on testnet, with simulated firms and demo tokens, and has not been audited. The wallet flow
was tested with a stand-in for the Varial extension. [docs/design.md](docs/design.md) covers the
reasoning behind every rule, the measurements and the known risks.

## License

[Apache-2.0](LICENSE)
