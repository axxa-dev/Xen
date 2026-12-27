//! The key of an application.
use crate::Key;
use snow::Builder;

/// The handshake of two that know each other's keys.
pub(crate) const PAIRED: &str = "Noise_IK_25519_ChaChaPoly_BLAKE2s";

/// The half that nobody else has.
#[derive(Clone)]
pub(crate) struct Secret(pub [u8; 32]);

impl Secret {
    /// A new one, with the half others know the application by. `None` if the system gives no random numbers.
    pub fn new() -> Option<(Self, Key)> {
        let made = Builder::new(PAIRED.parse().ok()?).generate_keypair().ok()?;
        Some((
            Self(made.private.try_into().ok()?),
            Key(made.public.try_into().ok()?),
        ))
    }
}
