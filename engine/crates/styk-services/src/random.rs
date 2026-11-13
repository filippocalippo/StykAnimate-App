//! Ordered external draws. Call on a worker; the caller binds the request to its document identity.
use crate::Cancel;
use std::{future::Future, pin::Pin};

/// Per clip: sixteen effect identities, sixteen possible generator draws and two constructor identities.
/// The document admits at most 4096 clips; service bounds include the complete valid recipe.
pub const MAX_DRAWS: usize = 4096 * 34;
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Uuid,
    Random,
    Seed,
}
#[derive(Clone, Debug, PartialEq)]
pub enum Draw {
    Uuid(String),
    Random(f64),
    Seed(u32),
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    Cancelled,
    Unavailable,
    Limit,
    Exhausted,
    Invalid,
}
pub type RandomFuture<'a> = Pin<Box<dyn Future<Output = Result<Vec<Draw>, Error>> + Send + 'a>>;

pub trait RandomSource: Send + Sync {
    /// All requested draws, in order, or one failure. Never substitute a clock or repeat a draw on failure.
    fn draw<'a>(&'a self, kinds: &'a [Kind], cancel: &'a Cancel) -> RandomFuture<'a>;
}

impl Draw {
    pub fn valid_for(&self, kind: Kind) -> bool {
        match (self, kind) {
            (Self::Uuid(id), Kind::Uuid) => {
                let bytes = id.as_bytes();
                bytes.len() == 36
                    && bytes[14] == b'4'
                    && matches!(bytes[19], b'8' | b'9' | b'a' | b'b')
                    && bytes.iter().enumerate().all(|(i, b)| {
                        if [8, 13, 18, 23].contains(&i) {
                            *b == b'-'
                        } else {
                            b.is_ascii_digit() || (b'a'..=b'f').contains(b)
                        }
                    })
            }
            (Self::Random(n), Kind::Random) => n.is_finite() && (0.0..1.0).contains(n),
            (Self::Seed(_), Kind::Seed) => true,
            _ => false,
        }
    }
}

pub fn validate(kinds: &[Kind], draws: &[Draw]) -> Result<(), Error> {
    if kinds.len() > MAX_DRAWS {
        return Err(Error::Limit);
    }
    if kinds.len() != draws.len()
        || kinds
            .iter()
            .zip(draws)
            .any(|(kind, draw)| !draw.valid_for(*kind))
    {
        return Err(Error::Invalid);
    }
    Ok(())
}

#[cfg(any(test, feature = "test-fakes"))]
pub mod fake {
    use super::*;
    use std::{collections::VecDeque, sync::Mutex};
    #[derive(Default)]
    pub struct Scripted {
        draws: Mutex<VecDeque<Result<Draw, Error>>>,
    }
    impl Scripted {
        pub fn new(draws: impl IntoIterator<Item = Draw>) -> Self {
            Self {
                draws: Mutex::new(draws.into_iter().map(Ok).collect()),
            }
        }
        pub fn push(&self, draw: Result<Draw, Error>) {
            self.draws
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .push_back(draw);
        }
        pub fn remaining(&self) -> usize {
            self.draws.lock().unwrap_or_else(|e| e.into_inner()).len()
        }
    }
    impl RandomSource for Scripted {
        fn draw<'a>(&'a self, kinds: &'a [Kind], cancel: &'a Cancel) -> RandomFuture<'a> {
            Box::pin(async move {
                if cancel.is_cancelled() {
                    return Err(Error::Cancelled);
                }
                if kinds.len() > MAX_DRAWS {
                    return Err(Error::Limit);
                }
                let mut source = self.draws.lock().unwrap_or_else(|e| e.into_inner());
                let draws = kinds
                    .iter()
                    .map(|_| source.pop_front().unwrap_or(Err(Error::Exhausted)))
                    .collect::<Result<Vec<_>, _>>()?;
                validate(kinds, &draws)?;
                Ok(draws)
            })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::worker::run_future;
    #[test]
    fn scripted_draws_keep_order_and_refuse_failure_without_replacement() {
        let id = "12345678-1234-4567-89ab-123456789abc";
        let fake = fake::Scripted::new([Draw::Uuid(id.into()), Draw::Random(0.25)]);
        let cancel = Cancel::new();
        assert_eq!(
            run_future(fake.draw(&[Kind::Uuid, Kind::Random], &cancel)),
            Ok(vec![Draw::Uuid(id.into()), Draw::Random(0.25)])
        );
        assert_eq!(
            run_future(fake.draw(&[Kind::Uuid], &cancel)),
            Err(Error::Exhausted)
        );
        fake.push(Ok(Draw::Random(1.0)));
        assert_eq!(
            run_future(fake.draw(&[Kind::Random], &cancel)),
            Err(Error::Invalid)
        );
        fake.push(Ok(Draw::Seed(1)));
        cancel.cancel();
        assert_eq!(
            run_future(fake.draw(&[Kind::Seed], &cancel)),
            Err(Error::Cancelled)
        );
        assert_eq!(fake.remaining(), 1);
    }
}
