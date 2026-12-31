//! The solver for JavaScript, without a binding generator.
//!
//! Everything crosses the boundary as little-endian `i64`, which holds every
//! value the rules allow.
//!
//! Input:  `[assets, (sell, buy, amount, min_rate) * orders]`
//! Output: `[1, price * assets, group * assets, fill * orders]`, or `[0]` if there is no solution.

use fairing_core::Order;

/// Reserves an input buffer of `len` integers.
#[no_mangle]
pub extern "C" fn reserve(len: usize) -> *mut i64 {
    Box::into_raw(vec![0_i64; len].into_boxed_slice()).cast()
}

/// Solves a batch and frees the input. The first word of the result is the
/// number of integers that follow; release it with [`release`].
///
/// # Safety
/// `input` must come from [`reserve`] with the same `len`.
#[no_mangle]
pub unsafe extern "C" fn solve(input: *mut i64, len: usize) -> *mut i64 {
    let input = Box::from_raw(std::ptr::slice_from_raw_parts_mut(input, len));
    let result = run(&input).unwrap_or_else(|| vec![0]);
    let mut framed = vec![result.len() as i64];
    framed.extend(result);
    Box::into_raw(framed.into_boxed_slice()).cast()
}

/// Frees a buffer returned by [`solve`].
///
/// # Safety
/// `output` must come from [`solve`] and must not be used again.
#[no_mangle]
pub unsafe extern "C" fn release(output: *mut i64) {
    let len = *output as usize + 1;
    drop(Box::from_raw(std::ptr::slice_from_raw_parts_mut(
        output, len,
    )));
}

fn run(input: &[i64]) -> Option<Vec<i64>> {
    let (&assets, rest) = input.split_first()?;
    let orders = rest
        .chunks(4)
        .map(|c| match *c {
            [sell, buy, amount, min_rate] => Some(Order {
                sell: sell.try_into().ok()?,
                buy: buy.try_into().ok()?,
                amount: amount.into(),
                min_rate: min_rate.into(),
            }),
            _ => None,
        })
        .collect::<Option<Vec<_>>>()?;
    let solution = fairing_solver::solve(assets.try_into().ok()?, &orders)?;
    [1].into_iter()
        .chain(solution.prices)
        .chain(solution.groups.into_iter().map(i128::from))
        .chain(solution.fills)
        .map(|v| v.try_into().ok())
        .collect()
}
