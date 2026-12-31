//! Exact fills for given integer prices.
//!
//! At fixed prices every trade moves the same value out of one asset and into
//! another, so choosing fills is a flow problem on a graph with one node per
//! asset. Orders that must be filled are constants, orders below their limit
//! are absent, and the few marginal orders in between are the variables. The
//! flow that trades the most value is found by successive shortest paths.
//!
//! Token amounts are integers, so value cannot be split arbitrarily. After the
//! flow is known, partially filled orders are reduced to a forest and rounded
//! from its leaves inwards, each time in favour of the asset that is settled.

use fairing_core::{payout, Order, MAX_AMOUNT};
use std::collections::VecDeque;

#[derive(Clone, Copy)]
struct Marginal {
    order: usize,
    sell: usize,
    buy: usize,
    /// Value if completely filled, and value currently filled.
    cap: i128,
    flow: i128,
}

/// Returns fills, or `None` if these prices cannot clear the batch.
pub fn fill(orders: &[Order], prices: &[i128], groups: &[u32]) -> Option<Vec<i128>> {
    let price = |o: &Order| (prices[o.sell as usize], prices[o.buy as usize]);
    let mut fills = vec![0; orders.len()];
    // Value paid into each asset minus value taken out, if everything marginal trades.
    let mut surplus = vec![0_i128; prices.len()];
    let mut marginal = Vec::new();
    for (i, o) in orders.iter().enumerate() {
        let (sell_price, buy_price) = price(o);
        let ruled_out = groups[o.sell as usize] != groups[o.buy as usize];
        if o.amount == 0 || ruled_out || !o.may_fill(sell_price, buy_price) {
            continue;
        }
        if payout(o.amount, sell_price, buy_price) > MAX_AMOUNT {
            // No account could hold this. The order can be skipped only at its limit.
            if o.must_fill(sell_price, buy_price) {
                return None;
            }
            continue;
        }
        let value = o.amount * sell_price;
        let (sell, buy) = (o.sell as usize, o.buy as usize);
        surplus[sell] += value;
        surplus[buy] -= value;
        if o.must_fill(sell_price, buy_price) {
            fills[i] = o.amount;
        } else {
            marginal.push(Marginal {
                order: i,
                sell,
                buy,
                cap: value,
                flow: value,
            });
        }
    }

    balance(&mut marginal, &mut surplus, prices)?;
    break_cycles(&mut marginal, prices.len());
    for m in marginal.iter().filter(|m| m.flow == m.cap) {
        fills[m.order] = orders[m.order].amount;
    }
    round_partials(orders, prices, &marginal, &mut fills);
    Some(fills)
}

/// Removes as little value as possible from marginal orders until every asset
/// balances. Reducing an order moves surplus from the asset it sells to the
/// asset it buys; restoring a reduced order moves it back.
///
/// Integer prices rarely balance value exactly, and they need not: a shortfall
/// worth less than one unit always disappears, because payouts are rounded
/// down while the amount paid in is a whole number.
fn balance(marginal: &mut [Marginal], surplus: &mut [i128], prices: &[i128]) -> Option<()> {
    let n = surplus.len();
    let mut stuck = vec![false; n];
    while let Some(start) = (0..n).find(|&a| surplus[a] > 0 && !stuck[a]) {
        let mut cost = vec![i64::MAX; n];
        let mut via: Vec<Option<(usize, bool)>> = vec![None; n];
        cost[start] = 0;
        for _ in 0..n {
            for (i, m) in marginal.iter().enumerate() {
                if m.flow > 0 && cost[m.sell] != i64::MAX && cost[m.sell] + 1 < cost[m.buy] {
                    cost[m.buy] = cost[m.sell] + 1;
                    via[m.buy] = Some((i, true));
                }
                if m.flow < m.cap && cost[m.buy] != i64::MAX && cost[m.buy] - 1 < cost[m.sell] {
                    cost[m.sell] = cost[m.buy] - 1;
                    via[m.sell] = Some((i, false));
                }
            }
        }
        let Some(end) = (0..n)
            .filter(|&a| surplus[a] < 0 && cost[a] != i64::MAX)
            .min_by_key(|&a| cost[a])
        else {
            stuck[start] = true;
            continue;
        };

        let mut path = Vec::new();
        let mut at = end;
        while at != start {
            let (i, reduce) = via[at]?;
            path.push((i, reduce));
            at = if reduce {
                marginal[i].sell
            } else {
                marginal[i].buy
            };
            if path.len() > n {
                return None;
            }
        }
        let room = |&(i, reduce): &(usize, bool)| {
            let m = &marginal[i];
            if reduce {
                m.flow
            } else {
                m.cap - m.flow
            }
        };
        let amount = path
            .iter()
            .map(room)
            .min()?
            .min(surplus[start])
            .min(-surplus[end]);
        for (i, reduce) in path {
            marginal[i].flow += if reduce { -amount } else { amount };
        }
        surplus[start] -= amount;
        surplus[end] += amount;
    }
    (0..n).all(|a| -surplus[a] < prices[a]).then_some(())
}

