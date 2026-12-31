//! Fairing: a multi-currency batch exchange that checks its own prices.
//!
//! Orders placed during a batch wait together. Once the batch has closed,
//! anyone may propose one price per asset and one fill per order. The contract
//! accepts the first proposal that satisfies the rules in `fairing-core` and
//! rejects every other one, so proposers need no permission, bond or trust.
//!
//! There is no owner, no upgrade path and no fee. Tokens leave the contract only
//! through `cancel` and `claim`, and both pay nobody but the order's owner.
#![no_std]

mod error;
mod storage;
mod types;

pub use error::Error;
pub use types::{Asset, Batch, Config, Order, Settlement, Ticket, MAX_PREMIUM};

use fairing_core::{payout, Checker, MAX_AMOUNT, MAX_ASSETS};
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
pub struct Paid {
    #[topic]
    pub batch: u32,
    #[topic]
    pub owner: Address,
    pub index: u32,
    pub asset: u32,
    pub amount: i128,
}

#[contract]
pub struct Fairing;

#[contractimpl]
impl Fairing {
    /// Creates a market for a fixed list of tokens.
    ///
    /// Each token comes with its smallest order. Choose amounts that are worth
    /// about the same, for example ten dollars: they also tell the contract
    /// roughly what the tokens are worth, so it can refuse absurd limits.
    ///
    /// A batch takes orders for `batch_ledgers` ledgers after its first order,
    /// then accepts settlements for `settle_ledgers` ledgers. If nobody settles
    /// in time, every order can be claimed back in full.
    pub fn __constructor(env: Env, assets: Vec<Asset>, batch_ledgers: u32, settle_ledgers: u32) {
        let count = assets.len();
        let distinct = assets
            .iter()
            .enumerate()
            .all(|(i, asset)| !assets.iter().take(i).any(|a| a.token == asset.token));
        let sized = |asset: Asset| (1..=MAX_AMOUNT).contains(&asset.min_amount);
        if !(2..=MAX_ASSETS as u32).contains(&count) || !distinct || !assets.iter().all(sized) {
            panic_with_error!(&env, Error::BadConfig);
        }
        let sensible = 1..=storage::KEEP_LEDGERS;
        if !sensible.contains(&batch_ledgers) || !sensible.contains(&settle_ledgers) {
            panic_with_error!(&env, Error::BadConfig);
        }
        storage::set_config(
            &env,
            &Config {
                assets,
                batch_ledgers,
                settle_ledgers,
            },
        );
    }

    /// Sells up to `amount` of asset `sell` for asset `buy`, at `min_rate` or
    /// better. The rate is units of `buy` per unit of `sell`, times 10^12.
    /// The tokens are held by the contract until `cancel` or `claim`. An order
    /// takes the place of a cancelled one if there is any, so nobody can use up
    /// a batch by placing and cancelling.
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
        if !config.accepts(&order) {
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
        let index = match batch.orders.iter().position(|o| o.amount == 0) {
            Some(free) => {
                batch.orders.set(free as u32, order.clone());
                free as u32
            }
            None => {
                batch.orders.push_back(order.clone());
                batch.orders.len() - 1
            }
        };
        if batch.orders.len() == MAX_ORDERS && batch.orders.iter().all(|o| o.amount > 0) {
            batch.closes_at = now;
        }
        storage::set_batch(&env, id, &batch);

        let token = token_client(&env, &config, sell);
        let here = env.current_contract_address();
        let before = token.balance(&here);
        token.transfer(&order.owner, &here, &amount);
        if token.balance(&here) != before + amount {
            return Err(Error::BadToken);
        }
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
    ///
    /// A payment that a token refuses, for example because the owner's account
    /// is frozen, is left for later and does not hold up any other. Returns how
    /// many payments were refused.
    pub fn claim(env: Env, batch: u32, indexes: Vec<u32>) -> Result<u32, Error> {
        let config = storage::config(&env);
        let found = storage::batch(&env, batch).ok_or(Error::UnknownBatch)?;
        let settlement = storage::settlement(&env, batch);
        if settlement.is_none() && !found.is_expired(env.ledger().sequence(), config.settle_ledgers)
        {
            return Err(Error::NotSettled);
        }

        let here = env.current_contract_address();
        let mut paid = storage::paid(&env, batch);
        let mut refused = 0;
        for index in indexes.iter() {
            let order = found.orders.get(index).ok_or(Error::UnknownOrder)?;
            let (filled, bought) = match &settlement {
                Some(s) => {
                    let filled = s.fills.get_unchecked(index);
                    let price = |asset| s.prices.get_unchecked(asset);
                    (filled, payout(filled, price(order.sell), price(order.buy)))
                }
                None => (0, 0),
            };
            let bit = 1_u128 << index;
            let returned = order.amount - filled;
            for (done, asset, amount) in [
                (&mut paid.0, order.buy, bought),
                (&mut paid.1, order.sell, returned),
            ] {
                if *done & bit != 0 {
                    continue;
                }
                if amount > 0 {
                    let token = token_client(&env, &config, asset);
                    if !matches!(token.try_transfer(&here, &order.owner, &amount), Ok(Ok(()))) {
                        refused += 1;
                        continue;
                    }
                    Paid {
                        batch,
                        owner: order.owner.clone(),
                        index,
                        asset,
                        amount,
                    }
                    .publish(&env);
                }
                *done |= bit;
            }
        }
        storage::set_paid(&env, batch, paid);
        Ok(refused)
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
        // A cancelled order has no amount left but was fine when it was placed.
        let possible = |o: Order| {
            o.amount == 0 && o.terms().is_batchable(config.assets.len()) || config.accepts(&o)
        };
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

    /// The market's tokens, their smallest orders, and its timing.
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

    /// Whether an order has been paid out or refunded completely.
    pub fn is_claimed(env: Env, batch: u32, index: u32) -> bool {
        let (bought, returned) = storage::paid(&env, batch);
        index < MAX_ORDERS && bought & returned & (1_u128 << index) != 0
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
    token::Client::new(env, &config.assets.get_unchecked(asset).token)
}

#[cfg(test)]
mod test;
