//! Random markets. The checker from `fairing-core` is the judge.

use fairing_core::{check, payout, Order, Violation, MAX_AMOUNT, MAX_ASSETS, RATE_SCALE};
use fairing_solver::{solve, Solution};

/// Small deterministic generator, so failures can be replayed from the seed.
struct Rng(u64);

impl Rng {
    fn unit(&mut self) -> f64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 11) as f64 / (1_u64 << 53) as f64
    }
    fn below(&mut self, n: usize) -> usize {
        (self.unit() * n as f64) as usize
    }
    fn normal(&mut self) -> f64 {
        (-2.0 * (1.0 - self.unit()).ln()).sqrt() * (std::f64::consts::TAU * self.unit()).cos()
    }
}

/// A market with hidden true prices and traders who disagree by about 1%.
fn market(rng: &mut Rng, assets: usize, count: usize, unit: f64) -> Vec<Order> {
    market_with(rng, assets, &[(count, unit)])
}

/// The same with several groups of orders, each of its own usual size.
fn market_with(rng: &mut Rng, assets: usize, sizes: &[(usize, f64)]) -> Vec<Order> {
    let truth: Vec<f64> = (0..assets)
        .map(|_| (rng.unit() * 6.0 - 3.0).exp())
        .collect();
    sizes
        .iter()
        .flat_map(|&(count, unit)| std::iter::repeat_n(unit, count))
        .map(|unit| {
            let sell = rng.below(assets);
            let buy = (sell + 1 + rng.below(assets - 1)) % assets;
            let amount = (rng.normal() * 0.9 + 2.5).exp() * unit / truth[sell];
            let rate = truth[sell] / truth[buy] * (rng.normal() * 0.01 - 0.005).exp();
            Order {
                sell: sell as u32,
                buy: buy as u32,
                amount: (amount as i128).max(1),
                min_rate: ((rate * RATE_SCALE as f64) as i128).max(1),
            }
        })
        .collect()
}

struct Tally {
    solved: u32,
    total: u32,
    traded: u32,
}

fn run(
    seed: u64,
    rounds: u32,
    assets: std::ops::RangeInclusive<usize>,
    orders: std::ops::RangeInclusive<usize>,
    unit: f64,
) -> Tally {
    let mut rng = Rng(seed);
    let mut tally = Tally {
        solved: 0,
        total: 0,
        traded: 0,
    };
    for _ in 0..rounds {
        let n = assets.start() + rng.below(assets.end() - assets.start() + 1);
        let m = orders.start() + rng.below(orders.end() - orders.start() + 1);
        let book = market(&mut rng, n, m, unit);
        tally.total += 1;
        let Some(solution) = solve(n, &book) else {
            continue;
        };
        tally.solved += 1;
        assert!(check(&book, &solution.prices, &solution.groups, &solution.fills).is_ok());
        if solution.fills.iter().any(|&f| f > 0) {
            tally.traded += 1;
            attack(&mut rng, &book, &solution);
        }
    }
    tally
}

/// Every way of cheating we could think of must be rejected.
fn attack(rng: &mut Rng, book: &[Order], honest: &Solution) {
    let Solution {
        prices,
        groups,
        fills,
    } = honest;
    let same_group = |o: &Order| groups[o.sell as usize] == groups[o.buy as usize];
    let price = |asset: u32| prices[asset as usize];
    // Orders that beat their limit by more than the tolerance are owed a fill.
    let due: Vec<usize> = (0..book.len())
        .filter(|&i| same_group(&book[i]))
        .filter(|&i| book[i].must_fill(price(book[i].sell), price(book[i].buy)))
        .collect();
    if !due.is_empty() {
        // Nobody trades.
        assert_eq!(
            check(book, prices, groups, &vec![0; book.len()]),
            Err(Violation::OrderSkipped)
        );
        // Only one of them is left short, by a single unit.
        let mut skipped = fills.clone();
        skipped[due[rng.below(due.len())]] -= 1;
        assert_eq!(
            check(book, prices, groups, &skipped),
            Err(Violation::OrderSkipped)
        );
    }
    // One order receives more than it asked for.
    let mut greedy = fills.clone();
    let i = rng.below(book.len());
    greedy[i] = book[i].amount + 1;
    assert_eq!(
        check(book, prices, groups, &greedy),
        Err(Violation::BadFill)
    );
    // An order below its limit is dragged in.
    if let Some(i) = (0..book.len())
        .filter(|i| same_group(&book[*i]) && !due.contains(i))
        .find(|&i| !book[i].may_fill(price(book[i].sell), price(book[i].buy)))
    {
        let mut dragged = fills.clone();
        dragged[i] = 1;
        assert_eq!(
            check(book, prices, groups, &dragged),
            Err(Violation::WorseThanLimit)
        );
    }
}

