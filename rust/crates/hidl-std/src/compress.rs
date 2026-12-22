//! `std.compress`: gzip, raw deflate, zlib and LZ4 over byte buffers.
//!
//! All back ends are pure Rust. Decompressed output is bounded by the I/O limit,
//! which stops decompression bombs.

use crate::json::TOO_LARGE;
use crate::support::*;
use flate2::Compression;
use flate2::read::{DeflateDecoder, MultiGzDecoder, ZlibDecoder};
use flate2::write::{DeflateEncoder, GzEncoder, ZlibEncoder};
use std::io::{Read, Write};

/// Read everything from `reader`, failing as soon as it passes `max` bytes.
pub(crate) fn drain(context: &str, reader: impl Read, max: usize) -> Result<Vec<u8>> {
    let mut out = Vec::new();
    reader
        .take((max as u64).saturating_add(1))
        .read_to_end(&mut out)
        .map_err(|e| fail(context, e))?;
    if out.len() > max {
        return Err(TOO_LARGE);
    }
    Ok(out)
}

/// The optional level argument, 0 to 9.
fn level(a: &[V]) -> Result<Compression> {
    arity(a, 1, 2)?;
    match opt_int(a, 1)? {
        None => Ok(Compression::default()),
        Some(n) => u32::try_from(n)
            .ok()
            .filter(|&n| n <= 9)
            .map(Compression::new)
            .ok_or(Error::Argument(1)),
    }
}

fn gzip(h: &mut Heap, a: &[V]) -> Result<V> {
    const CONTEXT: &str = "compress.gzip";
    let level = level(a)?;
    let input = bytes(h, a, 0)?;
    let mut encoder = GzEncoder::new(Vec::new(), level);
    encoder.write_all(&input).map_err(|e| fail(CONTEXT, e))?;
    let out = encoder.finish().map_err(|e| fail(CONTEXT, e))?;
    buffer(h, out)
}

fn gunzip(h: &mut Heap, a: &[V]) -> Result<V> {
    let input = bytes(h, a, 0)?;
    let out = drain(
        "compress.gunzip",
        MultiGzDecoder::new(input.as_slice()),
        limits().io_bytes,
    )?;
    buffer(h, out)
}

fn deflate(h: &mut Heap, a: &[V]) -> Result<V> {
    const CONTEXT: &str = "compress.deflate";
    let level = level(a)?;
    let input = bytes(h, a, 0)?;
    let mut encoder = DeflateEncoder::new(Vec::new(), level);
    encoder.write_all(&input).map_err(|e| fail(CONTEXT, e))?;
    let out = encoder.finish().map_err(|e| fail(CONTEXT, e))?;
    buffer(h, out)
}

fn inflate(h: &mut Heap, a: &[V]) -> Result<V> {
    let input = bytes(h, a, 0)?;
    let out = drain(
        "compress.inflate",
        DeflateDecoder::new(input.as_slice()),
        limits().io_bytes,
    )?;
    buffer(h, out)
}

fn zlib(h: &mut Heap, a: &[V]) -> Result<V> {
    const CONTEXT: &str = "compress.zlib";
    let level = level(a)?;
    let input = bytes(h, a, 0)?;
    let mut encoder = ZlibEncoder::new(Vec::new(), level);
    encoder.write_all(&input).map_err(|e| fail(CONTEXT, e))?;
    let out = encoder.finish().map_err(|e| fail(CONTEXT, e))?;
    buffer(h, out)
}

fn unzlib(h: &mut Heap, a: &[V]) -> Result<V> {
    let input = bytes(h, a, 0)?;
    let out = drain(
        "compress.unzlib",
        ZlibDecoder::new(input.as_slice()),
        limits().io_bytes,
    )?;
    buffer(h, out)
}

fn lz4(h: &mut Heap, a: &[V]) -> Result<V> {
    let input = bytes(h, a, 0)?;
    buffer(h, ::lz4_flex::block::compress_prepend_size(&input))
}

fn unlz4(h: &mut Heap, a: &[V]) -> Result<V> {
    const CONTEXT: &str = "compress.unlz4";
    let input = bytes(h, a, 0)?;
    // The declared size is what gets allocated, so check it first.
    let (size, _) =
        ::lz4_flex::block::uncompressed_size(&input).map_err(|e| fail(CONTEXT, e))?;
    if size > limits().io_bytes {
        return Err(TOO_LARGE);
    }
    let out =
        ::lz4_flex::block::decompress_size_prepended(&input).map_err(|e| fail(CONTEXT, e))?;
    buffer(h, out)
}

fn to_text(h: &mut Heap, a: &[V]) -> Result<V> {
    let input = bytes(h, a, 0)?;
    let out = String::from_utf8(input).map_err(|e| fail("compress.to_text", e))?;
    string(out)
}

const PURE: &[Export] = &[
    export_opt!("compress.gzip"(data: "Buffer<u8>", level: "int?") -> "Buffer<u8>" => gzip),
    export!("compress.gunzip"(data: "Buffer<u8>") -> "Buffer<u8>" => gunzip),
    export_opt!("compress.deflate"(data: "Buffer<u8>", level: "int?") -> "Buffer<u8>" => deflate),
    export!("compress.inflate"(data: "Buffer<u8>") -> "Buffer<u8>" => inflate),
    export_opt!("compress.zlib"(data: "Buffer<u8>", level: "int?") -> "Buffer<u8>" => zlib),
    export!("compress.unzlib"(data: "Buffer<u8>") -> "Buffer<u8>" => unzlib),
    export!("compress.lz4"(data: "Buffer<u8>") -> "Buffer<u8>" => lz4),
    export!("compress.unlz4"(data: "Buffer<u8>") -> "Buffer<u8>" => unlz4),
    export!("compress.to_text"(data: "Buffer<u8>") -> "text" => to_text),
];

pub(crate) const GROUPS: &[Group] = &[(&[], PURE)];

pub(crate) const DOCS: &[Doc] = &[
    ("compress.gzip", "Compress bytes or text as gzip, level 0 to 9."),
    ("compress.gunzip", "Decompress gzip data."),
    ("compress.deflate", "Compress bytes or text as a raw deflate stream."),
    ("compress.inflate", "Decompress a raw deflate stream."),
    ("compress.zlib", "Compress bytes or text as a zlib stream."),
    ("compress.unzlib", "Decompress a zlib stream."),
    ("compress.lz4", "Compress bytes or text as a size-prefixed LZ4 block."),
    ("compress.unlz4", "Decompress a size-prefixed LZ4 block."),
    ("compress.to_text", "Read bytes as UTF-8 text."),
];
