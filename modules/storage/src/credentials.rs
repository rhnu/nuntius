use chacha20poly1305::{
    XChaCha20Poly1305, XNonce,
    aead::{Aead, Generate, Payload},
};
use nuntius_core::BotError;
use secrecy::SecretString;

/// Plaintext is borrowed only while scheduling the deletion.
#[derive(Clone, Copy)]
pub struct Credential<'a> {
    pub token: &'a str,
    pub expires_at: i64,
}

/// An invalid credential belongs to its own task and must not block other deletions.
pub struct SavedToken {
    pub expires_at: i64,
    pub token: Result<SecretString, BotError>,
}

impl Credential<'_> {
    pub(crate) fn encrypt(self, cipher: &XChaCha20Poly1305, id: &str) -> Result<Vec<u8>, BotError> {
        let nonce = XNonce::try_generate()
            .map_err(|error| BotError::Encryption.context("generate deletion nonce", error))?;
        self.seal(cipher, id, &nonce)
    }

    fn seal(
        self,
        cipher: &XChaCha20Poly1305,
        id: &str,
        nonce: &XNonce,
    ) -> Result<Vec<u8>, BotError> {
        let encrypted = cipher
            .encrypt(
                nonce,
                Payload {
                    msg: self.token.as_bytes(),
                    aad: &binding(id, self.expires_at),
                },
            )
            .map_err(|error| BotError::Encryption.context("encrypt deletion credential", error))?;
        Ok([nonce.as_slice(), &encrypted].concat())
    }
}

pub(crate) fn decrypt(
    cipher: &XChaCha20Poly1305,
    id: &str,
    expires_at: i64,
    envelope: &[u8],
) -> Result<SecretString, BotError> {
    let (nonce, ciphertext) = envelope
        .split_first_chunk::<24>()
        .ok_or(BotError::Encryption)?;
    let plaintext = cipher
        .decrypt(
            nonce.into(),
            Payload {
                msg: ciphertext,
                aad: &binding(id, expires_at),
            },
        )
        .map_err(|error| BotError::Encryption.context("authenticate deletion credential", error))?;
    // FromUtf8Error owns the original bytes. Retain only the UTF-8 failure details.
    String::from_utf8(plaintext)
        .map(SecretString::from)
        .map_err(|error| {
            BotError::Encryption.context("decode deletion credential", error.utf8_error())
        })
}

/// IDs include the task purpose, so private and public tokens cannot be interchanged.
fn binding(id: &str, expires_at: i64) -> Vec<u8> {
    format!("nuntius/{id}/{expires_at}").into_bytes()
}

#[cfg(test)]
mod tests;
