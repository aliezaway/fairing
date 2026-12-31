//! Measures the compiled contract against the network's per-transaction limits.
//!
//! Needs the Wasm file, so it is not part of the default run:
//! `npm run build:contract && cargo test -p fairing --test resources -- --ignored --nocapture`

use fairing::{Asset, FairingClient, MAX_ORDERS};
use fairing_core::RATE_SCALE;
use soroban_sdk::testutils::{Address as _, Ledger};
use soroban_sdk::{token::StellarAssetClient, Address, Env, Vec};

// Mainnet, protocol 30: https://developers.stellar.org/docs/networks/resource-limits-fees
const CPU: i64 = 400_000_000;
const MEMORY: i64 = 41_943_040;
const WRITE_ENTRIES: u32 = 200;
const WRITE_BYTES: u32 = 132_096;
const EVENTS: u32 = 16_384;

fn report(env: &Env, name: &str) {
    let r = env.cost_estimate().resources();
    let share = |used: i64, limit: i64| used as f64 / limit as f64 * 100.0;
    println!(
        "{name:<34} cpu {:>5.1}%  memory {:>5.1}%  entries {:>5.1}%  bytes {:>5.1}%  events {:>5.1}%",
        share(r.instructions, CPU),
        share(r.mem_bytes, MEMORY),
        share(r.write_entries.into(), WRITE_ENTRIES.into()),
        share(r.write_bytes.into(), WRITE_BYTES.into()),
        share(r.contract_events_size_bytes.into(), EVENTS.into()),
    );
}

#[test]
#[ignore = "needs the compiled contract"]
fn a_full_batch_fits() {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../app/public/fairing.wasm");
    let wasm = std::fs::read(path).expect("run `npm run build:contract` first");
    let env = Env::default();
    env.mock_all_auths();
    let admin = Address::generate(&env);
    let assets: std::vec::Vec<Address> = (0..8)
        .map(|_| {
            env.register_stellar_asset_contract_v2(admin.clone())
                .address()
        })
        .collect();
    let listed = assets.iter().cloned().map(|token| Asset {
        token,
        min_amount: 10_000_000,
    });
    let args = (Vec::from_iter(&env, listed), 10_u32, 20_u32);
    let fairing = FairingClient::new(&env, &env.register(wasm.as_slice(), args));

    for i in 0..MAX_ORDERS {
        let (sell, buy) = (i % 8, (i + 1 + i / 8 % 7) % 8);
        let amount = 1_000_000_000 + i128::from(i) * 7_654_321;
        let owner = Address::generate(&env);
        StellarAssetClient::new(&env, &assets[sell as usize]).mint(&owner, &amount);
        fairing.place(&owner, &sell, &buy, &amount, &(RATE_SCALE * 98 / 100));
        if i == 0 || i + 1 == MAX_ORDERS {
            report(&env, &format!("place, order {}", i + 1));
        }
    }
    env.ledger().with_mut(|l| l.sequence_number += 1);

    let orders: std::vec::Vec<_> = fairing
        .batch(&0)
        .unwrap()
        .orders
        .iter()
        .map(|o| fairing_core::Order {
            sell: o.sell,
            buy: o.buy,
            amount: o.amount,
            min_rate: o.min_rate,
        })
        .collect();
    let solution = fairing_solver::solve(8, &orders).unwrap();
    let list = |v: &[i128]| Vec::from_slice(&env, v);
    fairing.settle(
        &0,
        &list(&solution.prices),
        &Vec::from_slice(&env, &solution.groups),
        &list(&solution.fills),
    );
    report(&env, &format!("settle, {MAX_ORDERS} orders"));

    let mut first = 0;
    for count in [1_u32, 10, 20, 30] {
        // The test host's own bookkeeping counts against a separate debug
        // budget that is far smaller than the network's. Lift that one only;
        // the reported numbers are the metered cost of the call.
        env.cost_estimate().budget().reset_unlimited();
        fairing.claim(&0, &Vec::from_iter(&env, first..first + count));
        report(&env, &format!("claim, {count} orders"));
        first += count;
    }
}
