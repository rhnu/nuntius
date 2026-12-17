use chacha20poly1305::KeyInit;
use secrecy::ExposeSecret;

use super::*;

#[test]
fn token_authentication_binds_the_job_and_expiry() {
    let cipher = XChaCha20Poly1305::new(&[42; 32].into());
    let credential = Credential {
        token: "<test-token>",
        expires_at: 900,
    };
    let mut data = credential
        .seal(&cipher, "p:1", &[12; 24].into())
        .expect("encrypt sample token");
    let decoded = decrypt(&cipher, "p:1", 900, &data).expect("matching job and expiry");
    assert_eq!(decoded.expose_secret(), credential.token);
    for (id, expiry) in [("p:2", 900), ("d:1", 900), ("p:1", 901)] {
        assert!(decrypt(&cipher, id, expiry, &data).is_err());
    }
    data[0] ^= 1;
    assert!(decrypt(&cipher, "p:1", 900, &data).is_err());
    assert!(decrypt(&cipher, "p:1", 900, &[]).is_err());
}
