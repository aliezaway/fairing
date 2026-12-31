//! The rules that make a batch fair.
//!
//! A batch is a list of orders ("sell up to `amount` of asset `sell` for asset
//! `buy`, at `min_rate` or better"). A solution is one price per asset and one
//! fill per order. Finding a good solution is hard; checking one is a single
//! pass over the orders:
//!
//! 1. every fill is between zero and the order's amount;
//! 2. no filled order trades at a price worse than its limit;
//! 3. every order whose payout would beat its limit by more than
//!    [`TOLERANCE_BPS`] is filled completely;
//! 4. for every asset, what sellers pay in covers what buyers take out.
//!
//! Payouts are whole units, rounded down, so an order can receive up to one
//! smallest unit less than price times fill. Rule 2 has to allow that: if
//! limits had to hold after rounding, a stranger's order of a few units could
//! leave a batch without any solution. Rule 3 looks at the rounded payout, so
//! nobody has to trade an amount so small that rounding eats the gain.
//!
//! Some orders can never trade: if nobody sells what an order buys, no price
//! helps. Comparing its limit with the batch prices would still force those
//! prices to extremes and could make the whole batch unsolvable. A solution
//! therefore also sorts the assets into numbered groups. An order from a lower
//! to a higher group is left out; an order from a higher to a lower group makes
//! the solution invalid. So nothing ever leaves the higher groups to pay for
//! what an order that is left out would take from them. All it could get is
//! what rounding leaves over there, which for every other order is worth less
//! than one smallest unit of the asset that order buys. Rules 2 and 3 apply
//! within each group.
//!
//! All arithmetic is on integers and cannot overflow for inputs within the
//! bounds below. This crate is `no_std` and is the only implementation of the
//! rules: the contract enforces it and the solver tests itself against it.
#![no_std]

/// Most assets one market can hold.
pub const MAX_ASSETS: usize = 8;
/// `min_rate` is "units of `buy` per unit of `sell`" times this.
pub const RATE_SCALE: i128 = 1_000_000_000_000;
/// Largest `min_rate` any market can accept (a rate of one million). A market
/// sets its own, lower bound: see `max_rate` in the contract.
pub const MAX_RATE: i128 = 1_000_000 * RATE_SCALE;
/// Largest accepted price. Prices are relative, so only ratios matter. The more
/// digits there are, the further apart currencies can be without losing
/// precision; with this many, 100 of the largest orders still add up in `i128`.
pub const MAX_PRICE: i128 = 100_000_000_000_000_000;
/// Largest order and largest payout: what a classic Stellar balance can hold.
pub const MAX_AMOUNT: i128 = i64::MAX as i128;
/// How far a limit must be beaten before a complete fill is mandatory.
pub const TOLERANCE_BPS: i128 = 10;

const BPS: i128 = 10_000;

/// The part of an order that matters for clearing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Order {
    pub sell: u32,
    pub buy: u32,
    pub amount: i128,
    pub min_rate: i128,
}

/// Why a proposed solution is not acceptable.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Violation {
    /// A price is missing, zero, negative or above [`MAX_PRICE`].
    BadPrice,
    /// A fill is negative, larger than the order, or pays more than an account
    /// can hold.
    BadFill,
    /// A filled order would trade at a price below its limit.
    WorseThanLimit,
    /// An order that clearly beats its limit was not filled completely.
    OrderSkipped,
    /// Buyers of an asset would take out more than sellers paid in.
    NotFunded,
    /// An order is ruled out by the groups although it might be able to trade,
    /// or an order between two groups is filled.
    BadGroups,
}

impl Order {
    /// Whether the order can be accepted in a market with `assets` assets.
    pub fn is_placeable(&self, assets: u32) -> bool {
        self.sell < assets
            && self.buy < assets
            && self.sell != self.buy
            && (1..=MAX_AMOUNT).contains(&self.amount)
            && (1..=MAX_RATE).contains(&self.min_rate)
    }

