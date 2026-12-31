extern crate std;

use super::*;
use fairing_core::RATE_SCALE;
use soroban_sdk::testutils::{Address as _, IssuerFlags, Ledger};
use soroban_sdk::{token::StellarAssetClient, vec};
use std::vec::Vec as StdVec;

const BATCH: u32 = 10;
const SETTLE: u32 = 20;
const UNIT: i128 = 10_000_000;
/// Every asset has the same smallest order here, so limits can go up to this.
const HIGHEST: i128 = MAX_PREMIUM * RATE_SCALE;

fn list(env: &Env, tokens: &[Address], min_amount: i128) -> Vec<Asset> {
    let assets = tokens.iter().cloned();
    Vec::from_iter(env, assets.map(|token| Asset { token, min_amount }))
}

struct Market<'a> {
    env: Env,
    fairing: FairingClient<'a>,
    assets: StdVec<Address>,
}

impl Market<'_> {
    fn new(assets: usize) -> Self {
        let env = Env::default();
        env.mock_all_auths();
        let admin = Address::generate(&env);
        let assets: StdVec<Address> = (0..assets)
            .map(|_| {
                let asset = env.register_stellar_asset_contract_v2(admin.clone());
                asset.issuer().set_flag(IssuerFlags::RevocableFlag);
                asset.address()
            })
            .collect();
        Self::with(env, assets)
    }

    fn with(env: Env, assets: StdVec<Address>) -> Self {
        let id = env.register(Fairing, (list(&env, &assets, UNIT), BATCH, SETTLE));
        Market {
            fairing: FairingClient::new(&env, &id),
            env,
            assets,
        }
    }

    fn balance(&self, asset: u32, of: &Address) -> i128 {
        token::Client::new(&self.env, &self.assets[asset as usize]).balance(of)
    }

    /// A fresh owner who has exactly what the order sells.
    fn place(&self, sell: u32, buy: u32, amount: i128, min_rate: i128) -> (Address, Ticket) {
        let owner = Address::generate(&self.env);
        StellarAssetClient::new(&self.env, &self.assets[sell as usize]).mint(&owner, &amount);
        let ticket = self.fairing.place(&owner, &sell, &buy, &amount, &min_rate);
        (owner, ticket)
    }

    /// Three firms that no pair of which can trade: 0 to 1, 1 to 2, 2 to 0.
    fn ring(&self) -> [Address; 3] {
        let limit = RATE_SCALE * 98 / 100;
        [(0, 1), (1, 2), (2, 0)].map(|(s, b)| self.place(s, b, 100 * UNIT, limit).0)
    }

    fn pass(&self, ledgers: u32) {
        self.env.ledger().with_mut(|l| l.sequence_number += ledgers);
    }

    fn list(&self, values: &[i128]) -> Vec<i128> {
        Vec::from_slice(&self.env, values)
    }

    /// Settles batch 0 with all assets in one group.
    fn try_settle(&self, prices: &[i128], fills: &[i128]) -> Result<(), Error> {
        let one = std::vec![0; prices.len()];
        self.try_settle_in(&one, prices, fills)
    }

    fn try_settle_in(&self, groups: &[u32], prices: &[i128], fills: &[i128]) -> Result<(), Error> {
        let groups = Vec::from_slice(&self.env, groups);
        match self
            .fairing
            .try_settle(&0, &self.list(prices), &groups, &self.list(fills))
        {
            Ok(_) => Ok(()),
            Err(e) => Err(e.unwrap()),
        }
    }
}

#[test]
fn a_ring_trades_although_no_pair_matches() {
    let m = Market::new(3);
    let owners = m.ring();
    m.pass(BATCH);
    m.try_settle(&[1_000; 3], &[100 * UNIT; 3]).unwrap();
    m.fairing.claim(&0, &vec![&m.env, 0, 1, 2]);
    for (i, owner) in owners.iter().enumerate() {
        assert_eq!(m.balance(i as u32, owner), 0);
        assert_eq!(m.balance((i as u32 + 1) % 3, owner), 100 * UNIT);
        assert_eq!(m.balance(i as u32, &m.fairing.address), 0);
    }
}

