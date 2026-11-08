//! Things object IDs.
//!
//! Current IDs are 16 random bytes encoded as base58 (Bitcoin alphabet,
//! at most 22 characters). Older clients used other strings: hyphenated
//! UUIDs in either case, `ACTIONGROUP-<UUID>`, `<UUID>-YYYYMMDD` for repeat
//! occurrences, and built-in tags like `CC-Things-Tag-Office`.
//!
//! When Things Cloud migrated to compact IDs it hashed each legacy string
//! verbatim, case included: compact = base58(SHA1(string)[..16]). Later
//! history items refer to legacy objects by that compact form, so every ID
//! is canonicalized that way before folding (see things3-cloud issue #6).

use std::borrow::Cow;

use sha1::{Digest, Sha1};

const ALPHABET: &[u8; 58] = b"123456789ABCDEFGHJKLMNPQRSTUVWXYZabcdefghijkmnopqrstuvwxyz";

/// Canonical form of any ID string found in history: compact base58 IDs are
/// returned unchanged, every other string is hashed verbatim.
pub fn canonical_id(raw: &str) -> Cow<'_, str> {
    if is_compact(raw) {
        Cow::Borrowed(raw)
    } else {
        Cow::Owned(hash_legacy(raw))
    }
}

/// True for a base58 string that decodes to exactly 16 bytes.
pub fn is_compact(raw: &str) -> bool {
    !raw.is_empty() && raw.len() <= 22 && base58_decode(raw).is_some_and(|b| b.len() == 16)
}

fn hash_legacy(raw: &str) -> String {
    let digest = Sha1::digest(raw.as_bytes());
    let mut bytes = [0u8; 16];
    bytes.copy_from_slice(&digest[..16]);
    base58_encode(&bytes)
}

/// A new random compact ID, for objects this client creates.
pub fn new_id() -> String {
    let uuid = uuid::Uuid::new_v4();
    base58_encode(uuid.as_bytes())
}

pub fn base58_encode(raw: &[u8]) -> String {
    let mut digits: Vec<u8> = Vec::with_capacity(raw.len() * 2);
    for &byte in raw {
        let mut carry = byte as u32;
        for digit in digits.iter_mut() {
            let value = (*digit as u32) * 256 + carry;
            *digit = (value % 58) as u8;
            carry = value / 58;
        }
        while carry > 0 {
            digits.push((carry % 58) as u8);
            carry /= 58;
        }
    }
    let leading_zeros = raw.iter().take_while(|&&b| b == 0).count();
    let mut out = String::with_capacity(leading_zeros + digits.len());
    out.extend(std::iter::repeat_n('1', leading_zeros));
    out.extend(digits.iter().rev().map(|&d| ALPHABET[d as usize] as char));
    out
}

pub fn base58_decode(input: &str) -> Option<Vec<u8>> {
    let bytes = input.as_bytes();
    let leading_ones = bytes.iter().take_while(|&&b| b == b'1').count();
    let mut decoded: Vec<u8> = Vec::new();
    for &ch in &bytes[leading_ones..] {
        let mut carry = ALPHABET.iter().position(|&c| c == ch)? as u32;
        for byte in decoded.iter_mut() {
            let value = (*byte as u32) * 58 + carry;
            *byte = (value & 0xff) as u8;
            carry = value >> 8;
        }
        while carry > 0 {
            decoded.push((carry & 0xff) as u8);
            carry >>= 8;
        }
    }
    let mut out = vec![0u8; leading_ones];
    out.extend(decoded.iter().rev());
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    // Vectors observed in a real history, reported in things3-cloud issue #6.
    #[test]
    fn uppercase_legacy_uuid_hashes_verbatim() {
        assert_eq!(
            canonical_id("35479CD2-74C5-4E12-8652-AD30AEA34A45"),
            "A8YNe3NdT4pgjEXRNnpMoh"
        );
    }

    #[test]
    fn lowercase_legacy_uuid_is_not_uppercased() {
        assert_eq!(
            canonical_id("1d24677e-a7ae-495a-98bd-a1d7c1d35553"),
            "Kaz7HNZURkT6J4Ws58kUjM"
        );
    }

    #[test]
    fn compact_ids_pass_through() {
        assert_eq!(canonical_id("A8YNe3NdT4pgjEXRNnpMoh"), "A8YNe3NdT4pgjEXRNnpMoh");
        assert!(is_compact("Kaz7HNZURkT6J4Ws58kUjM"));
    }

    #[test]
    fn other_legacy_forms_are_accepted_and_distinct() {
        let tag = canonical_id("CC-Things-Tag-Office");
        let occurrence = canonical_id("5F3AE5FB-3FF3-49DE-BF34-91224AACC9FF-20170524");
        let template = canonical_id("5F3AE5FB-3FF3-49DE-BF34-91224AACC9FF");
        let heading = canonical_id("ACTIONGROUP-5F3AE5FB-3FF3-49DE-BF34-91224AACC9FF");
        for id in [&tag, &occurrence, &template, &heading] {
            assert!(is_compact(id), "{id} should be compact");
        }
        assert_ne!(occurrence, template);
        assert_ne!(heading, template);
    }

    #[test]
    fn new_ids_are_compact_and_round_trip() {
        for _ in 0..100 {
            let id = new_id();
            assert!(is_compact(&id), "{id}");
            assert_eq!(base58_encode(&base58_decode(&id).unwrap()), id);
        }
    }
}
