//! `std.crypto`: digests, MACs and encodings (pure), and operating system randomness
//! (needs the `entropy` capability). Functions that take bytes also take text.

use crate::support::*;
use ::base64::Engine as _;
use ::base64::engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD};
#[cfg(feature = "system")]
use ::rand::{Rng as _, RngCore as _, rngs::OsRng};

pub(crate) const GROUPS: &[Group] = &[
    (&[], PURE),
    #[cfg(feature = "system")]
    (&[Capability::Entropy], RANDOM),
];

const PURE: &[Export] = &[
    export!("crypto.sha256"(data: "dynamic") -> "text" => sha256),
    export!("crypto.sha512"(data: "dynamic") -> "text" => sha512),
    export!("crypto.blake3"(data: "dynamic") -> "text" => blake3),
    export!("crypto.sha256_bytes"(data: "dynamic") -> "Buffer<u8>" => sha256_bytes),
    export!("crypto.blake3_bytes"(data: "dynamic") -> "Buffer<u8>" => blake3_bytes),
    export!("crypto.hmac_sha256"(key: "dynamic", data: "dynamic") -> "text" => hmac_sha256),
    export!("crypto.base64_encode"(data: "dynamic") -> "text" => base64_encode),
    export!("crypto.base64_decode"(encoded: "text") -> "Buffer<u8>" => base64_decode),
    export!("crypto.base64url_encode"(data: "dynamic") -> "text" => base64url_encode),
    export!("crypto.base64url_decode"(encoded: "text") -> "Buffer<u8>" => base64url_decode),
    export!("crypto.hex_encode"(data: "dynamic") -> "text" => hex_encode),
    export!("crypto.hex_decode"(encoded: "text") -> "Buffer<u8>" => hex_decode),
    export!("crypto.constant_time_eq"(a: "dynamic", b: "dynamic") -> "bool" => constant_time_eq),
];

#[cfg(feature = "system")]
const RANDOM: &[Export] = &[
    export!("crypto.uuid_v4"() -> "text" => uuid_v4),
    export!("crypto.random_bytes"(count: "int") -> "Buffer<u8>" => random_bytes),
    export!("crypto.random_int"(min: "int", max: "int") -> "int" => random_int),
    export!("crypto.random_float"() -> "float" => random_float),
];

pub(crate) const DOCS: &[Doc] = &[
    ("crypto.sha256", "SHA-256 as lower-case hex."),
    ("crypto.sha512", "SHA-512 as lower-case hex."),
    ("crypto.blake3", "BLAKE3 as lower-case hex."),
    ("crypto.sha256_bytes", "SHA-256 as 32 bytes."),
    ("crypto.blake3_bytes", "BLAKE3 as 32 bytes."),
    (
        "crypto.hmac_sha256",
        "HMAC-SHA-256 of the data under the key, as lower-case hex.",
    ),
    ("crypto.base64_encode", "Encode as padded base64."),
    ("crypto.base64_decode", "Decode padded base64 to bytes."),
    (
        "crypto.base64url_encode",
        "Encode as URL-safe base64 without padding.",
    ),
    (
        "crypto.base64url_decode",
        "Decode URL-safe base64 to bytes.",
    ),
    ("crypto.hex_encode", "Encode as lower-case hex."),
    ("crypto.hex_decode", "Decode hex to bytes."),
    (
        "crypto.constant_time_eq",
        "Compare two byte strings in time that does not depend on where they differ.",
    ),
    ("crypto.uuid_v4", "A new random UUID."),
    (
        "crypto.random_bytes",
        "Random bytes from the operating system.",
    ),
    (
        "crypto.random_int",
        "A random integer from `min` to `max`, both included.",
    ),
    (
        "crypto.random_float",
        "A random number from 0 up to, but not including, 1.",
    ),
];

fn digest256(data: &[u8]) -> Vec<u8> {
    use ::sha2::Digest as _;
    ::sha2::Sha256::digest(data).to_vec()
}

fn sha256(h: &mut Heap, a: &[V]) -> Result<V> {
    string(::hex::encode(digest256(&bytes(h, a, 0)?)))
}

fn sha256_bytes(h: &mut Heap, a: &[V]) -> Result<V> {
    let digest = digest256(&bytes(h, a, 0)?);
    buffer(h, digest)
}

