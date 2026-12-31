//! Fairing: a multi-currency batch exchange that checks its own prices.
//!
//! Orders placed during a batch wait together. Once the batch has closed,
//! anyone may propose one price per asset and one fill per order. The contract
//! accepts the first proposal that satisfies the rules in `fairing-core` and
//! rejects every other one, so proposers need no permission, bond or trust.
//!
//! There is no owner, no upgrade path and no fee. Tokens leave the contract in
//! exactly three ways: `cancel` and `claim` pay the order's owner, and nothing
//! else moves them.
#![no_std]

mod error;
mod storage;
mod types;

pub use error::Error;
pub use types::{Batch, Config, Order, Settlement, Ticket};

use fairing_core::{payout, Checker, MAX_ASSETS, MAX_RATE};
use soroban_sdk::{
    contract, contractevent, contractimpl, panic_with_error, token, Address, Env, Vec,
};

/// Most orders one batch accepts. The next order opens a new batch.
pub const MAX_ORDERS: u32 = 100;

#[contractevent]
pub struct Placed {
    #[topic]
    pub batch: u32,
    #[topic]
    pub owner: Address,
    pub index: u32,
    pub sell: u32,
    pub buy: u32,
    pub amount: i128,
    pub min_rate: i128,
}

#[contractevent]
pub struct Cancelled {
    #[topic]
    pub batch: u32,
    pub index: u32,
}

#[contractevent]
pub struct Settled {
    #[topic]
    pub batch: u32,
    pub prices: Vec<i128>,
    pub groups: Vec<u32>,
}

#[contractevent]
pub struct Claimed {
    #[topic]
    pub batch: u32,
    #[topic]
    pub owner: Address,
    pub index: u32,
    pub bought: i128,
    pub returned: i128,
}

#[contract]
pub struct Fairing;

#[contractimpl]
impl Fairing {
    /// Creates a market for a fixed list of tokens.
    ///
    /// No order may ask for more than `max_rate`, which has the same unit as
    /// `min_rate` in `place`. Set it a few times above the highest rate between
    /// any two of the tokens. The lower it is, the less a few orders with absurd
    /// limits can distort the prices of a batch.
    ///
    /// A batch takes orders for `batch_ledgers` ledgers after its first order,
    /// then accepts settlements for `settle_ledgers` ledgers. If nobody settles
    /// in time, every order can be claimed back in full.
    pub fn __constructor(
        env: Env,
        assets: Vec<Address>,
        max_rate: i128,
        batch_ledgers: u32,
        settle_ledgers: u32,
    ) {
        let count = assets.len();
        let distinct = assets
            .iter()
            .enumerate()
            .all(|(i, asset)| assets.first_index_of(asset) == Some(i as u32));
        if !(2..=MAX_ASSETS as u32).contains(&count) || !distinct {
            panic_with_error!(&env, Error::BadConfig);
        }
        let sensible = 1..=storage::KEEP_LEDGERS;
        if !(1..=MAX_RATE).contains(&max_rate)
            || !sensible.contains(&batch_ledgers)
            || !sensible.contains(&settle_ledgers)
        {
            panic_with_error!(&env, Error::BadConfig);
        }
        storage::set_config(
            &env,
            &Config {
                assets,
                max_rate,
                batch_ledgers,
                settle_ledgers,
            },
        );
    }

