//! The phone link's security, so nobody on the same Wi-Fi can take over
//! the PC even if they capture every packet:
//!
//! - Pairing: the QR code carries a 256-bit secret in the URL's `#`
//!   fragment, which browsers never send over the network. The visible
//!   path holds only a public id.
//! - Every request is signed: HMAC-SHA256 of the method, path, a time and
//!   a random nonce. Unsigned, stale (over 60 s) or replayed requests are
//!   refused, so a captured request can be neither reused nor forged.
//! - What the PC sends back (notifications, clipboard, media, file names)
//!   is encrypted with ChaCha20 under a key derived from the secret.
//!
//! Files sent through the Shelf are signed but not encrypted: encrypting
//! large files in a phone's JavaScript would cost its battery.

use std::collections::{HashSet, VecDeque};
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

use chacha20::ChaCha20;
use chacha20::cipher::{KeyIvInit, StreamCipher};
use hmac::{Hmac, Mac};
use sha2::Sha256;

type HmacSha256 = Hmac<Sha256>;

/// How far a request's clock may be from the PC's.
const WINDOW_MS: u64 = 60_000;

/// The pairing: a public id (in the URL path) and the secret (fragment).
#[derive(Clone)]
pub struct Pair {
    pub id: String,
    pub key: [u8; 32],
}

impl Pair {
    pub fn new() -> Result<Self, String> {
        let mut id = [0u8; 12];
        let mut key = [0u8; 32];
        getrandom::fill(&mut id).map_err(|e| e.to_string())?;
        getrandom::fill(&mut key).map_err(|e| e.to_string())?;
        Ok(Self { id: hex(&id), key })
    }

    /// `id:keyhex`, as kept on disk.
    pub fn to_line(&self) -> String {
        format!("{}:{}", self.id, hex(&self.key))
    }

    pub fn from_line(line: &str) -> Option<Self> {
        let (id, key) = line.trim().split_once(':')?;
        let bytes = unhex(key)?;
        if id.len() != 24 || !id.bytes().all(|b| b.is_ascii_hexdigit()) {
            return None;
        }
        Some(Self { id: id.to_owned(), key: bytes.try_into().ok()? })
    }

    pub fn key_hex(&self) -> String {
        hex(&self.key)
    }

    fn mac(&self, message: &[u8]) -> [u8; 32] {
        let mut mac = HmacSha256::new_from_slice(&self.key).expect("any key length");
        mac.update(message);
        mac.finalize().into_bytes().into()
    }

    /// The signature of a request, hex.
    pub fn sign(&self, method: &str, target: &str, time: u64, nonce: &str) -> String {
        hex(&self.mac(format!("{method}\n{target}\n{time}\n{nonce}").as_bytes()))
    }

    /// Encrypts then authenticates: base64 of nonce (12), ciphertext, and
    /// a tag (32) = HMAC(mac key, nonce || ciphertext). A changed byte is
    /// refused, never decrypted.
    pub fn seal(&self, plain: &[u8]) -> String {
        let key = self.mac(b"ultimate-notch-encrypt");
        let mut nonce = [0u8; 12];
        let _ = getrandom::fill(&mut nonce);
        let mut data = plain.to_vec();
        ChaCha20::new(&key.into(), &nonce.into()).apply_keystream(&mut data);
        let mut out = nonce.to_vec();
        out.extend_from_slice(&data);
        let tag = self.tag(&out);
        out.extend_from_slice(&tag);
        base64(&out)
    }

    fn tag(&self, nonce_and_cipher: &[u8]) -> [u8; 32] {
        let mac_key = self.mac(b"ultimate-notch-authenticate");
        let mut mac = HmacSha256::new_from_slice(&mac_key).expect("any key length");
        mac.update(nonce_and_cipher);
        mac.finalize().into_bytes().into()
    }

    /// Opens what the phone sealed (typed text, clipboard, links); None if
    /// it was altered or is not ours.
    pub fn open(&self, sealed: &str) -> Option<Vec<u8>> {
        let raw = unbase64(sealed)?;
        if raw.len() < 12 + 32 {
            return None;
        }
        let (body, tag) = raw.split_at(raw.len() - 32);
        if !crate::share::same_token(&hex(&self.tag(body)), &hex(tag)) {
            return None;
        }
        let key = self.mac(b"ultimate-notch-encrypt");
        let nonce: [u8; 12] = body[..12].try_into().ok()?;
        let mut data = body[12..].to_vec();
        ChaCha20::new(&key.into(), &nonce.into()).apply_keystream(&mut data);
        Some(data)
    }
}

type Seen = (VecDeque<(u64, String)>, Option<HashSet<String>>);

/// Nonces seen in the last window: a captured request cannot be replayed.
static SEEN: Mutex<Seen> = Mutex::new((VecDeque::new(), None));

fn now_ms() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64)
}

/// Whether a request is the paired phone's: right signature, fresh, and
/// never seen before.
pub fn verify(pair: &Pair, method: &str, target: &str, time: &str, nonce: &str, signature: &str) -> bool {
    let Ok(time) = time.parse::<u64>() else { return false };
    let now = now_ms();
    if now.abs_diff(time) > WINDOW_MS || nonce.len() < 16 || nonce.len() > 64 {
        return false;
    }
    let expected = pair.sign(method, target, time, nonce);
    if !crate::share::same_token(&expected, &signature.to_ascii_lowercase()) {
        return false;
    }
    let mut seen = SEEN.lock().unwrap_or_else(|e| e.into_inner());
    let (order, set) = &mut *seen;
    let set = set.get_or_insert_with(HashSet::new);
    while order.front().is_some_and(|(at, _)| now.saturating_sub(*at) > 2 * WINDOW_MS) {
        if let Some((_, old)) = order.pop_front() {
            set.remove(&old);
        }
    }
    if !set.insert(nonce.to_owned()) {
        return false;
    }
    order.push_back((now, nonce.to_owned()));
    true
}

