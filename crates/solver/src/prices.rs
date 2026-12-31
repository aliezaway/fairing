//! Approximate equilibrium prices.
//!
//! Work in log prices. An order starts to trade when the batch rate reaches its
//! limit and trades completely once the limit is beaten by the tolerance; in
//! between it is filled proportionally. That makes demand a continuous function
//! of prices, whose zero is found by Newton's method while the "in between"
//! band is narrowed from very wide down to the tolerance.

use fairing_core::{Order, MAX_PRICE, RATE_SCALE, TOLERANCE_BPS};

/// The highest price is placed near the limit, to use all available precision.
const TOP: f64 = 0.95 * MAX_PRICE as f64;

/// What an imbalance is compared with to decide whether it matters.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Measure {
    /// The value of all orders. Converges best on ordinary batches.
    Batch,
    /// What could change hands in the same asset. An order for a huge nominal
    /// value then cannot hide that the other assets are still out of balance.
    Asset,
}

struct Edge {
    sell: usize,
    buy: usize,
    /// Share of the batch this order represents, at the starting prices.
    weight: f64,
    log_rate: f64,
}

/// Log prices at which supply and demand of every asset roughly agree. Each
/// group is solved on its own.
pub fn equilibrium(
    assets: usize,
    orders: &[Order],
    groups: &[u32],
    share: f64,
    measure: Measure,
) -> Vec<f64> {
    let mut log_prices = vec![0.0; assets];
    for id in 0..assets as u32 {
        let members: Vec<usize> = (0..assets).filter(|&a| groups[a] == id).collect();
        if members.len() < 2 {
            continue;
        }
        let index = |asset: u32| members.iter().position(|&m| m == asset as usize);
        let edges: Vec<Edge> = orders
            .iter()
            .filter(|o| o.amount > 0)
            .filter_map(|o| {
                Some(Edge {
                    sell: index(o.sell)?,
                    buy: index(o.buy)?,
                    weight: o.amount as f64,
                    log_rate: (o.min_rate as f64 / RATE_SCALE as f64).ln(),
                })
            })
            .collect();
        let local = clear(members.len(), edges, share, measure);
        for (&asset, price) in members.iter().zip(local) {
            log_prices[asset] = price;
        }
    }
    log_prices
}

/// Rounds log prices to integers. `attempt` varies the rounding. The highest
/// price of every group is placed near the limit, whatever the others are.
pub fn round(log_prices: &[f64], groups: &[u32], attempt: u32) -> Option<Vec<i128>> {
    let top = TOP * (1.0 - f64::from(attempt) * 0.0137);
    let highest = |group: u32| {
        let members = groups.iter().zip(log_prices).filter(|(&g, _)| g == group);
        members.map(|(_, &p)| p).fold(f64::MIN, f64::max)
    };
    log_prices
        .iter()
        .zip(groups)
        .map(|(p, &group)| ((p - highest(group)).exp() * top).round())
        .map(|p| (p >= 1.0 && p <= MAX_PRICE as f64).then_some(p as i128))
        .collect()
}

/// Numbers the groups of assets that can trade with each other: two assets are
/// in one group exactly when value can flow from each to the other through
/// orders. Orders between groups always lead to a higher number.
pub fn groups(assets: usize, orders: &[Order]) -> Vec<u32> {
    let mut reach = vec![vec![false; assets]; assets];
    (0..assets).for_each(|a| reach[a][a] = true);
    for o in orders.iter().filter(|o| o.amount > 0) {
        reach[o.sell as usize][o.buy as usize] = true;
    }
    for via in 0..assets {
        for a in 0..assets {
            for b in 0..assets {
                reach[a][b] |= reach[a][via] && reach[via][b];
            }
        }
    }
    // Whoever is further along is reached from more assets, so sorting by that
    // count puts groups in order. The first member tells equal counts apart.
    let key = |a: usize| {
        let sources = (0..assets).filter(|&b| reach[b][a]).count();
        let first = (0..assets).find(|&b| reach[a][b] && reach[b][a]);
        (sources, first)
    };
    let mut keys: Vec<_> = (0..assets).map(key).collect();
    keys.sort_unstable();
    keys.dedup();
    (0..assets)
        .map(|a| keys.partition_point(|k| *k < key(a)) as u32)
        .collect()
}

