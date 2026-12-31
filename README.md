# Fairing

Fairing is a currency exchange on Stellar that clears many orders in many currencies at once, at one
set of prices. Anyone may work out those prices. The contract checks them and refuses any result that
skips an order, trades it below its limit or cannot pay everyone.

It is for payment and remittance companies. Money flows mostly one way for each of them, so they keep
running out of one currency while another piles up. One firm has dollars and needs euros, a second
has euros and needs rand, a third has rand and needs dollars. No two of them can trade with each
other, but all three can trade together.

## How to run

**In the browser: <https://aliezaway.github.io/fairing/>.** Edit the orders, propose your own dishonest
result to the contract on testnet, or run the whole flow. There is nothing to install and no wallet is
needed. With the [Varial](https://varialwallet.com/) wallet (formerly Freighter) set to Test Net you
can trade along with an order of your own.

**On your computer** you need Node 22.12 or newer. No keys, wallet or configuration.

```bash
npm install
npm run demo
```

The demo takes about a minute and a half on Stellar testnet. It deploys a new market, lets twelve
firms place 24 orders, tries five ways to cheat, forces one of them onto the ledger, then settles
honestly and pays everyone. It prints links to the transactions as it goes.

`npm run dev` starts the same website locally.

## Already on testnet

|                                            | 12 firms, 24 orders                                                                                                          | 50 firms, 100 orders                                                                                                         |
| ------------------------------------------ | ---------------------------------------------------------------------------------------------------------------------------- | ---------------------------------------------------------------------------------------------------------------------------- |
| Contract                                   | [`CDOKDE…425WSM`](https://stellar.expert/explorer/testnet/contract/CDOKDEAF4GHU6CBXD2JPHL3HJO6FMXYDZLBNADD2EBN7PV7MJY425WSM) | [`CBFSIL…DZL3Q3`](https://stellar.expert/explorer/testnet/contract/CBFSILA74ESNAEJALHCE3ET6WMLJZDQVY2WS63GUX6MIELPWG7DZL3Q3) |
| A dishonest result, rejected on the ledger | [OrderSkipped](https://stellar.expert/explorer/testnet/tx/317e5837ca469e9180fc6dead5af18d2b5b052c814ad5f45f893b90c1682f1c0)  | [OrderSkipped](https://stellar.expert/explorer/testnet/tx/a5e8fe62c3f3e56fdcffde3c1cfa6ab29985c0f05cd18d41995fac0d1778bc4c)  |
| The honest result, accepted                | [settlement](https://stellar.expert/explorer/testnet/tx/1b5b2609b0335f680ccae3897679dcb6ad56469564346d7fdf0c7ed4dfd34fb4)    | [settlement](https://stellar.expert/explorer/testnet/tx/0fefff7596d832994f11771b598b8c265c08ae77442e2bbbd3a18de65875da88)    |
| Customers paid                             | [first payout](https://stellar.expert/explorer/testnet/tx/16a4b7101710eb4613b98684fd02e5ba80a35e16b6dd4e77e6693a29a4f663ba)  | [first payout](https://stellar.expert/explorer/testnet/tx/49c75c90b806e1e617e1800bc1240491d3e39ed6b2e68b8bda4d3f7cdf4ddf91)  |

The transactions of both runs are listed in [`deployments/`](deployments). Open a rejected one to see
contract error 4, `OrderSkipped`. Both contracts run the code in `app/public/fairing.wasm`. To
compare, with the [Stellar CLI](https://developers.stellar.org/docs/tools/cli):

```bash
stellar contract fetch --network testnet --id CDOKDEAF4GHU6CBXD2JPHL3HJO6FMXYDZLBNADD2EBN7PV7MJY425WSM --out-file deployed.wasm
cmp deployed.wasm app/public/fairing.wasm && echo identical
```

In the example market, 17% of the money offered would trade if every currency pair cleared on its
own. In one batch, 73% trades. Over 300 random markets of the same kind, the averages are 21% and
63%. All these orders are made up to resemble one-way payment flows, so take this as an illustration
and not as a forecast.

## The problem

Stellar's built-in exchange has few traders in most currencies. On 31 December 2026 at 20:22 UTC,
these shares of the money were lost compared with the rate for ten units:

| Swap         | 10,000 | 50,000 | 100,000 |
| ------------ | ------ | ------ | ------- |
| USDC to EURC | 0.14%  | 0.30%  | 15.00%  |
| USDC to AUDD | 51.59% | 84.21% | 91.43%  |
| USDC to ZARZ | 35.94% | 92.46% | 96.08%  |

The main pair, dollars to euros, works well up to 50,000 at this moment. That changes during the day:
at 06:51 UTC, 50,000 lost 4.80% and 100,000 lost 52.25%.

`npm run market` prints today's numbers. They cover the classic order book and pools. Exchanges built
as contracts, such as Soroswap, Aquarius and Curve, are not included and may be cheaper.

Fairing does not create liquidity. It lets needs that already exist meet each other, and returns
whatever finds no match.

## How it works

1. **Collect.** The first order opens a batch. Orders say what they sell, what they want and the
   lowest rate they accept. The contract holds the tokens.
2. **Solve.** When the batch has closed, anyone computes one price per currency and one fill per
   order. This is the hard part, and it happens off-chain.
3. **Check.** The contract goes through the orders once and accepts the result only if all four rules
   hold:

   | Rule                                                                               | Otherwise        |
   | ---------------------------------------------------------------------------------- | ---------------- |
   | No order is filled for more than it offered, or paid more than an account can hold | `BadFill`        |
   | No order trades at a price below its lowest rate                                   | `WorseThanLimit` |
   | An order that still beats its lowest rate with 0.1% taken off is filled completely | `OrderSkipped`   |
   | For each currency, sellers pay in at least what buyers take out                    | `NotFunded`      |

4. **Pay.** Everyone receives what they bought and what they did not sell. If nobody settles in time,
   everyone gets a full refund.

Payouts are rounded down to whole units, which costs an order less than 0.0000001 of a token.

Some orders cannot trade at any price, for example if nobody in the batch sells what they want. The
solver may leave those out. The contract checks that nothing in the batch could have paid them,
apart from such rounding leftovers (`BadGroups`).

The contract has no owner, no upgrade function and no fee. Settling 100 orders used 1.2% of the
computation one transaction may use. `npm run costs` reads this from testnet.

[docs/design.md](docs/design.md) has the reasoning, the measurements and what can still go wrong.

## What it builds on

Clearing many assets at one set of prices is the idea of SPEEDEX, which the Stellar Development
Foundation described as
[CAP-44](https://github.com/stellar/stellar-protocol/blob/master/core/cap-0044.md) and
[CAP-45](https://github.com/stellar/stellar-protocol/blob/master/core/cap-0045.md). Both are drafts
that would change the network itself. Fairing gets there with an ordinary contract, by verifying prices
instead of computing them.

[CoW Protocol](https://docs.cow.fi/cow-protocol/reference/core/auctions/competition-rules) runs batch
auctions on Ethereum. Its contract checks each order's limit, while equal prices are a rule that
approved, bonded solvers must follow. In Fairing the contract checks equal prices too, so solvers need
no approval and no bond.

No code was taken from either project.

## What is not done

- Testnet only, and nobody has audited the contract.
- The tokens in the demo are issued by throwaway accounts, and the firms are simulated.
- Varial, formerly Freighter, is the only wallet the website supports. That part was tested with a
  stand-in that speaks the extension's protocol and signs with a throwaway key, not yet with the
  extension itself.
- Nobody runs a solver as a service. The demo and the website each solve their own batch.
- When several sets of prices are fair, the solver picks one. See
  [what a solver can still do](docs/design.md#what-a-solver-can-still-do).

## Code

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

The compiled contract and solver are included in `app/public`. To rebuild them, install the
[Stellar CLI](https://developers.stellar.org/docs/tools/cli) and run `npm run build:contract` and
`npm run build:solver`.

## License

[Apache-2.0](LICENSE)