fn is_partial(m: &Marginal) -> bool {
    m.flow > 0 && m.flow < m.cap
}

/// Shifts value around cycles of partial orders until none is left. Balances
/// do not change, and neither does the total: at the optimum, going round a
/// cycle gains nothing in either direction.
fn break_cycles(marginal: &mut [Marginal], assets: usize) {
    while let Some(cycle) = find_cycle(marginal, assets) {
        let room = cycle
            .iter()
            .map(|&(i, up)| {
                let m = &marginal[i];
                if up {
                    m.cap - m.flow
                } else {
                    m.flow
                }
            })
            .min()
            .unwrap_or(0);
        for (i, up) in cycle {
            marginal[i].flow += if up { room } else { -room };
        }
    }
}

/// A cycle among partial orders, ignoring direction. The flag says whether the
/// order is walked from the asset it sells to the asset it buys.
fn find_cycle(marginal: &[Marginal], assets: usize) -> Option<Vec<(usize, bool)>> {
    let mut forest: Vec<(usize, usize, usize)> = Vec::new();
    for (i, m) in marginal.iter().enumerate().filter(|(_, m)| is_partial(m)) {
        // Is there already a path from `buy` back to `sell`?
        let mut from: Vec<Option<(usize, usize)>> = vec![None; assets];
        let mut queue = VecDeque::from([m.buy]);
        let mut seen = vec![false; assets];
        seen[m.buy] = true;
        while let Some(at) = queue.pop_front() {
            for &(edge, a, b) in &forest {
                let next = if a == at {
                    b
                } else if b == at {
                    a
                } else {
                    continue;
                };
                if !seen[next] {
                    seen[next] = true;
                    from[next] = Some((edge, at));
                    queue.push_back(next);
                }
            }
        }
        if seen[m.sell] {
            let mut cycle = vec![(i, true)];
            let mut at = m.sell;
            while let Some((edge, previous)) = from[at] {
                cycle.push((edge, marginal[edge].sell == previous));
                at = previous;
            }
            return Some(cycle);
        }
        forest.push((i, m.sell, m.buy));
    }
    None
}

/// Chooses integer fills for the partial orders, which form a forest.
fn round_partials(orders: &[Order], prices: &[i128], marginal: &[Marginal], fills: &mut [i128]) {
    let out = |i: usize, fill: i128| {
        let o = &orders[i];
        payout(fill, prices[o.sell as usize], prices[o.buy as usize])
    };
    // Units each asset still needs from partial orders; negative is spare.
    let mut need = vec![0_i128; prices.len()];
    for (i, o) in orders.iter().enumerate() {
        need[o.buy as usize] += out(i, fills[i]);
        need[o.sell as usize] -= fills[i];
    }
    let mut open: Vec<&Marginal> = marginal.iter().filter(|m| is_partial(m)).collect();
    while !open.is_empty() {
        let degree = |a: usize| open.iter().filter(|m| m.sell == a || m.buy == a).count();
        let Some((leaf, at)) = (0..prices.len())
            .find(|&a| degree(a) == 1)
            .and_then(|a| Some((a, open.iter().position(|m| m.sell == a || m.buy == a)?)))
        else {
            return;
        };
        let m = open.swap_remove(at);
        let fill = if m.sell == leaf {
            need[leaf]
        } else {
            // The most that can be sold without buying more than is spare.
            ((1 - need[leaf]) * prices[leaf] - 1) / prices[m.sell]
        };
        let fill = fill.clamp(0, orders[m.order].amount);
        fills[m.order] = fill;
        need[m.sell] -= fill;
        need[m.buy] += out(m.order, fill);
    }
}