/// Newton's method with a shrinking band. The band has corners at which a
/// Newton step may stop helping, so stalled steps alternate with [`sweep`].
fn clear(n: usize, mut edges: Vec<Edge>, share: f64, measure: Measure) -> Vec<f64> {
    let mut x = starting_point(n, &edges);
    let total: f64 = edges.iter().map(|e| e.weight * x[e.sell].exp()).sum();
    edges.iter_mut().for_each(|e| e.weight /= total);

    let target = TOLERANCE_BPS as f64 / 10_000.0 * share;
    let mut band = 0.2_f64;
    loop {
        for _ in 0..STALLS {
            if newton(n, &edges, &mut x, band, measure) {
                break;
            }
            sweep(n, &edges, &mut x, band, measure);
        }
        if band <= target {
            return x;
        }
        band = (band * 0.6).max(target);
    }
}

const STALLS: u32 = 30;
/// Good enough to move on, although Newton keeps going while it still gains.
const CONVERGED: f64 = 1e-10;

/// Improves `x` until it converges (true) or stops making progress (false).
fn newton(n: usize, edges: &[Edge], x: &mut Vec<f64>, band: f64, measure: Measure) -> bool {
    for _ in 0..40 {
        let (excess, jacobian) = demand(n, edges, x, band, measure);
        let error = norm(&excess);
        if error < f64::EPSILON {
            return true;
        }
        let Some(mut step) = solve_linear(jacobian, excess.iter().map(|z| -z).collect()) else {
            return error < CONVERGED;
        };
        let mean = step.iter().sum::<f64>() / n as f64;
        step.iter_mut().for_each(|s| *s -= mean);
        let mut length = (3.0 * band / (norm(&step) + 1e-300)).min(1.0);
        loop {
            let next: Vec<f64> = x.iter().zip(&step).map(|(x, s)| x + length * s).collect();
            if norm(&demand(n, edges, &next, band, measure).0) < error * (1.0 - 1e-3 * length) {
                *x = next;
                break;
            }
            length *= 0.5;
            if length < 1e-4 {
                return error < CONVERGED;
            }
        }
    }
    false
}

/// Balances one asset after the other. Raising the price of an asset never
/// raises its excess demand, so each balance is a bisection, and because
/// assets are substitutes for each other the sweeps approach equilibrium.
fn sweep(n: usize, edges: &[Edge], x: &mut [f64], band: f64, measure: Measure) {
    for asset in 0..n {
        let excess_at = |price: f64, x: &mut [f64]| {
            x[asset] = price;
            excess_of(asset, edges, x, band)
        };
        let old = x[asset];
        // Next to absurd limits, the balance can be far from where Newton stopped.
        let furthest = if measure == Measure::Asset { 60.0 } else { 0.0 };
        let mut reach = 4.0 * band;
        while reach < furthest
            && (excess_at(old - reach, x) < 0.0 || excess_at(old + reach, x) > 0.0)
        {
            reach *= 2.0;
        }
        let (mut low, mut high) = (old - reach, old + reach);
        if excess_at(low, x) < 0.0 || excess_at(high, x) > 0.0 {
            // Balanced nowhere near: leave this asset to the next Newton step.
            x[asset] = old;
            continue;
        }
        while high - low > 1e-13 * (1.0 + high.abs()) {
            let middle = (low + high) / 2.0;
            if excess_at(middle, x) > 0.0 {
                low = middle;
            } else {
                high = middle;
            }
        }
        x[asset] = (low + high) / 2.0;
    }
}

