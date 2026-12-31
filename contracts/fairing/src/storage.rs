use crate::types::{Batch, Config, Settlement};
use soroban_sdk::{contracttype, Env, IntoVal, TryFromVal, Val};

/// Every write makes sure that an entry lives for at least another 15 days, by
/// extending its life to 30 if fewer are left. An entry that expires is
/// archived, not deleted: anyone can restore it later.
pub const KEEP_LEDGERS: u32 = 30 * 17_280;
const RENEW_BELOW: u32 = 15 * 17_280;

#[contracttype]
enum Key {
    Config,
    Latest,
    Batch(u32),
    Settlement(u32),
    Paid(u32),
}

fn write(env: &Env, key: &Key, value: &impl IntoVal<Env, Val>) {
    let store = env.storage().persistent();
    store.set(key, value);
    store.extend_ttl(key, RENEW_BELOW, KEEP_LEDGERS);
}

fn read<T: TryFromVal<Env, Val>>(env: &Env, key: &Key) -> Option<T> {
    env.storage().persistent().get(key)
}

pub fn set_config(env: &Env, config: &Config) {
    env.storage().instance().set(&Key::Config, config);
}

pub fn config(env: &Env) -> Config {
    // Written by the constructor, so it exists for the contract's whole life.
    env.storage().instance().get(&Key::Config).unwrap()
}

pub fn set_latest(env: &Env, id: u32) {
    let store = env.storage().instance();
    store.set(&Key::Latest, &id);
    store.extend_ttl(RENEW_BELOW, KEEP_LEDGERS);
}

pub fn latest(env: &Env) -> Option<(u32, Batch)> {
    let id: u32 = env.storage().instance().get(&Key::Latest)?;
    Some((id, batch(env, id)?))
}

pub fn set_batch(env: &Env, id: u32, batch: &Batch) {
    write(env, &Key::Batch(id), batch);
}

pub fn batch(env: &Env, id: u32) -> Option<Batch> {
    read(env, &Key::Batch(id))
}

pub fn set_settlement(env: &Env, id: u32, settlement: &Settlement) {
    write(env, &Key::Settlement(id), settlement);
}

pub fn settlement(env: &Env, id: u32) -> Option<Settlement> {
    read(env, &Key::Settlement(id))
}

/// Two sets of bits with one bit per order: who has received what they bought,
/// and who has received what they did not sell.
pub type Paid = (u128, u128);

pub fn set_paid(env: &Env, id: u32, paid: Paid) {
    write(env, &Key::Paid(id), &paid);
}

pub fn paid(env: &Env, id: u32) -> Paid {
    read(env, &Key::Paid(id)).unwrap_or_default()
}