fn sha512(h: &mut Heap, a: &[V]) -> Result<V> {
    use ::sha2::Digest as _;
    let data = bytes(h, a, 0)?;
    string(::hex::encode(::sha2::Sha512::digest(&data)))
}

fn blake3(h: &mut Heap, a: &[V]) -> Result<V> {
    let data = bytes(h, a, 0)?;
    string(::blake3::hash(&data).to_hex().to_string())
}

fn blake3_bytes(h: &mut Heap, a: &[V]) -> Result<V> {
    let digest = ::blake3::hash(&bytes(h, a, 0)?);
    buffer(h, digest.as_bytes().to_vec())
}

fn hmac_sha256(h: &mut Heap, a: &[V]) -> Result<V> {
    use ::hmac::Mac as _;
    let key = bytes(h, a, 0)?;
    let data = bytes(h, a, 1)?;
    let mut mac = <::hmac::Hmac<::sha2::Sha256>>::new_from_slice(&key)
        .map_err(|e| fail("crypto.hmac_sha256", e))?;
    mac.update(&data);
    string(::hex::encode(mac.finalize().into_bytes()))
}

fn base64_encode(h: &mut Heap, a: &[V]) -> Result<V> {
    string(STANDARD.encode(bytes(h, a, 0)?))
}

fn base64_decode(h: &mut Heap, a: &[V]) -> Result<V> {
    let decoded = STANDARD
        .decode(text(a, 0)?)
        .map_err(|e| fail("crypto.base64_decode", e))?;
    buffer(h, decoded)
}

fn base64url_encode(h: &mut Heap, a: &[V]) -> Result<V> {
    string(URL_SAFE_NO_PAD.encode(bytes(h, a, 0)?))
}

fn base64url_decode(h: &mut Heap, a: &[V]) -> Result<V> {
    let decoded = URL_SAFE_NO_PAD
        .decode(text(a, 0)?.trim_end_matches('='))
        .map_err(|e| fail("crypto.base64url_decode", e))?;
    buffer(h, decoded)
}

fn hex_encode(h: &mut Heap, a: &[V]) -> Result<V> {
    string(::hex::encode(bytes(h, a, 0)?))
}

fn hex_decode(h: &mut Heap, a: &[V]) -> Result<V> {
    let decoded = ::hex::decode(text(a, 0)?).map_err(|e| fail("crypto.hex_decode", e))?;
    buffer(h, decoded)
}

fn constant_time_eq(h: &mut Heap, a: &[V]) -> Result<V> {
    let left = bytes(h, a, 0)?;
    let right = bytes(h, a, 1)?;
    // The lengths are not secret; the contents are.
    let equal = left.len() == right.len()
        && std::hint::black_box(
            left.iter()
                .zip(&right)
                .fold(0u8, |difference, (x, y)| difference | (x ^ y)),
        ) == 0;
    Ok(V::Bool(equal))
}

#[cfg(feature = "system")]
fn uuid_v4(_: &mut Heap, _: &[V]) -> Result<V> {
    string(::uuid::Uuid::new_v4().to_string())
}

#[cfg(feature = "system")]
fn random_bytes(h: &mut Heap, a: &[V]) -> Result<V> {
    const CONTEXT: &str = "crypto.random_bytes";
    let count = usize::try_from(int(a, 0)?).map_err(|_| Error::Argument(0))?;
    if count > limits().io_bytes {
        return Err(fail(CONTEXT, "too many bytes"));
    }
    let mut out = vec![0; count];
    OsRng
        .try_fill_bytes(&mut out)
        .map_err(|e| fail(CONTEXT, e))?;
    buffer(h, out)
}

#[cfg(feature = "system")]
fn random_int(_: &mut Heap, a: &[V]) -> Result<V> {
    let (min, max) = (int(a, 0)?, int(a, 1)?);
    if min > max {
        return Err(fail("crypto.random_int", "min is greater than max"));
    }
    Ok(V::Int(OsRng.gen_range(min..=max)))
}

#[cfg(feature = "system")]
fn random_float(_: &mut Heap, _: &[V]) -> Result<V> {
    Ok(V::F64(OsRng.gen_range(0.0..1.0)))
}