    /// Sells up to `amount` of asset `sell` for asset `buy`, at `min_rate` or
    /// better. The rate is units of `buy` per unit of `sell`, times 10^12.
    /// The tokens are held by the contract until `cancel` or `claim`.
    pub fn place(
        env: Env,
        owner: Address,
        sell: u32,
        buy: u32,
        amount: i128,
        min_rate: i128,
    ) -> Result<Ticket, Error> {
        owner.require_auth();
        let config = storage::config(&env);
        let order = Order {
            owner,
            sell,
            buy,
            amount,
            min_rate,
        };
        if !order.terms().is_placeable(config.assets.len()) || min_rate > config.max_rate {
            return Err(Error::BadOrder);
        }

        let now = env.ledger().sequence();
        let (id, mut batch) = match storage::latest(&env) {
            Some((id, batch)) if !batch.is_closed(now) => (id, batch),
            latest => {
                let id = latest.map_or(0, |(id, _)| id + 1);
                storage::set_latest(&env, id);
                let closes_at = now + config.batch_ledgers;
                (
                    id,
                    Batch {
                        closes_at,
                        orders: Vec::new(&env),
                    },
                )
            }
        };
        let index = batch.orders.len();
        batch.orders.push_back(order.clone());
        if batch.orders.len() == MAX_ORDERS {
            batch.closes_at = now;
        }
        storage::set_batch(&env, id, &batch);

        token_client(&env, &config, sell).transfer(
            &order.owner,
            env.current_contract_address(),
            &amount,
        );
        Placed {
            batch: id,
            owner: order.owner,
            index,
            sell,
            buy,
            amount,
            min_rate,
        }
        .publish(&env);
        Ok(Ticket { batch: id, index })
    }

    /// Takes an order back while its batch is still open.
    pub fn cancel(env: Env, batch: u32, index: u32) -> Result<(), Error> {
        let mut found = storage::batch(&env, batch).ok_or(Error::UnknownBatch)?;
        if found.is_closed(env.ledger().sequence()) {
            return Err(Error::BatchClosed);
        }
        let mut order = found.orders.get(index).ok_or(Error::UnknownOrder)?;
        order.owner.require_auth();
        if order.amount == 0 {
            return Err(Error::AlreadyClaimed);
        }
        let amount = order.amount;
        order.amount = 0;
        found.orders.set(index, order.clone());
        storage::set_batch(&env, batch, &found);

        let config = storage::config(&env);
        token_client(&env, &config, order.sell).transfer(
            &env.current_contract_address(),
            &order.owner,
            &amount,
        );
        Cancelled { batch, index }.publish(&env);
        Ok(())
    }

    /// Proposes a price and a group per asset and a fill per order for a closed
    /// batch. Anyone may call this; the first proposal that satisfies every rule
    /// becomes final. Groups separate assets that cannot trade with each other
    /// in this batch. If all of them can, every group is the same number.
    pub fn settle(
        env: Env,
        batch: u32,
        prices: Vec<i128>,
        groups: Vec<u32>,
        fills: Vec<i128>,
    ) -> Result<(), Error> {
        let config = storage::config(&env);
        let found = storage::batch(&env, batch).ok_or(Error::UnknownBatch)?;
        let now = env.ledger().sequence();
        if !found.is_closed(now) {
            return Err(Error::BatchOpen);
        }
        if found.is_expired(now, config.settle_ledgers) {
            return Err(Error::BatchExpired);
        }
        if storage::settlement(&env, batch).is_some() {
            return Err(Error::AlreadySettled);
        }
        verify(&config, &found.orders, &prices, &groups, &fills)?;
        storage::set_settlement(
            &env,
            batch,
            &Settlement {
                prices: prices.clone(),
                groups: groups.clone(),
                fills,
            },
        );
        Settled {
            batch,
            prices,
            groups,
        }
        .publish(&env);
        Ok(())
    }

