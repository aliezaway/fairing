//! Finds one price per asset and one fill per order for a batch.
//!
//! The work is split so that floating point never decides anything that matters:
//!
//! 1. [`prices`] finds approximate equilibrium prices with a damped Newton method;
//! 2. the prices are rounded to integers, and from then on everything is exact;
//! 3. [`fills`] turns the remaining choice (how much of the marginal orders to
//!    fill) into a flow problem and solves it on integers;
//! 4. the result is run through the same checker the contract uses.
//!
//! Anyone may write a better solver. Nothing here is trusted by the contract.

mod fills;
mod prices;

use fairing_core::{check, Order, MAX_ASSETS};
use prices::Measure;

/// Prices, groups and fills that satisfy all four rules.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Solution {
    pub prices: Vec<i128>,
    pub groups: Vec<u32>,
    pub fills: Vec<i128>,
}

/// Slightly different roundings of the same prices. A rounding that leaves an
/// asset one unit short is rare, and the next one almost always works.
const ATTEMPTS: u32 = 24;

/// Solves a batch, or returns `None` if no acceptable solution was found.
///
/// A batch without crossing orders has a valid solution in which nothing trades.
pub fn solve(assets: usize, orders: &[Order]) -> Option<Solution> {
    if !(2..=MAX_ASSETS).contains(&assets) {
        return None;
    }
    if !orders.iter().all(|o| o.is_batchable(assets as u32)) {
        return None;
    }
    let groups = prices::groups(assets, orders);
    // `share` is the part of the tolerance used for smoothing. A smaller share
    // gives sharper prices, a larger one is easier to converge. Nearly every
    // batch is solved by the first.
    let shares = [0.9, 0.5, 0.2, 0.7, 0.35, 0.1, 0.03].into_iter();
    let mut tries =
        shares.flat_map(|share| [Measure::Batch, Measure::Asset].map(|measure| (measure, share)));
    tries.find_map(|(measure, share)| {
        let log_prices = prices::equilibrium(assets, orders, &groups, share, measure);
        (0..ATTEMPTS).find_map(|attempt| {
            let prices = prices::round(&log_prices, &groups, attempt)?;
            let fills = fills::fill(orders, &prices, &groups)?;
            check(orders, &prices, &groups, &fills).ok()?;
            Some(Solution {
                prices,
                groups: groups.clone(),
                fills,
            })
        })
    })
}
