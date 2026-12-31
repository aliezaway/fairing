use fairing_core::Violation;
use soroban_sdk::contracterror;

#[contracterror]
#[derive(Copy, Clone, Debug, Eq, PartialEq, PartialOrd, Ord)]
#[repr(u32)]
pub enum Error {
    // The ways a proposal can break the rules.
    BadPrice = 1,
    BadFill = 2,
    WorseThanLimit = 3,
    OrderSkipped = 4,
    NotFunded = 5,
    BadGroups = 6,

    // Requests that make no sense or come at the wrong time.
    BadConfig = 10,
    BadOrder = 11,
    BadShape = 12,
    UnknownBatch = 13,
    UnknownOrder = 14,
    BatchOpen = 15,
    BatchClosed = 16,
    BatchExpired = 17,
    AlreadySettled = 18,
    NotSettled = 19,
    AlreadyClaimed = 20,
    /// The token took a fee or otherwise delivered a different amount.
    BadToken = 21,
}

impl From<Violation> for Error {
    fn from(violation: Violation) -> Self {
        match violation {
            Violation::BadPrice => Error::BadPrice,
            Violation::BadFill => Error::BadFill,
            Violation::WorseThanLimit => Error::WorseThanLimit,
            Violation::OrderSkipped => Error::OrderSkipped,
            Violation::NotFunded => Error::NotFunded,
            Violation::BadGroups => Error::BadGroups,
        }
    }
}