#[test]
fn cheating_is_rejected_and_the_honest_result_still_goes_through() {
    let m = Market::new(3);
    m.ring();
    m.pass(BATCH);
    let full = 100 * UNIT;
    assert_eq!(m.try_settle(&[1_000; 3], &[0; 3]), Err(Error::OrderSkipped));
    assert_eq!(
        m.try_settle(&[1_000; 3], &[full, full, full - 1]),
        Err(Error::OrderSkipped)
    );
    assert_eq!(
        m.try_settle(&[900, 1_000, 1_000], &[full; 3]),
        Err(Error::WorseThanLimit)
    );
    assert_eq!(
        m.try_settle(&[1_010, 1_000, 1_000], &[full; 3]),
        Err(Error::NotFunded)
    );
    assert_eq!(
        m.try_settle(&[1_000; 3], &[full + 1, full, full]),
        Err(Error::BadFill)
    );
    assert_eq!(
        m.try_settle(&[1_000, 0, 1_000], &[full; 3]),
        Err(Error::BadPrice)
    );
    assert_eq!(m.try_settle(&[1_000; 2], &[full; 3]), Err(Error::BadShape));
    assert_eq!(m.try_settle(&[1_000; 3], &[full; 2]), Err(Error::BadShape));
    assert_eq!(m.try_settle(&[1_000; 3], &[full; 3]), Ok(()));
}

#[test]
fn an_order_nobody_can_serve_is_refunded_while_the_others_trade() {
    let m = Market::new(4);
    m.ring();
    // Asset 3 has no seller, and this customer would take any rate for it.
    let (hopeful, ticket) = m.place(0, 3, 5 * UNIT, 1);
    m.pass(BATCH);
    let full = 100 * UNIT;
    let (prices, fills) = ([1_000; 4], [full, full, full, 0]);
    assert_eq!(m.try_settle(&prices, &fills), Err(Error::OrderSkipped));
    assert_eq!(
        m.try_settle_in(&[1, 1, 1, 0], &prices, &fills),
        Err(Error::BadGroups)
    );
    // The same trick against a customer who can be served.
    assert_eq!(
        m.try_settle_in(&[0, 1, 1, 2], &prices, &[0, full, full, 0]),
        Err(Error::BadGroups)
    );
    assert_eq!(m.try_settle_in(&[0, 0, 0, 1], &prices, &fills), Ok(()));
    m.fairing.claim(&0, &vec![&m.env, 0, 1, 2, ticket.index]);
    assert_eq!(m.balance(0, &hopeful), 5 * UNIT);
}

#[test]
fn a_partial_fill_returns_the_rest() {
    let m = Market::new(2);
    let (seller, _) = m.place(0, 1, 100 * UNIT, RATE_SCALE);
    let (buyer, _) = m.place(1, 0, 40 * UNIT, RATE_SCALE * 9 / 10);
    m.pass(BATCH);
    m.try_settle(&[1_000; 2], &[40 * UNIT, 40 * UNIT]).unwrap();
    m.fairing.claim(&0, &vec![&m.env, 0]);
    m.fairing.claim(&0, &vec![&m.env, 1]);
    assert_eq!(
        (m.balance(0, &seller), m.balance(1, &seller)),
        (60 * UNIT, 40 * UNIT)
    );
    assert_eq!((m.balance(0, &buyer), m.balance(1, &buyer)), (40 * UNIT, 0));
}

#[test]
fn nothing_can_be_claimed_twice_or_early() {
    let m = Market::new(3);
    m.ring();
    let first = vec![&m.env, 0];
    assert_eq!(m.fairing.try_claim(&0, &first), Err(Ok(Error::NotSettled)));
    m.pass(BATCH);
    assert_eq!(m.fairing.try_claim(&0, &first), Err(Ok(Error::NotSettled)));
    m.try_settle(&[1_000; 3], &[100 * UNIT; 3]).unwrap();
    assert_eq!(
        m.try_settle(&[1_000; 3], &[100 * UNIT; 3]),
        Err(Error::AlreadySettled)
    );
    // Asking twice, in one call or in two, pays once.
    m.fairing.claim(&0, &vec![&m.env, 0, 0]);
    m.fairing.claim(&0, &first);
    assert_eq!(m.balance(0, &m.fairing.address), 100 * UNIT);
    assert_eq!(m.balance(1, &m.fairing.address), 0);
    assert!(m.fairing.is_claimed(&0, &0) && !m.fairing.is_claimed(&0, &1));
    assert_eq!(
        m.fairing.try_claim(&0, &vec![&m.env, 3]),
        Err(Ok(Error::UnknownOrder))
    );
    assert_eq!(
        m.fairing.try_claim(&9, &first),
        Err(Ok(Error::UnknownBatch))
    );
}