    /// Whether the order can be part of a batch: it was placeable when it was
    /// accepted and may have been cancelled since, which sets its amount to zero.
    pub fn is_batchable(&self, assets: u32) -> bool {
        let amount = if self.amount == 0 { 1 } else { self.amount };
        Order { amount, ..*self }.is_placeable(assets)
    }

    /// Rule 2: the price `sell_price / buy_price` is at least the limit.
    pub fn may_fill(&self, sell_price: i128, buy_price: i128) -> bool {
        sell_price * RATE_SCALE >= self.min_rate * buy_price
    }

    /// Rule 3: a complete fill at these prices beats the limit by more than the
    /// tolerance. This has no exception for payouts too large to be made: with
    /// one, absurd prices would excuse skipping anybody. The product saturates
    /// far above anything the right side can reach.
    pub fn must_fill(&self, sell_price: i128, buy_price: i128) -> bool {
        let bought = payout(self.amount, sell_price, buy_price);
        let after_tolerance = (RATE_SCALE / BPS) * (BPS - TOLERANCE_BPS);
        bought.saturating_mul(after_tolerance) > self.amount * self.min_rate
    }
}

/// What `fill` units are worth in the asset being bought, rounded down.
pub fn payout(fill: i128, sell_price: i128, buy_price: i128) -> i128 {
    fill * sell_price / buy_price
}

/// Checks a solution one order at a time, so callers never need to collect the
/// orders into memory.
#[derive(Debug)]
pub struct Checker {
    prices: [i128; MAX_ASSETS],
    groups: [u32; MAX_ASSETS],
    pot: [i128; MAX_ASSETS],
    len: usize,
}

impl Checker {
    /// Starts a check. `assets` must yield the price and the group of each asset.
    pub fn new(assets: impl IntoIterator<Item = (i128, u32)>) -> Result<Self, Violation> {
        let mut checker = Checker {
            prices: [0; MAX_ASSETS],
            groups: [0; MAX_ASSETS],
            pot: [0; MAX_ASSETS],
            len: 0,
        };
        for (price, group) in assets {
            if checker.len == MAX_ASSETS || !(1..=MAX_PRICE).contains(&price) {
                return Err(Violation::BadPrice);
            }
            checker.prices[checker.len] = price;
            checker.groups[checker.len] = group;
            checker.len += 1;
        }
        Ok(checker)
    }

    /// Applies rules 1 to 3 to one order and returns its payout. The order must
    /// be [batchable](Order::is_batchable).
    pub fn order(&mut self, order: &Order, fill: i128) -> Result<i128, Violation> {
        let (sell, buy) = (order.sell as usize, order.buy as usize);
        if sell >= self.len || buy >= self.len {
            return Err(Violation::BadPrice);
        }
        if fill < 0 || fill > order.amount {
            return Err(Violation::BadFill);
        }
        if order.amount == 0 {
            return Ok(0);
        }
        if self.groups[sell] != self.groups[buy] {
            let ruled_out = self.groups[sell] < self.groups[buy] && fill == 0;
            return if ruled_out {
                Ok(0)
            } else {
                Err(Violation::BadGroups)
            };
        }
        let (sell_price, buy_price) = (self.prices[sell], self.prices[buy]);
        let out = payout(fill, sell_price, buy_price);
        if out > MAX_AMOUNT {
            return Err(Violation::BadFill);
        }
        if fill < order.amount && order.must_fill(sell_price, buy_price) {
            return Err(Violation::OrderSkipped);
        }
        if fill > 0 && !order.may_fill(sell_price, buy_price) {
            return Err(Violation::WorseThanLimit);
        }
        self.pot[sell] += fill;
        self.pot[buy] -= out;
        Ok(out)
    }

    /// Applies rule 4 and returns what is left over per asset.
    ///
    /// Leftovers are rounding dust only: a trade moves equal value in and out
    /// at batch prices, so a solution cannot skim value into the pot.
    pub fn finish(self) -> Result<[i128; MAX_ASSETS], Violation> {
        if self.pot.iter().any(|&left| left < 0) {
            return Err(Violation::NotFunded);
        }
        Ok(self.pot)
    }
}