fn expect(tally: Tally, min_share: f64) {
    let share = f64::from(tally.solved) / f64::from(tally.total);
    println!(
        "solved {}/{} ({:.2}%), {} with trades",
        tally.solved,
        tally.total,
        share * 100.0,
        tally.traded
    );
    assert!(share >= min_share, "solved only {share}");
}

#[test]
fn small_books() {
    expect(run(1, 20_000, 2..=5, 2..=12, 1e7), 1.0);
}

#[test]
fn medium_books() {
    expect(run(2, 4_000, 3..=6, 20..=60, 1e7), 1.0);
}

#[test]
fn full_books() {
    expect(run(3, 1_000, 4..=MAX_ASSETS, 80..=100, 1e7), 1.0);
}

#[test]
fn tiny_amounts_where_rounding_hurts_most() {
    expect(run(4, 10_000, 2..=4, 2..=20, 1.0), 0.99);
}

/// Whether some circle of orders gains clearly more than the tolerance.
fn a_circle_gains(assets: usize, book: &[Order]) -> bool {
    let mut cost = vec![vec![f64::INFINITY; assets]; assets];
    for o in book {
        let limit = (o.min_rate as f64 / RATE_SCALE as f64).ln() + 0.002;
        let best = &mut cost[o.sell as usize][o.buy as usize];
        *best = best.min(limit);
    }
    for via in 0..assets {
        for a in 0..assets {
            for b in 0..assets {
                cost[a][b] = cost[a][b].min(cost[a][via] + cost[via][b]);
            }
        }
    }
    (0..assets).any(|a| cost[a][a] < 0.0)
}

/// Someone who wants to block a batch proposes that nobody trades and is free
/// to choose any prices and groups as the excuse.
#[test]
fn no_prices_excuse_doing_nothing() {
    let mut rng = Rng(7);
    let mut tried = 0;
    for round in 0..3_000 {
        let n = 2 + rng.below(5);
        let count = 6 + rng.below(40);
        let book = market(&mut rng, n, count, 1e7);
        if !a_circle_gains(n, &book) {
            continue;
        }
        let nothing = vec![0; book.len()];
        for attempt in 0..200 {
            // From nearly equal prices to prices seventeen digits apart.
            let spread = rng.unit() * 17.0;
            let prices: Vec<i128> = (0..n)
                .map(|_| 10_f64.powf(rng.unit() * spread) as i128)
                .collect();
            let sorts = 1 + attempt % 3;
            let groups: Vec<u32> = (0..n).map(|_| rng.below(sorts) as u32).collect();
            let accepted = check(&book, &prices, &groups, &nothing);
            assert!(accepted.is_err(), "round {round}: {prices:?} {groups:?}");
            tried += 1;
        }
    }
    assert!(tried > 100_000, "only {tried} attempts");
}