    /// Pays out orders of a settled batch, or refunds orders of a batch that
    /// nobody settled in time. Tokens always go to the order's owner, so
    /// anyone may call this on their behalf.
    pub fn claim(env: Env, batch: u32, indexes: Vec<u32>) -> Result<(), Error> {
        let config = storage::config(&env);
        let found = storage::batch(&env, batch).ok_or(Error::UnknownBatch)?;
        let settlement = storage::settlement(&env, batch);
        if settlement.is_none() && !found.is_expired(env.ledger().sequence(), config.settle_ledgers)
        {
            return Err(Error::NotSettled);
        }

        let mut claimed = storage::claimed(&env, batch);
        for index in indexes.iter() {
            let order = found.orders.get(index).ok_or(Error::UnknownOrder)?;
            let bit = 1_u128 << index;
            if order.amount == 0 || claimed & bit != 0 {
                continue;
            }
            claimed |= bit;

            let (filled, bought) = match &settlement {
                Some(s) => {
                    let filled = s.fills.get_unchecked(index);
                    let price = |asset| s.prices.get_unchecked(asset);
                    (filled, payout(filled, price(order.sell), price(order.buy)))
                }
                None => (0, 0),
            };
            let returned = order.amount - filled;
            for (asset, amount) in [(order.buy, bought), (order.sell, returned)] {
                if amount > 0 {
                    token_client(&env, &config, asset).transfer(
                        &env.current_contract_address(),
                        &order.owner,
                        &amount,
                    );
                }
            }
            Claimed {
                batch,
                owner: order.owner,
                index,
                bought,
                returned,
            }
            .publish(&env);
        }
        storage::set_claimed(&env, batch, claimed);
        Ok(())
    }

    /// Runs the settlement rules on any list of orders without touching state.
    /// Returns what each order would receive. Useful for solvers and for
    /// seeing for yourself what the contract accepts.
    pub fn check(
        env: Env,
        orders: Vec<Order>,
        prices: Vec<i128>,
        groups: Vec<u32>,
        fills: Vec<i128>,
    ) -> Result<Vec<i128>, Error> {
        let config = storage::config(&env);
        let assets = config.assets.len();
        let possible = |o: Order| o.terms().is_batchable(assets) && o.min_rate <= config.max_rate;
        if !orders.iter().all(possible) {
            return Err(Error::BadOrder);
        }
        verify(&config, &orders, &prices, &groups, &fills)?;
        let mut out = Vec::new(&env);
        for (order, fill) in orders.iter().zip(fills.iter()) {
            let price = |asset| prices.get_unchecked(asset);
            out.push_back(payout(fill, price(order.sell), price(order.buy)));
        }
        Ok(out)
    }

    /// The market's tokens, highest rate and timing.
    pub fn config(env: Env) -> Config {
        storage::config(&env)
    }

    /// The number of the most recent batch, if any order was ever placed.
    pub fn latest(env: Env) -> Option<u32> {
        storage::latest(&env).map(|(id, _)| id)
    }

    /// A batch and its orders. Cancelled orders have amount zero.
    pub fn batch(env: Env, batch: u32) -> Option<Batch> {
        storage::batch(&env, batch)
    }

    /// The accepted prices and fills of a batch.
    pub fn settlement(env: Env, batch: u32) -> Option<Settlement> {
        storage::settlement(&env, batch)
    }

    /// Whether an order has been paid out or refunded.
    pub fn is_claimed(env: Env, batch: u32, index: u32) -> bool {
        index < MAX_ORDERS && storage::claimed(&env, batch) & (1_u128 << index) != 0
    }
}

/// The only gate between a proposal and a settlement.
fn verify(
    config: &Config,
    orders: &Vec<Order>,
    prices: &Vec<i128>,
    groups: &Vec<u32>,
    fills: &Vec<i128>,
) -> Result<(), Error> {
    let assets = config.assets.len();
    if prices.len() != assets || groups.len() != assets || fills.len() != orders.len() {
        return Err(Error::BadShape);
    }
    let mut checker = Checker::new(prices.iter().zip(groups.iter()))?;
    for (order, fill) in orders.iter().zip(fills.iter()) {
        checker.order(&order.terms(), fill)?;
    }
    checker.finish()?;
    Ok(())
}

fn token_client<'a>(env: &Env, config: &Config, asset: u32) -> token::Client<'a> {
    token::Client::new(env, &config.assets.get_unchecked(asset))
}

#[cfg(test)]
mod test;