pub fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn unhex(s: &str) -> Option<Vec<u8>> {
    if !s.len().is_multiple_of(2) {
        return None;
    }
    (0..s.len()).step_by(2).map(|i| u8::from_str_radix(s.get(i..i + 2)?, 16).ok()).collect()
}

fn unbase64(s: &str) -> Option<Vec<u8>> {
    const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let (mut bits, mut n, mut out) = (0u32, 0, Vec::new());
    for c in s.bytes().filter(|c| *c != b'=') {
        bits = (bits << 6) | T.iter().position(|x| *x == c)? as u32;
        n += 6;
        if n >= 8 {
            n -= 8;
            out.push((bits >> n) as u8);
        }
    }
    Some(out)
}

fn base64(bytes: &[u8]) -> String {
    const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for c in bytes.chunks(3) {
        let n = (u32::from(c[0]) << 16) | (u32::from(*c.get(1).unwrap_or(&0)) << 8) | u32::from(*c.get(2).unwrap_or(&0));
        out.push(T[(n >> 18) as usize & 63] as char);
        out.push(T[(n >> 12) as usize & 63] as char);
        out.push(if c.len() > 1 { T[(n >> 6) as usize & 63] as char } else { '=' });
        out.push(if c.len() > 2 { T[n as usize & 63] as char } else { '=' });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pair() -> Pair {
        Pair { id: "0".repeat(24), key: [7u8; 32] }
    }

    #[test]
    fn the_phone_and_the_pc_sign_and_seal_alike() {
        // The phone page's own HMAC gave this for the same inputs.
        assert_eq!(pair().sign("POST", "/d/x/vol?l=5", 1_700_000_000_000, "abcdef0123456789abcdef01"), "714e3cf1f9b9e67270c12723d37bdcb4935376b9b9c9c53019e88bbd4867d0bf");
        // A sealed reply opens with the same key derivation the page uses.
        let sealed = pair().seal(b"hello phone");
        let raw: Vec<u8> = {
            let t = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
            let mut bits = 0u32;
            let mut n = 0;
            let mut out = Vec::new();
            for c in sealed.bytes().filter(|c| *c != b'=') {
                bits = (bits << 6) | t.iter().position(|x| *x == c).unwrap() as u32;
                n += 6;
                if n >= 8 {
                    n -= 8;
                    out.push((bits >> n) as u8);
                }
            }
            out
        };
        assert!(pair().open(&sealed).is_some(), "it opens");
        let mut flipped = raw.clone();
        flipped[13] ^= 1;
        assert!(pair().open(&base64(&flipped)).is_none(), "an altered byte is refused");
        let key = pair().mac(b"ultimate-notch-encrypt");
        let mut data = raw[12..raw.len() - 32].to_vec();
        let nonce: [u8; 12] = raw[..12].try_into().unwrap();
        ChaCha20::new(&key.into(), &nonce.into()).apply_keystream(&mut data);
        assert_eq!(data, b"hello phone");
    }

    #[test]
    fn signed_fresh_requests_pass_once() {
        let p = pair();
        let t = now_ms();
        let sig = p.sign("POST", "/d/x/vol?l=5", t, "nonce-0123456789ab");
        assert!(verify(&p, "POST", "/d/x/vol?l=5", &t.to_string(), "nonce-0123456789ab", &sig));
        assert!(!verify(&p, "POST", "/d/x/vol?l=5", &t.to_string(), "nonce-0123456789ab", &sig), "a replay is refused");
    }

    #[test]
    fn forged_stale_or_altered_requests_fail() {
        let p = pair();
        let t = now_ms();
        let sig = p.sign("POST", "/d/x/vol?l=5", t, "nonce-aaaaaaaaaaaaa");
        assert!(!verify(&p, "POST", "/d/x/shutdown", &t.to_string(), "nonce-aaaaaaaaaaaaa", &sig), "another action");
        let old = t - 5 * WINDOW_MS;
        let stale = p.sign("POST", "/d/x/vol?l=5", old, "nonce-bbbbbbbbbbbbb");
        assert!(!verify(&p, "POST", "/d/x/vol?l=5", &old.to_string(), "nonce-bbbbbbbbbbbbb", &stale), "too old");
        let other = Pair { key: [8u8; 32], ..pair() };
        let wrong = other.sign("POST", "/d/x/vol?l=5", t, "nonce-ccccccccccccc");
        assert!(!verify(&p, "POST", "/d/x/vol?l=5", &t.to_string(), "nonce-ccccccccccccc", &wrong), "wrong key");
    }

    #[test]
    fn pairs_round_trip_and_hmac_matches_a_known_vector() {
        let p = Pair::new().unwrap();
        assert_eq!(Pair::from_line(&p.to_line()).unwrap().key, p.key);
        assert!(Pair::from_line("bad").is_none());
        // RFC 4231 test case 2.
        let mut mac = HmacSha256::new_from_slice(b"Jefe").unwrap();
        mac.update(b"what do ya want for nothing?");
        assert_eq!(hex(&mac.finalize().into_bytes()), "5bdcc146bf60754e6a042426089575c75a003f089d2739839dec58b964ec3843");
        assert_eq!(base64(b"Man"), "TWFu");
        assert_eq!(base64(b"Ma"), "TWE=");
    }
}