#[test]
fn an_unsettled_batch_refunds_everyone() {
    let m = Market::new(3);
    let owners = m.ring();
    m.pass(BATCH + SETTLE - 1);
    assert_eq!(
        m.fairing.try_claim(&0, &vec![&m.env, 0]),
        Err(Ok(Error::NotSettled))
    );
    m.pass(1);
    assert_eq!(
        m.try_settle(&[1_000; 3], &[100 * UNIT; 3]),
        Err(Error::BatchExpired)
    );
    m.fairing.claim(&0, &vec![&m.env, 0, 1, 2]);
    for (i, owner) in owners.iter().enumerate() {
        assert_eq!(m.balance(i as u32, owner), 100 * UNIT);
    }
}

#[test]
fn orders_can_be_cancelled_until_the_batch_closes() {
    let m = Market::new(3);
    m.ring();
    let (owner, ticket) = m.place(0, 1, 7 * UNIT, RATE_SCALE);
    assert_eq!(ticket, Ticket { batch: 0, index: 3 });
    m.fairing.cancel(&0, &3);
    assert_eq!(m.balance(0, &owner), 7 * UNIT);
    assert_eq!(m.fairing.try_cancel(&0, &3), Err(Ok(Error::AlreadyClaimed)));
    assert_eq!(
        m.try_settle(&[1_000; 3], &[100 * UNIT; 3]),
        Err(Error::BatchOpen)
    );
    m.pass(BATCH);
    assert_eq!(m.fairing.try_cancel(&0, &0), Err(Ok(Error::BatchClosed)));
    let full = 100 * UNIT;
    m.try_settle(&[1_000; 3], &[full, full, full, 0]).unwrap();
    // The cancelled order gets nothing and does not hold up the others.
    m.fairing.claim(&0, &vec![&m.env, 3, 0, 1, 2]);
    assert_eq!(m.balance(0, &owner), 7 * UNIT);
    for asset in 0..3 {
        assert_eq!(m.balance(asset, &m.fairing.address), 0);
    }
}

#[test]
fn cancelling_needs_the_owner() {
    let m = Market::new(3);
    m.ring();
    m.env.set_auths(&[]);
    assert!(m.fairing.try_cancel(&0, &0).is_err());
}

#[test]
fn a_new_batch_opens_when_the_last_one_closes_or_fills_up() {
    let m = Market::new(2);
    assert_eq!(m.fairing.latest(), None);
    let ticket = |m: &Market| m.place(0, 1, UNIT, RATE_SCALE).1;
    assert_eq!(ticket(&m), Ticket { batch: 0, index: 0 });
    m.pass(BATCH);
    for index in 0..MAX_ORDERS {
        assert_eq!(ticket(&m), Ticket { batch: 1, index });
    }
    assert_eq!(ticket(&m), Ticket { batch: 2, index: 0 });
    // A full batch can be settled at once. One-sided, so nothing trades.
    let nothing = StdVec::from([0; MAX_ORDERS as usize]);
    m.fairing
        .settle(&1, &m.list(&[1, 2]), &vec![&m.env, 0, 0], &m.list(&nothing));
}

#[test]
fn malformed_orders_are_refused() {
    let m = Market::new(2);
    let owner = Address::generate(&m.env);
    for (sell, buy, amount, rate) in [
        (0, 0, UNIT, 1),
        (0, 2, UNIT, 1),
        (2, 0, UNIT, 1),
        (0, 1, 0, 1),
        (0, 1, -UNIT, 1),
        (0, 1, UNIT, 0),
        (0, 1, UNIT, i128::MAX),
        (0, 1, i128::MAX, 1),
    ] {
        assert_eq!(
            m.fairing.try_place(&owner, &sell, &buy, &amount, &rate),
            Err(Ok(Error::BadOrder))
        );
    }
}

#[test]
#[should_panic(expected = "Error(Contract, #10)")]
fn a_market_needs_distinct_assets() {
    let env = Env::default();
    let asset = Address::generate(&env);
    let twice = list(&env, &[asset.clone(), asset], UNIT);
    env.register(Fairing, (twice, BATCH, SETTLE));
}

#[test]
#[should_panic(expected = "Error(Contract, #10)")]
fn a_market_needs_a_smallest_order() {
    let env = Env::default();
    let tokens = [Address::generate(&env), Address::generate(&env)];
    env.register(Fairing, (list(&env, &tokens, 0), BATCH, SETTLE));
}

