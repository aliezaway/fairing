# Design

## The rules

A batch has orders `i`, each selling up to `amount` units of asset `sell` for asset `buy` at `min_rate`
or better. A result is a price `p` and a group `g` for every asset, and a `fill` for every order. An
order receives `payout = floor(fill * p[sell] / p[buy])`.

Orders with `g[sell] < g[buy]` are left out: their `fill` must be 0. Orders with `g[sell] > g[buy]`
make the result invalid. Cancelled orders are ignored. For all others the contract requires:

1. `0 <= fill <= amount`, and the payout is at most 2^63 - 1, the most an account can hold
2. `fill = 0`, or `p[sell] / p[buy] >= min_rate`
3. `fill = amount`, or 99.9% of the payout for the whole amount is no more than `min_rate` asks for
4. for every asset, the sum of fills selling it is at least the sum of payouts buying it

Everything is computed with integers, and nothing can overflow: the permitted ranges are small enough,
and the one product that could be larger stops at the largest number. The only implementation is [`fairing-core`](../crates/fairing-core/src/lib.rs).

**One price for everyone.** There is a single price per asset, so two orders for the same pair trade
at the same price, whoever came first. What they receive is rounded down to whole units.

**Why limits apply before rounding.** An order can receive up to one smallest unit less than its limit
times its fill: 0.0000001 for ordinary Stellar assets. A stricter rule sounds better but is worse. An
order for a few units often has no exact price, and if someone else's order had to be filled exactly to
serve it, the whole batch would be stuck. We tried: with twelve such orders added to ordinary batches,
our solver then failed on 35 of 2,000. With the rule above, it settles all 2,000. Rule 3 looks at the
rounded payout instead, so nobody has to trade when rounding eats the gain.

**Nothing to skim.** Each trade brings in and takes out the same value at the batch prices, apart from
rounding. Rule 4 says no asset runs short. So whatever is left over is worth less, at the batch prices,
than one smallest unit of what each filled order buys. In the testnet run with 100 orders, 0.0000415 of
one token remained.

**Doing nothing is not a way out.** If any order within a group clearly beats its limit, as rule 3
defines it, at the proposed prices, a result without trades breaks rule 3. It passes only at prices
where no such order clearly wants to trade. If a circle of orders gains by more than the tolerance,
such prices do not exist: whatever makes one of them unattractive makes another one better.

Rule 3 has no exception for payouts too large for any account. An earlier version had one, and it was a
hole: with prices a factor of 1,000 apart, every order looked either unattractive or too large, and the
contract accepted a result in which nobody traded. Nobody would have lost tokens, but anyone could have
blocked a batch. The tests `absurd_prices_do_not_excuse_doing_nothing`, `a_circle_that_gains_always_trades`
and `no_prices_excuse_doing_nothing` now attack this directly.

**Why groups.** Suppose someone wants a currency at any price, and nobody in the batch sells it. That
order beats its limit at every normal price, so without groups rule 3 would force the prices to
extremes until it no longer does, and the batch might have no valid result left. Groups let the solver
leave such an order out. Orders may only lead from lower to higher groups, so nothing flows back out of
the higher groups to pay for what the order wants. A test goes through every possible grouping of
random batches to confirm that no order with a way back is ever left out.

There is one exception, and it is tiny. Payouts are rounded down, and what that leaves over in the
higher groups could pay for something. Per other order in the batch, that is worth less than one
smallest unit of the asset this other order buys. This limits the value, not the number of units: half
a unit of an expensive asset can be hundreds of units of a cheap one. The tests
`an_order_left_out_can_miss_only_rounding_leftovers` and `leftovers_are_small_in_value_not_in_units`
show such cases.

**Why 0.1%.** With exact limits, a fair result in whole units may not exist: an order exactly at its
limit is filled partly, and rounding moves the price a little. The tolerance leaves room for that. An
order within a group can therefore miss out only if trading would have gained it about 0.1% or less
(exactly: 1/999).

## A batch from start to end

| State   | From                                             | What is possible                      |
| ------- | ------------------------------------------------ | ------------------------------------- |
| Open    | first order                                      | `place`, `cancel`                     |
| Closed  | `batch_ledgers` later, or when order 100 arrives | `settle`, by anyone                   |
| Settled | first result that passes                         | `claim` pays bought and unsold tokens |
| Expired | `settle_ledgers` after closing without a result  | `claim` refunds everything            |