/// Checks a complete solution held in memory and returns the dust per asset.
pub fn check(
    orders: &[Order],
    prices: &[i128],
    groups: &[u32],
    fills: &[i128],
) -> Result<[i128; MAX_ASSETS], Violation> {
    if orders.len() != fills.len() {
        return Err(Violation::BadFill);
    }
    if prices.len() != groups.len() {
        return Err(Violation::BadGroups);
    }
    let mut checker = Checker::new(prices.iter().copied().zip(groups.iter().copied()))?;
    for (order, &fill) in orders.iter().zip(fills) {
        checker.order(order, fill)?;
    }
    checker.finish()
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    fn order(sell: u32, buy: u32, amount: i128, min_rate: i128) -> Order {
        Order {
            sell,
            buy,
            amount,
            min_rate,
        }
    }

    /// All three assets in one group.
    const ONE: [u32; 3] = [0; 3];

    /// Three firms, each short of what the next one holds. No two match.
    fn ring() -> [Order; 3] {
        let limit = RATE_SCALE * 98 / 100;
        [
            order(0, 1, 100, limit),
            order(1, 2, 100, limit),
            order(2, 0, 100, limit),
        ]
    }

    #[test]
    fn a_ring_clears_at_one_price() {
        assert_eq!(
            check(&ring(), &[5, 5, 5], &ONE, &[100; 3]),
            Ok([0; MAX_ASSETS])
        );
    }

    #[test]
    fn each_rule_has_its_own_error() {
        let ring = ring();
        let even = [1_000; 3];
        assert_eq!(
            check(&ring, &[1_000, 0, 1_000], &ONE, &[100; 3]),
            Err(Violation::BadPrice)
        );
        assert_eq!(
            check(&ring, &even, &ONE, &[101, 100, 100]),
            Err(Violation::BadFill)
        );
        assert_eq!(
            check(&ring, &even, &ONE, &[-1, 100, 100]),
            Err(Violation::BadFill)
        );
        assert_eq!(
            check(&ring, &[900, 1_000, 1_000], &ONE, &[100; 3]),
            Err(Violation::WorseThanLimit)
        );
        assert_eq!(
            check(&ring, &even, &ONE, &[0; 3]),
            Err(Violation::OrderSkipped)
        );
        assert_eq!(
            check(&ring, &[1_010, 1_000, 1_000], &ONE, &[100; 3]),
            Err(Violation::NotFunded)
        );
    }

    #[test]
    fn a_cancelled_order_is_ignored() {
        let mut orders = ring().to_vec_with(order(0, 2, 0, 1));
        orders.rotate_right(1);
        assert!(check(&orders, &[7; 3], &ONE, &[0, 100, 100, 100]).is_ok());
    }

    /// Assets 0 and 1 trade with each other. Someone wants asset 2 at any price,
    /// but nobody sells it.
    #[test]
    fn an_order_that_cannot_trade_does_not_disturb_the_others() {
        let orders = [
            order(0, 1, 100, RATE_SCALE * 98 / 100),
            order(1, 0, 100, RATE_SCALE * 98 / 100),
            order(0, 2, 100, 1),
        ];
        let (prices, fills) = ([1_000; 3], [100, 100, 0]);
        assert_eq!(
            check(&orders, &prices, &ONE, &fills),
            Err(Violation::OrderSkipped)
        );
        assert!(check(&orders, &prices, &[0, 0, 1], &fills).is_ok());
        assert_eq!(
            check(&orders, &prices, &[1, 1, 0], &fills),
            Err(Violation::BadGroups)
        );
        assert_eq!(
            check(&orders, &prices, &[0, 0, 1], &[100, 100, 1]),
            Err(Violation::BadGroups)
        );
    }

    #[test]
    fn groups_cannot_be_used_to_skip_an_order_that_could_trade() {
        for a in 0..3 {
            for b in 0..3 {
                for c in 0..3 {
                    let accepted = check(&ring(), &[1; 3], &[a, b, c], &[0; 3]);
                    assert!(accepted.is_err(), "groups {a} {b} {c}");
                }
            }
        }
    }

    #[test]
    fn a_limit_within_the_tolerance_may_be_left_open() {
        let near = order(0, 1, 100, RATE_SCALE * 9_995 / 10_000);
        assert!(near.may_fill(1, 1) && !near.must_fill(1, 1));
        let far = order(0, 1, 100, RATE_SCALE * 9_980 / 10_000);
        assert!(far.must_fill(1, 1));
    }

    /// At a price of 2/3, two units are worth one and a third and pay one.
    #[test]
    fn nobody_has_to_trade_when_rounding_eats_the_gain() {
        let limit = RATE_SCALE * 6 / 10;
        assert!(order(0, 1, 2, limit).may_fill(2, 3));
        assert!(!order(0, 1, 2, limit).must_fill(2, 3));
        assert!(order(0, 1, 3, limit).must_fill(2, 3));
    }

    #[test]
    fn a_payout_must_fit_into_an_account() {
        let half = MAX_AMOUNT / 2 + 1;
        let orders = [
            order(0, 1, half, RATE_SCALE),
            order(1, 0, MAX_AMOUNT, 1),
            order(1, 0, MAX_AMOUNT, 1),
        ];
        assert_eq!(
            check(&orders, &[2, 1, 1], &ONE, &[half, MAX_AMOUNT, MAX_AMOUNT]),
            Err(Violation::BadFill)
        );
    }

    /// Prices far apart make some payouts too large for any account. That must
    /// not become an excuse to settle a batch without trades.
    #[test]
    fn absurd_prices_do_not_excuse_doing_nothing() {
        let ring = ring().map(|o| Order {
            amount: 10_000_000_000,
            ..o
        });
        let powers = || (0..18).map(|e| 10_i128.pow(e));
        for a in powers() {
            for b in powers() {
                for c in powers() {
                    let accepted = check(&ring, &[a, b, c], &ONE, &[0; 3]);
                    assert_eq!(accepted, Err(Violation::OrderSkipped), "{a} {b} {c}");
                }
            }
        }
    }

    /// Payouts round down, and what is left over can be enough for an order
    /// that groups leave out. This is the only way such an order could trade.
    #[test]
    fn an_order_left_out_can_miss_only_rounding_leftovers() {
        let orders = [
            order(0, 1, 1, RATE_SCALE * 9 / 10),
            order(1, 2, 2, RATE_SCALE / 2),
            order(2, 1, 1, RATE_SCALE),
        ];
        let prices = [3, 3, 4];
        assert!(check(&orders, &prices, &ONE, &[1, 2, 1]).is_ok());
        assert!(check(&orders, &prices, &[0, 1, 1], &[0, 2, 1]).is_ok());
    }

    /// What rounding leaves over is small in value. In units it can be a lot:
    /// here half a unit of asset 2 is worth 500 units of asset 1.
    #[test]
    fn leftovers_are_small_in_value_not_in_units() {
        let orders = [
            order(0, 1, 500, RATE_SCALE * 9 / 10),
            order(1, 2, 1500, RATE_SCALE / 1000),
            order(2, 1, 1, RATE_SCALE * 1000),
        ];
        let prices = [1, 1, 1000];
        let dust = check(&orders, &prices, &[0, 1, 1], &[0, 1500, 1]).unwrap();
        assert_eq!(dust[..3], [0, 500, 0]);
        assert!(dust[1] * prices[1] < prices[2]);
    }

    #[test]
    fn extreme_values_do_not_overflow() {
        let huge = order(0, 1, MAX_AMOUNT, MAX_RATE);
        for prices in [[1, MAX_PRICE], [MAX_PRICE, 1], [MAX_PRICE; 2]] {
            for fill in [0, 1, MAX_AMOUNT] {
                let _ = check(&[huge], &prices, &[0, 0], &[fill]);
            }
        }
    }

    extern crate std;
    use std::vec::Vec;
    trait With {
        fn to_vec_with(&self, extra: Order) -> Vec<Order>;
    }
    impl With for [Order; 3] {
        fn to_vec_with(&self, extra: Order) -> Vec<Order> {
            self.iter().copied().chain([extra]).collect()
        }
    }

    proptest! {
        /// Under every accepted grouping, an order that is left out has no way
        /// back through other orders from what it buys to what it sells, so
        /// nobody could have paid for it.
        #[test]
        fn left_out_orders_could_not_have_traded(
            raw in prop::collection::vec((0u32..4, 1u32..4), 1..8),
        ) {
            // Limits so high that only the groups decide whether this passes.
            let orders: Vec<Order> = raw.iter().map(|&(s, d)| order(s, (s + d) % 4, 9, MAX_RATE)).collect();
            let mut way = [[false; 4]; 4];
            for o in &orders {
                way[o.sell as usize][o.buy as usize] = true;
            }
            for (via, a, b) in (0..64).map(|i| (i / 16, i / 4 % 4, i % 4)) {
                way[a][b] |= way[a][via] && way[via][b];
            }
            for code in 0..256_u32 {
                let groups = [code % 4, code / 4 % 4, code / 16 % 4, code / 64];
                if check(&orders, &[1; 4], &groups, &std::vec![0; orders.len()]).is_ok() {
                    for o in &orders {
                        let left_out = groups[o.sell as usize] != groups[o.buy as usize];
                        prop_assert!(!(left_out && way[o.buy as usize][o.sell as usize]));
                    }
                }
            }
        }

        /// Three orders in a circle that all gain can never be sent home
        /// without a trade, whatever the prices, groups, sizes and limits.
        #[test]
        fn a_circle_that_gains_always_trades(
            sizes in prop::array::uniform3(5.0..15.0_f64),
            rates in prop::array::uniform2(-3.0..3.0_f64),
            surplus in 0.005..0.5_f64,
            log_prices in prop::array::uniform3(0.0..17.0_f64),
            groups in prop::array::uniform3(0u32..3),
        ) {
            let limits = [rates[0], rates[1], -rates[0] - rates[1] + (1.0 - surplus).log10()];
            let orders = [0, 1, 2].map(|i| {
                // Large enough that one smallest unit is nothing next to the surplus.
                let amount = 10_f64.powf(sizes[i] - limits[i].min(0.0)) as i128;
                let limit = (10_f64.powf(limits[i]) * RATE_SCALE as f64) as i128;
                order(i as u32, (i as u32 + 1) % 3, amount.min(MAX_AMOUNT), limit)
            });
            let prices = log_prices.map(|p| (10_f64.powf(p) as i128).clamp(1, MAX_PRICE));
            prop_assert!(check(&orders, &prices, &groups, &[0; 3]).is_err());
        }

        /// Nobody can skim: whatever is accepted leaves less value behind than
        /// one rounding unit per filled order.
        #[test]
        fn accepted_solutions_leave_only_dust(
            raw in prop::collection::vec((0u32..3, 1u32..3, 1i128..50, 1i128..3_000_000_000_000), 1..6),
            prices in prop::collection::vec(1i128..20, 3),
            fills in prop::collection::vec(0i128..50, 6),
        ) {
            let orders: Vec<Order> = raw.iter().map(|&(s, d, a, r)| order(s, (s + d) % 3, a, r)).collect();
            let fills: Vec<i128> = orders.iter().zip(&fills).map(|(o, &f)| f.min(o.amount)).collect();
            if let Ok(dust) = check(&orders, &prices, &ONE, &fills) {
                let left: i128 = (0..3).map(|i| dust[i] * prices[i]).sum();
                let bound: i128 = orders.iter().zip(&fills).filter(|(_, &f)| f > 0).map(|(o, _)| prices[o.buy as usize]).sum();
                prop_assert!(left <= bound);
            }
        }
    }
}