#[test]
fn tiny_orders_and_absurd_limits_are_refused() {
    let m = Market::new(2);
    m.place(0, 1, UNIT, HIGHEST);
    let owner = Address::generate(&m.env);
    let mut orders = m.fairing.batch(&0).unwrap().orders;
    let accepted = orders.get_unchecked(0);
    for (amount, min_rate) in [(UNIT - 1, 1), (UNIT, HIGHEST + 1)] {
        let placed = m.fairing.try_place(&owner, &0, &1, &amount, &min_rate);
        assert_eq!(placed, Err(Ok(Error::BadOrder)));
        // `check` judges only orders that could have been placed.
        orders.set(
            0,
            Order {
                amount,
                min_rate,
                ..accepted.clone()
            },
        );
        let (prices, groups) = (m.list(&[1, 1]), vec![&m.env, 0, 0]);
        let checked = m
            .fairing
            .try_check(&orders, &prices, &groups, &m.list(&[0]));
        assert_eq!(checked, Err(Ok(Error::BadOrder)));
    }
}

/// The smallest orders say that one unit of the first asset is worth 20,000 of
/// the second. Limits may be 100 times off in either direction, and no more.
#[test]
fn limits_are_bounded_by_what_the_assets_are_worth() {
    let env = Env::default();
    let tokens = [Address::generate(&env), Address::generate(&env)];
    let mut assets = list(&env, &tokens, UNIT);
    let mut second = assets.get_unchecked(1);
    second.min_amount = 20_000 * UNIT;
    assets.set(1, second);
    let config = Config {
        assets,
        batch_ledgers: BATCH,
        settle_ledgers: SETTLE,
    };
    let accepts = |sell, buy, min_rate| {
        config.accepts(&Order {
            owner: tokens[0].clone(),
            sell,
            buy,
            amount: 20_000 * UNIT,
            min_rate,
        })
    };
    // Up to the general limit of a million.
    assert!(accepts(0, 1, 1_000_000 * RATE_SCALE));
    assert!(accepts(1, 0, RATE_SCALE / 200) && !accepts(1, 0, RATE_SCALE / 200 + 1));
}

#[test]
fn placing_and_cancelling_does_not_use_up_a_batch() {
    let m = Market::new(2);
    m.place(1, 0, UNIT, RATE_SCALE);
    for _ in 0..3 * MAX_ORDERS {
        let (owner, ticket) = m.place(0, 1, UNIT, RATE_SCALE);
        assert_eq!(ticket, Ticket { batch: 0, index: 1 });
        m.fairing.cancel(&0, &1);
        assert_eq!(m.balance(0, &owner), UNIT);
    }
    // A batch that was nearly full before someone left stays open too.
    let place = || m.place(0, 1, UNIT, RATE_SCALE).1;
    for index in 1..MAX_ORDERS - 1 {
        assert_eq!(place(), Ticket { batch: 0, index });
    }
    m.fairing.cancel(&0, &7);
    assert_eq!(place(), Ticket { batch: 0, index: 7 });
    let last = MAX_ORDERS - 1;
    assert_eq!(
        place(),
        Ticket {
            batch: 0,
            index: last
        }
    );
    assert_eq!(place(), Ticket { batch: 1, index: 0 });
}

/// A frozen account cannot receive tokens. Everyone else is paid in the same
/// call, and the frozen owner gets the rest once the account works again.
#[test]
fn a_frozen_customer_does_not_hold_up_the_others() {
    let m = Market::new(3);
    let owners = m.ring();
    m.place(0, 1, 100 * UNIT, 2 * RATE_SCALE);
    m.pass(BATCH);
    let full = 100 * UNIT;
    m.try_settle(&[1_000; 3], &[full, full, full, 0]).unwrap();
    let bought = StellarAssetClient::new(&m.env, &m.assets[1]);
    bought.set_authorized(&owners[0], &false);
    let everyone = vec![&m.env, 0, 1, 2, 3];
    assert_eq!(m.fairing.claim(&0, &everyone), 1);
    assert_eq!(
        (m.balance(2, &owners[1]), m.balance(0, &owners[2])),
        (full, full)
    );
    assert_eq!(m.balance(1, &owners[0]), 0);
    assert!(!m.fairing.is_claimed(&0, &0) && m.fairing.is_claimed(&0, &1));
    bought.set_authorized(&owners[0], &true);
    assert_eq!(m.fairing.claim(&0, &everyone), 0);
    assert_eq!(m.balance(1, &owners[0]), full);
    assert!(m.fairing.is_claimed(&0, &0));
    for asset in 0..3 {
        assert_eq!(m.balance(asset, &m.fairing.address), 0);
    }
}