/// Someone trades with themselves at absurd rates, in currencies that nobody
/// else touches in this batch. Every link of the chain drives prices further
/// apart, by up to `highest`. Returns how many batches the solver then fails on.
fn blocked_by_a_chain(batches: u32, ordinary: usize, chain: usize, highest: i128) -> u32 {
    let mut rng = Rng(9);
    let mut blocked = 0;
    for _ in 0..batches {
        let mut book = market(&mut rng, ordinary, 36, 1e7);
        let mut last = 0;
        for asset in ordinary..ordinary + chain {
            let absurd = |sell: usize, buy: usize, min_rate: i128| Order {
                sell: sell as u32,
                buy: buy as u32,
                amount: 10_000_000,
                min_rate,
            };
            book.push(absurd(last, asset, 1));
            book.push(absurd(asset, last, highest * RATE_SCALE));
            last = asset;
        }
        blocked += u32::from(solve(ordinary + chain, &book).is_none());
    }
    println!(
        "{ordinary} currencies, chain of {chain}, up to {highest}: {blocked} of {batches} blocked"
    );
    blocked
}

/// The contract refuses limits that are more than 100 times off.
#[test]
fn limits_the_contract_allows_cannot_block_a_batch() {
    for (ordinary, chain) in [(3, 1), (3, 2), (3, 3), (3, 5), (2, 6)] {
        assert_eq!(blocked_by_a_chain(100, ordinary, chain, 100), 0);
    }
}

/// Why the contract refuses them. See docs/design.md.
#[test]
fn limits_a_million_times_off_could() {
    assert!(blocked_by_a_chain(10, 3, 5, 1_000_000) > 5);
}

/// Buyers who take any rate for something nobody sells. Before assets were
/// sorted into groups, one of them could make a batch unsolvable.
#[test]
fn hopeless_orders_do_not_disturb_the_rest() {
    let mut rng = Rng(5);
    for _ in 0..2_000 {
        let n = 2 + rng.below(4);
        let mut book = market(&mut rng, n, 30, 1e7);
        let alone = solve(n, &book).expect("solvable without them");
        let mut last = rng.below(n);
        for asset in n..n + 1 + rng.below(3) {
            let amount = 1 + rng.below(1_000_000_000_000) as i128;
            let hopeless = |sell: usize| Order {
                sell: sell as u32,
                buy: asset as u32,
                amount,
                min_rate: 1,
            };
            book.push(hopeless(last));
            last = asset;
        }
        let together = solve(MAX_ASSETS, &book).expect("solvable with them");
        assert_eq!(together.prices[..n], alone.prices);
        assert_eq!(together.fills[..30], alone.fills);
        assert!(together.fills[30..].iter().all(|&f| f == 0));
    }
}

fn order(sell: u32, buy: u32, amount: i128, percent: i128) -> Order {
    Order {
        sell,
        buy,
        amount,
        min_rate: RATE_SCALE * percent / 100,
    }
}

/// The first order would receive more than an account can hold.
#[test]
fn a_payout_that_no_account_could_hold_is_not_proposed() {
    let amount = 5_000_000_000_000_000_000;
    let book = [
        order(0, 1, amount, 190),
        order(1, 0, amount, 49),
        order(1, 0, amount, 49),
    ];
    if let Some(s) = solve(2, &book) {
        let received = payout(s.fills[0], s.prices[0], s.prices[1]);
        assert!(received <= MAX_AMOUNT);
    }
}

#[test]
fn a_cancelled_order_must_name_real_assets() {
    assert_eq!(solve(2, &[order(0, 2, 0, 100)]), None);
}

/// Someone adds orders of a few smallest units to an ordinary batch. If limits
/// had to hold after rounding, the solver would fail on about one batch in sixty.
#[test]
fn tiny_orders_do_not_block_an_ordinary_batch() {
    let mut rng = Rng(6);
    for round in 0..2_000 {
        let n = 2 + rng.below(4);
        let sizes = [(20, 1e7), (3, 1.0), (3, 10.0), (3, 100.0), (3, 1e3)];
        let book = market_with(&mut rng, n, &sizes);
        assert!(solve(n, &book).is_some(), "round {round}");
    }
}
