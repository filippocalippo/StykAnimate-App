//! OS-backed randomness (ring's `SystemRandom`: the operating system's generator on every target). This service is polled on the caller's bounded worker lane.
use ring::rand::{SecureRandom, SystemRandom};
use styk_services::{
    Cancel,
    random::{Draw, Error, Kind, MAX_DRAWS, RandomFuture, RandomSource},
};

#[derive(Default)]
pub struct PlatformRandom;
impl RandomSource for PlatformRandom {
    fn draw<'a>(&'a self, kinds: &'a [Kind], cancel: &'a Cancel) -> RandomFuture<'a> {
        Box::pin(async move {
            if kinds.len() > MAX_DRAWS {
                return Err(Error::Limit);
            }
            let source = SystemRandom::new();
            let mut result = Vec::with_capacity(kinds.len());
            for kind in kinds {
                if cancel.is_cancelled() {
                    return Err(Error::Cancelled);
                }
                let mut bytes = [0u8; 16];
                source.fill(&mut bytes).map_err(|_| Error::Unavailable)?;
                result.push(match kind {
                    Kind::Uuid => {
                        bytes[6] = (bytes[6] & 15) | 64;
                        bytes[8] = (bytes[8] & 63) | 128;
                        let mut id = String::with_capacity(36);
                        const HEX: &[u8; 16] = b"0123456789abcdef";
                        for (i, byte) in bytes.into_iter().enumerate() {
                            if [4, 6, 8, 10].contains(&i) {
                                id.push('-');
                            }
                            id.push(HEX[(byte >> 4) as usize] as char);
                            id.push(HEX[(byte & 15) as usize] as char);
                        }
                        Draw::Uuid(id)
                    }
                    Kind::Random => {
                        let mut word = [0u8; 8];
                        word.copy_from_slice(&bytes[..8]);
                        Draw::Random(
                            (u64::from_le_bytes(word) >> 11) as f64 / 9_007_199_254_740_992.0,
                        )
                    }
                    Kind::Seed => {
                        let mut word = [0u8; 4];
                        word.copy_from_slice(&bytes[..4]);
                        Draw::Seed(u32::from_le_bytes(word))
                    }
                });
            }
            if cancel.is_cancelled() {
                return Err(Error::Cancelled);
            }
            Ok(result)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use styk_services::worker::run_future;

    #[test]
    fn platform_randomness_obeys_the_ordered_service_contract() {
        let kinds = [Kind::Uuid, Kind::Random, Kind::Seed];
        let draws = run_future(PlatformRandom.draw(&kinds, &Cancel::new())).unwrap();
        styk_services::random::validate(&kinds, &draws).unwrap();
        let cancelled = Cancel::new();
        cancelled.cancel();
        assert_eq!(
            run_future(PlatformRandom.draw(&kinds, &cancelled)),
            Err(Error::Cancelled)
        );
        assert_eq!(
            run_future(PlatformRandom.draw(&vec![Kind::Uuid; MAX_DRAWS + 1], &Cancel::new())),
            Err(Error::Limit)
        );
    }
}