/// A token that keeps 1% of every transfer for itself.
mod toll {
    use soroban_sdk::{contract, contractimpl, Address, Env};

    #[contract]
    pub struct Toll;

    #[contractimpl]
    impl Toll {
        pub fn balance(env: Env, id: Address) -> i128 {
            env.storage().persistent().get(&id).unwrap_or(0)
        }
        pub fn mint(env: Env, to: Address, amount: i128) {
            let balance = Self::balance(env.clone(), to.clone());
            env.storage().persistent().set(&to, &(balance + amount));
        }
        pub fn transfer(env: Env, from: Address, to: Address, amount: i128) {
            Self::mint(env.clone(), from, -amount);
            Self::mint(env, to, amount * 99 / 100);
        }
    }
}

#[test]
fn a_token_that_takes_a_fee_is_refused() {
    let env = Env::default();
    env.mock_all_auths();
    let tokens = std::vec![env.register(toll::Toll, ()), env.register(toll::Toll, ())];
    let m = Market::with(env, tokens);
    let owner = Address::generate(&m.env);
    toll::TollClient::new(&m.env, &m.assets[0]).mint(&owner, &(5 * UNIT));
    assert_eq!(
        m.fairing
            .try_place(&owner, &0, &1, &(5 * UNIT), &RATE_SCALE),
        Err(Ok(Error::BadToken))
    );
    assert_eq!(m.balance(0, &owner), 5 * UNIT);
    assert_eq!(m.fairing.latest(), None);
}

/// Dozens of markets in which everything happens in random order: orders,
/// cancellations, honest and useless settlements, claims, frozen accounts and
/// long pauses. In the end nobody has lost anything: every owner holds what the
/// accepted prices promise, and the contract holds rounding leftovers at most.
#[test]
fn whatever_happens_the_money_adds_up() {
    let mut state = 1_u64;
    let mut below = |n: u64| {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        (state >> 11) % n
    };
    let mut settled = 0;
    for _ in 0..60 {
        let n = 2 + below(3) as usize;
        let m = Market::new(n);
        // The limits for one transaction are tested in tests/resources.rs.
        m.env.cost_estimate().budget().reset_unlimited();
        let mut owners: StdVec<(u32, u32, Address)> = StdVec::new();
        let mut minted = std::vec![0_i128; n];
        for _ in 0..40 {
            let batch = m
                .fairing
                .latest()
                .map_or(0, |b| below(u64::from(b) + 1) as u32);
            let size = m.fairing.batch(&batch).map_or(0, |b| b.orders.len());
            let index = below(u64::from(size) + 1) as u32;
            match below(14) {
                0..=6 => {
                    let sell = below(n as u64) as u32;
                    let buy = (sell + 1 + below(n as u64 - 1) as u32) % n as u32;
                    let amount = UNIT + below(1_000_000_000) as i128;
                    let limit = RATE_SCALE * (90 + below(12) as i128) / 100;
                    let (owner, ticket) = m.place(sell, buy, amount, limit);
                    minted[sell as usize] += amount;
                    owners.retain(|o| (o.0, o.1) != (ticket.batch, ticket.index));
                    owners.push((ticket.batch, ticket.index, owner));
                }
                7 => drop(m.fairing.try_cancel(&batch, &index)),
                8 => m.pass(1 + below(u64::from(BATCH)) as u32),
                9..=11 => {
                    if let Some(found) = m.fairing.batch(&batch) {
                        let orders: StdVec<_> = found.orders.iter().map(|o| o.terms()).collect();
                        if let Some(s) = fairing_solver::solve(n, &orders) {
                            let groups = Vec::from_slice(&m.env, &s.groups);
                            let (prices, fills) = (m.list(&s.prices), m.list(&s.fills));
                            let nothing = m.list(&std::vec![0; orders.len()]);
                            let _ = m.fairing.try_settle(&batch, &prices, &groups, &nothing);
                            let result = m.fairing.try_settle(&batch, &prices, &groups, &fills);
                            let trades = s.fills.iter().any(|&fill| fill > 0);
                            settled += u32::from(result.is_ok() && trades);
                        }
                    }
                }
                12 => {
                    if !owners.is_empty() {
                        let (_, _, owner) = &owners[below(owners.len() as u64) as usize];
                        let asset = &m.assets[below(n as u64) as usize];
                        let token = StellarAssetClient::new(&m.env, asset);
                        token.set_authorized(owner, &(below(2) == 0));
                    }
                }
                _ => drop(m.fairing.try_claim(&batch, &vec![&m.env, index, index])),
            }
        }
        // Everything ends: accounts work again, time runs out, everyone claims.
        for (_, _, owner) in &owners {
            for asset in &m.assets {
                StellarAssetClient::new(&m.env, asset).set_authorized(owner, &true);
            }
        }
        m.pass(BATCH + SETTLE);
        let Some(last) = m.fairing.latest() else {
            continue;
        };
        let mut dust = std::vec![0_i128; n];
        for id in 0..=last {
            let orders = m.fairing.batch(&id).unwrap().orders;
            let all = Vec::from_iter(&m.env, 0..orders.len());
            assert_eq!(m.fairing.claim(&id, &all), 0);
            let settlement = m.fairing.settlement(&id);
            for (i, order) in orders.iter().enumerate().filter(|(_, o)| o.amount > 0) {
                let (filled, bought) = settlement.as_ref().map_or((0, 0), |s| {
                    let price = |asset| s.prices.get_unchecked(asset);
                    let filled = s.fills.get_unchecked(i as u32);
                    (filled, payout(filled, price(order.sell), price(order.buy)))
                });
                assert_eq!(m.balance(order.buy, &order.owner), bought);
                assert_eq!(m.balance(order.sell, &order.owner), order.amount - filled);
                assert!(bought * RATE_SCALE > filled * order.min_rate - RATE_SCALE);
                dust[order.sell as usize] += filled;
                dust[order.buy as usize] -= bought;
            }
        }
        for (asset, left) in dust.iter().enumerate() {
            let held = m.balance(asset as u32, &m.fairing.address);
            assert!(held == *left && (0..100).contains(&held), "{held} left");
        }
    }
    assert!(settled > 20, "only {settled} settlements");
}

