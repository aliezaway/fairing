use fairing_core::RATE_SCALE;
use soroban_sdk::{contracttype, Address, Vec};

/// An order may ask for at most this many times the rate that the smallest
/// orders of its two assets suggest.
pub const MAX_PREMIUM: i128 = 100;

#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Asset {
    pub token: Address,
    /// Smallest order that sells this asset. These amounts should be worth about
    /// the same in every asset, because they also bound what orders may ask for.
    pub min_amount: i128,
}

#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Config {
    pub assets: Vec<Asset>,
    pub batch_ledgers: u32,
    pub settle_ledgers: u32,
}

impl Config {
    /// Whether an order fits this market. Tiny orders and absurd limits are kept
    /// out because a few of them could spoil a batch for everyone else.
    pub(crate) fn accepts(&self, order: &Order) -> bool {
        if !order.terms().is_placeable(self.assets.len()) {
            return false;
        }
        let smallest = |asset| self.assets.get_unchecked(asset).min_amount;
        let (sell, buy) = (smallest(order.sell), smallest(order.buy));
        order.amount >= sell && order.min_rate * sell <= MAX_PREMIUM * RATE_SCALE * buy
    }
}

/// Assets are positions in [`Config::assets`].
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Order {
    pub owner: Address,
    pub sell: u32,
    pub buy: u32,
    pub amount: i128,
    pub min_rate: i128,
}

impl Order {
    pub(crate) fn terms(&self) -> fairing_core::Order {
        fairing_core::Order {
            sell: self.sell,
            buy: self.buy,
            amount: self.amount,
            min_rate: self.min_rate,
        }
    }
}

/// All orders of a batch live in one entry. Users who place orders at the same
/// time therefore touch the same ledger keys, and neither transaction can be
/// invalidated by the other taking "its" slot.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Batch {
    /// First ledger in which the batch no longer accepts orders.
    pub closes_at: u32,
    pub orders: Vec<Order>,
}

impl Batch {
    pub(crate) fn is_closed(&self, ledger: u32) -> bool {
        ledger >= self.closes_at
    }

    /// Settling stops exactly when refunds start, so an order can never be both.
    pub(crate) fn is_expired(&self, ledger: u32, settle_ledgers: u32) -> bool {
        ledger >= self.closes_at.saturating_add(settle_ledgers)
    }
}

#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Settlement {
    /// Prices can be compared within a group.
    pub prices: Vec<i128>,
    pub groups: Vec<u32>,
    pub fills: Vec<i128>,
}

/// Where an order was filed.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Ticket {
    pub batch: u32,
    pub index: u32,
}