/// Value traded by one order at these prices, and how fast it grows with the rate.
fn trade(e: &Edge, x: &[f64], band: f64) -> (f64, f64) {
    // Limit rate over batch rate: below one means the limit is beaten.
    let gap = (e.log_rate + x[e.buy] - x[e.sell]).exp();
    let filled = ((1.0 - gap) / band).clamp(0.0, 1.0);
    let size = e.weight * x[e.sell].exp();
    let slope = if filled > 0.0 && filled < 1.0 {
        size * gap / band
    } else {
        0.0
    };
    (size * filled, slope)
}

fn excess_of(asset: usize, edges: &[Edge], x: &[f64], band: f64) -> f64 {
    edges
        .iter()
        .map(|e| match (e.buy == asset, e.sell == asset) {
            (true, _) => trade(e, x, band).0,
            (_, true) => -trade(e, x, band).0,
            _ => 0.0,
        })
        .sum()
}

/// Excess demand per asset, as a share of what `measure` says, and its derivative.
fn demand(
    n: usize,
    edges: &[Edge],
    x: &[f64],
    band: f64,
    measure: Measure,
) -> (Vec<f64>, Vec<Vec<f64>>) {
    let mut excess = vec![0.0; n];
    let mut jacobian = vec![vec![0.0; n]; n];
    let (mut sold, mut bought) = (vec![0.0; n], vec![0.0; n]);
    for e in edges {
        let (value, slope) = trade(e, x, band);
        let size = e.weight * x[e.sell].exp();
        sold[e.sell] += size;
        bought[e.buy] += size;
        excess[e.buy] += value;
        excess[e.sell] -= value;
        jacobian[e.buy][e.sell] += value + slope;
        jacobian[e.buy][e.buy] -= slope;
        jacobian[e.sell][e.sell] -= value + slope;
        jacobian[e.sell][e.buy] += slope;
    }
    for i in 0..n {
        if measure == Measure::Asset {
            let scale: f64 = f64::min(sold[i], bought[i]);
            excess[i] /= scale;
            jacobian[i].iter_mut().for_each(|j| *j /= scale);
        }
        // Only price ratios matter, so the derivative is singular without this.
        jacobian[i][i] -= 1e-7;
    }
    (excess, jacobian)
}

/// Prices that agree best with all limits, ignoring amounts.
fn starting_point(n: usize, edges: &[Edge]) -> Vec<f64> {
    let mut a = vec![vec![1.0; n]; n];
    let mut b = vec![0.0; n];
    for e in edges {
        a[e.sell][e.sell] += 1.0;
        a[e.buy][e.buy] += 1.0;
        a[e.sell][e.buy] -= 1.0;
        a[e.buy][e.sell] -= 1.0;
        b[e.sell] += e.log_rate;
        b[e.buy] -= e.log_rate;
    }
    solve_linear(a, b).unwrap_or_else(|| vec![0.0; n])
}

fn norm(v: &[f64]) -> f64 {
    v.iter().fold(0.0, |m, x| x.abs().max(m))
}

/// Gaussian elimination with partial pivoting.
fn solve_linear(mut a: Vec<Vec<f64>>, mut b: Vec<f64>) -> Option<Vec<f64>> {
    let n = b.len();
    for col in 0..n {
        let pivot = (col..n).max_by(|&i, &j| a[i][col].abs().total_cmp(&a[j][col].abs()))?;
        if a[pivot][col].abs() < 1e-300 {
            return None;
        }
        a.swap(col, pivot);
        b.swap(col, pivot);
        for row in col + 1..n {
            let factor = a[row][col] / a[col][col];
            if factor != 0.0 {
                let (above, below) = a.split_at_mut(row);
                for (x, p) in below[0][col..].iter_mut().zip(&above[col][col..]) {
                    *x -= factor * p;
                }
                b[row] -= factor * b[col];
            }
        }
    }
    for row in (0..n).rev() {
        let known: f64 = (row + 1..n).map(|c| a[row][c] * b[c]).sum();
        b[row] = (b[row] - known) / a[row][row];
    }
    b.iter().all(|x| x.is_finite()).then_some(b)
}
