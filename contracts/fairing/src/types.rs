use soroban_sdk::{contracttype, Address, Vec};

#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Config {
    pub assets: Vec<Address>,
    /// Highest `min_rate` an order may ask for.
    pub max_rate: i128,
    pub batch_ledgers: u32,
    pub settle_ledgers: u32,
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