#[test]
fn check_agrees_with_settle() {
    let m = Market::new(3);
    m.ring();
    let orders = m.fairing.batch(&0).unwrap().orders;
    let full = m.list(&[100 * UNIT; 3]);
    let one = vec![&m.env, 0, 0, 0];
    assert_eq!(
        m.fairing.check(&orders, &m.list(&[1_000; 3]), &one, &full),
        full
    );
    assert_eq!(
        m.fairing
            .try_check(&orders, &m.list(&[1_010, 1_000, 1_000]), &one, &full),
        Err(Ok(Error::NotFunded))
    );
}

/// Random markets through the real contract with real token balances: whatever
/// the solver proposes and the contract accepts can be paid out completely.
#[test]
fn random_batches_pay_out_in_full() {
    let mut seed = 7_u64;
    let mut next = |n: u64| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed % n
    };
    for round in 0..25 {
        let assets = 2 + next(5) as usize;
        let count = 3 + next(28) as usize;
        let m = Market::new(assets);
        let truth: StdVec<i128> = (0..assets).map(|_| 200 + next(3_000) as i128).collect();
        let mut owners = StdVec::new();
        for _ in 0..count {
            let sell = next(assets as u64) as u32;
            let buy = (sell + 1 + next(assets as u64 - 1) as u32) % assets as u32;
            let amount = 1 + next(5_000 * UNIT as u64) as i128;
            let rate = RATE_SCALE * truth[sell as usize] / truth[buy as usize]
                * (980 + next(30) as i128)
                / 1_000;
            owners.push(m.place(sell, buy, amount, rate).0);
        }
        m.pass(BATCH);
        let orders: StdVec<_> = m
            .fairing
            .batch(&0)
            .unwrap()
            .orders
            .iter()
            .map(|o| o.terms())
            .collect();
        let solution =
            fairing_solver::solve(assets, &orders).unwrap_or_else(|| panic!("round {round}"));
        m.try_settle_in(&solution.groups, &solution.prices, &solution.fills)
            .unwrap();
        m.env.cost_estimate().budget().reset_unlimited();
        m.fairing
            .claim(&0, &Vec::from_iter(&m.env, 0..count as u32));
        for (i, (owner, order)) in owners.iter().zip(&orders).enumerate() {
            let bought = m.balance(order.buy, owner);
            assert_eq!(
                m.balance(order.sell, owner),
                order.amount - solution.fills[i]
            );
            // Rounding costs less than one unit.
            assert!((bought + 1) * RATE_SCALE > solution.fills[i] * order.min_rate);
        }
        for asset in 0..assets as u32 {
            assert!((0..=count as i128 * 20).contains(&m.balance(asset, &m.fairing.address)));
        }
    }
}