`claim` can be called by anyone and always pays the order's owner. Payments that were already made are
skipped, so two people claiming at the same time do not get in each other's way. `check` applies the
rules to any list of orders without changing anything. The website uses it for its cheating section.

Orders of a batch are stored together in one ledger entry. Otherwise each order would need its own
entry, and a transaction to settle 100 orders would have to load all of them.

## Measurements

Testnet, full batch of 100 orders, five currencies, 31 December 2026. Shares are of the limits for one
transaction. The transactions are in
[`deployments/testnet-full-batch.json`](../deployments/testnet-full-batch.json), and `npm run costs`
prints the numbers while the public node still has them.

| Call               | Computation | Memory | Bytes written | Events | Fee in XLM |
| ------------------ | ----------- | ------ | ------------- | ------ | ---------- |
| `place`, order 1   | 0.3%        | 3.2%   | 1.1%          | 3.5%   | 0.125      |
| `place`, order 100 | 1.2%        | 4.0%   | 14.3%         | 3.5%   | 0.021      |
| `settle`           | 1.2%        | 3.4%   | 1.8%          | 1.8%   | 0.239      |
| `claim`, 20 orders | 1.4%        | 4.7%   | 2.7%          | 55.2%  | 0.023      |

The fees of the first order and of `settle` are mostly rent for new ledger entries.

The solver works on random orders with two to eight assets. It looks for prices at which every
currency is in balance, then turns them into whole units. The tests require a result the contract
accepts:

| Assets | Orders                                | Solved           |
| ------ | ------------------------------------- | ---------------- |
| 4 to 8 | 80 to 100                             | 1,000 of 1,000   |
| 3 to 6 | 20 to 60                              | 4,000 of 4,000   |
| 2 to 5 | 2 to 12                               | 20,000 of 20,000 |
| 2 to 4 | 2 to 20, of a few smallest units each | 9,979 of 10,000  |

On another 200,000 batches of ordinary size that it had never seen, the solver missed one. The last row is
a stress test: the smallest order keeps such amounts out of a real market.

If no result is found, the batch expires and everyone is refunded. Large amounts are not a problem until
they come close to what an account can hold: with orders of up to 3 * 10^18 smallest units (300 billion
tokens), 200 of 200 batches were solved.

## What a solver can still do

- **Choose among fair prices.** If a seller accepts 0.90 and a buyer offers 1.10, many prices in between
  can pass, and the first result to arrive is final. In a batch with many orders the range is narrow.
  With two orders it can be wide. A limit is therefore a promise you should be happy with.
- **Choose among orders at the edge.** Orders within about 0.1% of their limit may be filled or not.
- **Trade in the batch itself.** Its orders follow the same rules and get the same prices.

## Attacks and what stops them

Each of these has a test that carries the attack out.

- **Sabotage with absurd limits.** Someone can place a chain of tiny orders against themselves that only
  match at absurd rates, in currencies nobody else trades in that batch. Every link pushes prices further
  apart. In an early version, four such orders at a rate of a million left our solver without a result for
  72 of 100 batches. Now every asset has a smallest order, about ten dollars in the example market. These
  amounts also tell the contract roughly what the assets are worth, and it refuses limits more than 100
  times off. Prices have more digits, and the solver measures the balance of each currency on its own when
  its usual measure fails. The same attack now blocks none of 1,000 batches, and chains across up to
  eight currencies none of 500.
- **Using up a batch.** Placing and cancelling gains nothing, because the next order takes the place of
  the cancelled one. Filling all 100 places takes 100 real orders of at least the smallest size, and later
  orders simply go to the next batch.
- **Accounts that cannot be paid.** A customer may be frozen by a token's issuer, or have no trustline for
  what they bought. `claim` pays everyone else in the same call and leaves that one payment for later.
- **Tokens that take a fee.** The contract compares its balance before and after each deposit and refuses
  an order if the amounts differ.
- **Everything at once.** `whatever_happens_the_money_adds_up` runs dozens of markets through random
  orders, cancellations, honest and useless settlements, frozen accounts and pauses. In the end every owner
  holds exactly what the accepted prices promise.

## What remains

- **Orders are public.** Someone can look at a batch and place an order just before it closes. They get
  the same price as everyone, but they can influence it. Nobody can push anyone below their limit.
- **Issuers have power over their tokens.** An issuer that can claw back a token can take it from the
  contract too, which can leave too little for others who are owed that token.
- **Expiry of storage.** Every write makes sure that an entry lives for at least another 15 days or so.
  After that it may be archived. It must then be restored before `claim`, which costs a fee but loses
  nothing.
