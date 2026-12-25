//! Canonical binary wire format (`HIDLREC1`) for buffered and streaming recordings.
//!
//! Version 2 added the values `quat` and `mat4`. Everything else is laid out as
//! in version 1, so both are read, and a recording is written back in the
//! version of its header.
//!
//! Every frame is little-endian, length-prefixed, and bounded. A rolling SHA-256
//! chain hash links every [`EffectRecord`] to all preceding records, and the
//! stream footer carries both the final chain hash and a SHA-256 digest of the
//! entire byte stream for tamper and truncation detection.
use super::{
    EffectKind, EffectOutcome, EffectRecord, RecordedError, RecordedValue, RecorderError,
    RecordingHeader, FORMAT_VERSION,
    hash::{Sha256, normalize_commit_hash},
    value::{MAX_TEXT_BYTES, MAX_VALUE_DEPTH, MAX_VALUE_NODES},
};
use std::{
    collections::BTreeMap,
    io::{Read, Write},
};

const MAGIC: &[u8; 8] = b"HIDLREC1";
const OLDEST_VERSION: u32 = 1;

const FRAME_RECORD: u8 = 0x01;
const FRAME_FOOTER: u8 = 0x02;

const MAX_SHORT_STR: usize = 512;
const MAX_DATA_HASHES: usize = 100_000;
const MAX_ARGS: usize = 256;
const MAX_COLLECTION_ITEMS: usize = 65_536;

/// Summary returned when [`StreamWriter::finish`] finalizes a recording stream.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StreamSummary {
    pub record_count: u64,
    pub chain_hash: [u8; 32],
    pub stream_digest: [u8; 32],
}

/// Compute the deterministic chain hash linking `record` to `prev_chain`.
pub fn compute_chain_hash(prev_chain: &[u8; 32], record: &EffectRecord) -> [u8; 32] {
    let mut buf = Vec::with_capacity(128);
    buf.extend_from_slice(prev_chain);
    encode_record_body(record, &mut buf);
    let mut hasher = Sha256::new();
    hasher.update(&buf);
    hasher.finalize()
}

/// Streaming writer for [`RecordingHeader`] and sequential [`EffectRecord`] frames.
pub struct StreamWriter<W: Write> {
    writer: W,
    hasher: Sha256,
    count: u64,
    chain_hash: [u8; 32],
    finished: bool,
}

impl<W: Write> StreamWriter<W> {
    /// Write and validate `header`, starting a new `HIDLREC1` recording stream.
    pub fn new(mut writer: W, header: &RecordingHeader) -> Result<Self, RecorderError> {
        let mut buf = Vec::with_capacity(256);
        encode_header(header, &mut buf)?;
        let mut hasher = Sha256::new();
        hasher.update(&buf);
        writer.write_all(&buf)?;
        Ok(Self {
            writer,
            hasher,
            count: 0,
            chain_hash: [0u8; 32],
            finished: false,
        })
    }

    /// Append the next sequential [`EffectRecord`] frame to the stream.
    pub fn write_record(&mut self, record: &EffectRecord) -> Result<(), RecorderError> {
        if self.finished {
            return Err(RecorderError::StreamClosed);
        }
        if record.sequence != self.count {
            return Err(RecorderError::CorruptData(format!(
                "out-of-order effect sequence: expected {}, got {}",
                self.count, record.sequence
            )));
        }
        let expected_chain = compute_chain_hash(&self.chain_hash, record);
        if record.chain_hash != expected_chain {
            return Err(RecorderError::ChecksumMismatch(format!(
                "record {} chain hash mismatch",
                record.sequence
            )));
        }
        let mut frame = Vec::with_capacity(128);
        frame.push(FRAME_RECORD);
        encode_record_body(record, &mut frame);
        frame.extend_from_slice(&record.chain_hash);
        self.hasher.update(&frame);
        self.writer.write_all(&frame)?;
        self.count += 1;
        self.chain_hash = record.chain_hash;
        Ok(())
    }

    /// Write the integrity footer and flush the underlying writer.
    pub fn finish(mut self) -> Result<StreamSummary, RecorderError> {
        if self.finished {
            return Err(RecorderError::StreamClosed);
        }
        self.finished = true;
        let mut footer_prefix = Vec::with_capacity(1 + 8 + 32);
        footer_prefix.push(FRAME_FOOTER);
        footer_prefix.extend_from_slice(&self.count.to_le_bytes());
        footer_prefix.extend_from_slice(&self.chain_hash);
        self.hasher.update(&footer_prefix);
        let stream_digest = self.hasher.clone().finalize();
        self.writer.write_all(&footer_prefix)?;
        self.writer.write_all(&stream_digest)?;
        self.writer.flush()?;
        Ok(StreamSummary {
            record_count: self.count,
            chain_hash: self.chain_hash,
            stream_digest,
        })
    }

    pub fn count(&self) -> u64 {
        self.count
    }

    pub fn chain_hash(&self) -> [u8; 32] {
        self.chain_hash
    }
}

/// Streaming reader that validates headers, sequential effect frames, chain
/// hashes, and the trailing stream SHA-256 digest without buffering the whole file.
pub struct StreamReader<R: Read> {
    reader: HashingReader<R>,
    header: RecordingHeader,
    count: u64,
    chain_hash: [u8; 32],
    finished: Option<StreamSummary>,
}

impl<R: Read> StreamReader<R> {
    /// Read and validate the `HIDLREC1` header from `reader`.
    pub fn new(reader: R) -> Result<Self, RecorderError> {
        let mut hr = HashingReader::new(reader);
        let header = decode_header(&mut hr)?;
        Ok(Self {
            reader: hr,
            header,
            count: 0,
            chain_hash: [0u8; 32],
            finished: None,
        })
    }

    pub fn header(&self) -> &RecordingHeader {
        &self.header
    }

    /// Summary once the footer has been read and verified.
    pub fn summary(&self) -> Option<StreamSummary> {
        self.finished
    }

    /// Read and verify the next [`EffectRecord`], returning `Ok(None)` after the
    /// verified footer has been consumed.
    pub fn next_record(&mut self) -> Result<Option<EffectRecord>, RecorderError> {
        if self.finished.is_some() {
            return Ok(None);
        }
        let tag = match self.reader.read_u8_or_eof()? {
            Some(t) => t,
            None => return Err(RecorderError::TruncatedStream),
        };
        match tag {
            FRAME_RECORD => {
                let mut record = decode_record_body(&mut self.reader)?;
                let stored_chain = self.reader.read_array::<32>()?;
                if record.sequence != self.count {
                    return Err(RecorderError::CorruptData(format!(
                        "effect sequence mismatch: expected {}, got {}",
                        self.count, record.sequence
                    )));
                }
                let expected_chain = compute_chain_hash(&self.chain_hash, &record);
                if stored_chain != expected_chain {
                    return Err(RecorderError::ChecksumMismatch(format!(
                        "record {} chain hash mismatch",
                        record.sequence
                    )));
                }
                record.chain_hash = stored_chain;
                self.count += 1;
                self.chain_hash = stored_chain;
                Ok(Some(record))
            }
            FRAME_FOOTER => {
                let stored_count = self.reader.read_u64()?;
                let stored_chain = self.reader.read_array::<32>()?;
                let computed_digest = self.reader.hasher.clone().finalize();
                let stored_digest = self.reader.read_array_unhashed::<32>()?;
                if stored_count != self.count {
                    return Err(RecorderError::CorruptData(format!(
                        "footer count {stored_count} does not match decoded count {}",
                        self.count
                    )));
                }
                if stored_chain != self.chain_hash {
                    return Err(RecorderError::ChecksumMismatch(
                        "footer chain hash mismatch".into(),
                    ));
                }
                if stored_digest != computed_digest {
                    return Err(RecorderError::ChecksumMismatch(
                        "stream SHA-256 digest mismatch".into(),
                    ));
                }
                if self.reader.has_trailing_byte()? {
                    return Err(RecorderError::CorruptData(
                        "trailing bytes after recording footer".into(),
                    ));
                }
                self.finished = Some(StreamSummary {
                    record_count: self.count,
                    chain_hash: self.chain_hash,
                    stream_digest: computed_digest,
                });
                Ok(None)
            }
            other => Err(RecorderError::CorruptData(format!(
                "unknown recording frame tag 0x{other:02x}"
            ))),
        }
    }
}

fn encode_header(header: &RecordingHeader, out: &mut Vec<u8>) -> Result<(), RecorderError> {
    if !(OLDEST_VERSION..=FORMAT_VERSION).contains(&header.format_version) {
        return Err(RecorderError::UnsupportedVersion(header.format_version));
    }
    if header.data_hashes.len() > MAX_DATA_HASHES {
        return Err(RecorderError::LimitExceeded(format!(
            "data hash count exceeds {MAX_DATA_HASHES}"
        )));
    }
    out.extend_from_slice(MAGIC);
    out.extend_from_slice(&header.format_version.to_le_bytes());
    push_bounded_str(out, &header.cpu_family, MAX_SHORT_STR)?;
    push_bounded_str(out, &header.build_id, MAX_SHORT_STR)?;
    push_bounded_str(out, &header.host, MAX_SHORT_STR)?;
    match &header.commit {
        None => out.push(0),
        Some(commit) => {
            let norm = normalize_commit_hash(commit)?;
            out.push(1);
            push_bounded_str(out, &norm, 64)?;
        }
    }
    out.extend_from_slice(&(header.data_hashes.len() as u32).to_le_bytes());
    for (path, digest) in &header.data_hashes {
        push_bounded_str(out, path, 4096)?;
        out.extend_from_slice(digest);
    }
    Ok(())
}

fn decode_header<R: Read>(r: &mut HashingReader<R>) -> Result<RecordingHeader, RecorderError> {
    let magic = r.read_array::<8>()?;
    if &magic != MAGIC {
        return Err(RecorderError::CorruptData(
            "invalid HIDL recording magic header".into(),
        ));
    }
    let format_version = r.read_u32()?;
    if !(OLDEST_VERSION..=FORMAT_VERSION).contains(&format_version) {
        return Err(RecorderError::UnsupportedVersion(format_version));
    }
    let cpu_family = r.read_string(MAX_SHORT_STR)?;
    let build_id = r.read_string(MAX_SHORT_STR)?;
    let host = r.read_string(MAX_SHORT_STR)?;
    let commit = match r.read_u8()? {
        0 => None,
        1 => Some(normalize_commit_hash(&r.read_string(64)?)?),
        tag => {
            return Err(RecorderError::CorruptData(format!(
                "invalid commit presence tag {tag}"
            )));
        }
    };
    let hash_count = r.read_u32()? as usize;
    if hash_count > MAX_DATA_HASHES {
        return Err(RecorderError::LimitExceeded(format!(
            "data hash count {hash_count} exceeds {MAX_DATA_HASHES}"
        )));
    }
    let mut data_hashes = BTreeMap::new();
    let mut prev_path: Option<String> = None;
    for _ in 0..hash_count {
        let path = r.read_string(4096)?;
        if let Some(prev) = &prev_path
            && &path <= prev
        {
            return Err(RecorderError::CorruptData(format!(
                "data_hashes keys not strictly sorted/unique: '{prev}' then '{path}'"
            )));
        }
        let digest = r.read_array::<32>()?;
        prev_path = Some(path.clone());
        data_hashes.insert(path, digest);
    }
    Ok(RecordingHeader {
        format_version,
        cpu_family,
        build_id,
        host,
        commit,
        data_hashes,
    })
}

fn encode_record_body(record: &EffectRecord, out: &mut Vec<u8>) {
    out.extend_from_slice(&record.sequence.to_le_bytes());
    out.extend_from_slice(&record.tick.to_le_bytes());
    out.extend_from_slice(&record.step.to_le_bytes());
    out.push(record.kind.tag());
    push_str_raw(out, &record.name);
    out.extend_from_slice(&(record.args.len() as u32).to_le_bytes());
    for arg in &record.args {
        encode_value(arg, out);
    }
    match &record.outcome {
        EffectOutcome::Value(v) => {
            out.push(0);
            encode_value(v, out);
        }
        EffectOutcome::Error(err) => {
            out.push(1);
            encode_error(err, out);
        }
    }
}

fn decode_record_body<R: Read>(r: &mut HashingReader<R>) -> Result<EffectRecord, RecorderError> {
    let sequence = r.read_u64()?;
    let tick = r.read_u64()?;
    let step = r.read_u64()?;
    let kind = EffectKind::from_tag(r.read_u8()?)?;
    let name = r.read_string(MAX_SHORT_STR)?;
    let arg_count = r.read_u32()? as usize;
    if arg_count > MAX_ARGS {
        return Err(RecorderError::LimitExceeded(format!(
            "effect argument count {arg_count} exceeds {MAX_ARGS}"
        )));
    }
    let mut args = Vec::with_capacity(arg_count);
    for _ in 0..arg_count {
        let mut nodes = 0usize;
        args.push(decode_value(r, 0, &mut nodes)?);
    }
    let outcome = match r.read_u8()? {
        0 => {
            let mut nodes = 0usize;
            EffectOutcome::Value(decode_value(r, 0, &mut nodes)?)
        }
        1 => EffectOutcome::Error(decode_error(r)?),
        tag => {
            return Err(RecorderError::CorruptData(format!(
                "invalid effect outcome tag {tag}"
            )));
        }
    };
    Ok(EffectRecord {
        sequence,
        tick,
        step,
        kind,
        name,
        args,
        outcome,
        chain_hash: [0u8; 32],
    })
}

fn encode_value(value: &RecordedValue, out: &mut Vec<u8>) {
    match value {
        RecordedValue::Null => out.push(0),
        RecordedValue::Bool(b) => {
            out.push(1);
            out.push(u8::from(*b));
        }
        RecordedValue::Int(i) => {
            out.push(2);
            out.extend_from_slice(&i.to_le_bytes());
        }
        RecordedValue::F32(bits) => {
            out.push(3);
            out.extend_from_slice(&bits.to_le_bytes());
        }
        RecordedValue::F64(bits) => {
            out.push(4);
            out.extend_from_slice(&bits.to_le_bytes());
        }
        RecordedValue::Text(s) => {
            out.push(5);
            push_str_raw(out, s);
        }
        RecordedValue::Motion(s) => {
            out.push(6);
            push_str_raw(out, s);
        }
        RecordedValue::Frames(n) => {
            out.push(7);
            out.extend_from_slice(&n.to_le_bytes());
        }
        RecordedValue::Px(b) => {
            out.push(8);
            out.extend_from_slice(&b.to_le_bytes());
        }
        RecordedValue::Pt(b) => {
            out.push(9);
            out.extend_from_slice(&b.to_le_bytes());
        }
        RecordedValue::Em(b) => {
            out.push(10);
            out.extend_from_slice(&b.to_le_bytes());
        }
        RecordedValue::Percent(b) => {
            out.push(11);
            out.extend_from_slice(&b.to_le_bytes());
        }
        RecordedValue::Degrees(b) => {
            out.push(12);
            out.extend_from_slice(&b.to_le_bytes());
        }
        RecordedValue::Milliseconds(b) => {
            out.push(13);
            out.extend_from_slice(&b.to_le_bytes());
        }
        RecordedValue::Seconds(b) => {
            out.push(14);
            out.extend_from_slice(&b.to_le_bytes());
        }
        RecordedValue::Version(parts) => {
            out.push(15);
            for p in parts {
                out.extend_from_slice(&p.to_le_bytes());
            }
        }
        RecordedValue::Vec2(v) => {
            out.push(16);
            for lane in v {
                out.extend_from_slice(&lane.to_le_bytes());
            }
        }
        RecordedValue::Vec3(v) => {
            out.push(17);
            for lane in v {
                out.extend_from_slice(&lane.to_le_bytes());
            }
        }
        RecordedValue::Vec4(v) => {
            out.push(18);
            for lane in v {
                out.extend_from_slice(&lane.to_le_bytes());
            }
        }
        RecordedValue::List(items) => {
            out.push(19);
            out.extend_from_slice(&(items.len() as u32).to_le_bytes());
            for item in items {
                encode_value(item, out);
            }
        }
        RecordedValue::Tuple(items) => {
            out.push(20);
            out.extend_from_slice(&(items.len() as u32).to_le_bytes());
            for item in items {
                encode_value(item, out);
            }
        }
        RecordedValue::Map(entries) => {
            out.push(21);
            out.extend_from_slice(&(entries.len() as u32).to_le_bytes());
            for (k, v) in entries {
                push_str_raw(out, k);
                encode_value(v, out);
            }
        }
        RecordedValue::Object {
            shape,
            supplied,
            fields,
        } => {
            out.push(22);
            match shape {
                None => out.push(0),
                Some(name) => {
                    out.push(1);
                    push_str_raw(out, name);
                }
            }
            match supplied {
                None => out.push(0),
                Some(n) => {
                    out.push(1);
                    out.extend_from_slice(&n.to_le_bytes());
                }
            }
            out.extend_from_slice(&(fields.len() as u32).to_le_bytes());
            for (k, v) in fields {
                push_str_raw(out, k);
                encode_value(v, out);
            }
        }
        RecordedValue::Quat(v) => {
            out.push(23);
            for lane in v {
                out.extend_from_slice(&lane.to_le_bytes());
            }
        }
        RecordedValue::Mat4(v) => {
            out.push(24);
            for lane in v.iter() {
                out.extend_from_slice(&lane.to_le_bytes());
            }
        }
    }
}

fn decode_value<R: Read>(
    r: &mut HashingReader<R>,
    depth: usize,
    nodes: &mut usize,
) -> Result<RecordedValue, RecorderError> {
    if depth > MAX_VALUE_DEPTH {
        return Err(RecorderError::LimitExceeded(format!(
            "decoded value depth exceeds {MAX_VALUE_DEPTH}"
        )));
    }
    *nodes = nodes
        .checked_add(1)
        .filter(|&n| n <= MAX_VALUE_NODES)
        .ok_or_else(|| {
            RecorderError::LimitExceeded(format!(
                "decoded value node count exceeds {MAX_VALUE_NODES}"
            ))
        })?;
    match r.read_u8()? {
        0 => Ok(RecordedValue::Null),
        1 => Ok(RecordedValue::Bool(r.read_bool()?)),
        2 => Ok(RecordedValue::Int(r.read_i64()?)),
        3 => Ok(RecordedValue::F32(r.read_u32()?)),
        4 => Ok(RecordedValue::F64(r.read_u64()?)),
        5 => Ok(RecordedValue::Text(r.read_string(MAX_TEXT_BYTES)?)),
        6 => Ok(RecordedValue::Motion(r.read_string(MAX_TEXT_BYTES)?)),
        7 => Ok(RecordedValue::Frames(r.read_i64()?)),
        8 => Ok(RecordedValue::Px(r.read_u64()?)),
        9 => Ok(RecordedValue::Pt(r.read_u64()?)),
        10 => Ok(RecordedValue::Em(r.read_u64()?)),
        11 => Ok(RecordedValue::Percent(r.read_u64()?)),
        12 => Ok(RecordedValue::Degrees(r.read_u64()?)),
        13 => Ok(RecordedValue::Milliseconds(r.read_u64()?)),
        14 => Ok(RecordedValue::Seconds(r.read_u64()?)),
        15 => Ok(RecordedValue::Version([
            r.read_u32()?,
            r.read_u32()?,
            r.read_u32()?,
        ])),
        16 => Ok(RecordedValue::Vec2([r.read_u32()?, r.read_u32()?])),
        17 => Ok(RecordedValue::Vec3([
            r.read_u32()?,
            r.read_u32()?,
            r.read_u32()?,
        ])),
        18 => Ok(RecordedValue::Vec4([
            r.read_u32()?,
            r.read_u32()?,
            r.read_u32()?,
            r.read_u32()?,
        ])),
        23 => {
            let mut lanes = [0; 4];
            for lane in &mut lanes {
                *lane = r.read_u32()?;
            }
            Ok(RecordedValue::Quat(lanes))
        }
        24 => {
            let mut lanes = Box::new([0; 16]);
            for lane in lanes.iter_mut() {
                *lane = r.read_u32()?;
            }
            Ok(RecordedValue::Mat4(lanes))
        }
        tag @ (19 | 20) => {
            let count = r.read_u32()? as usize;
            if count > MAX_COLLECTION_ITEMS {
                return Err(RecorderError::LimitExceeded(format!(
                    "sequence length {count} exceeds {MAX_COLLECTION_ITEMS}"
                )));
            }
            let mut items = Vec::with_capacity(count);
            for _ in 0..count {
                items.push(decode_value(r, depth + 1, nodes)?);
            }
            if tag == 19 {
                Ok(RecordedValue::List(items))
            } else {
                Ok(RecordedValue::Tuple(items))
            }
        }
        21 => {
            let count = r.read_u32()? as usize;
            if count > MAX_COLLECTION_ITEMS {
                return Err(RecorderError::LimitExceeded(format!(
                    "map length {count} exceeds {MAX_COLLECTION_ITEMS}"
                )));
            }
            let mut entries = Vec::with_capacity(count);
            for _ in 0..count {
                let k = r.read_string(MAX_TEXT_BYTES)?;
                let v = decode_value(r, depth + 1, nodes)?;
                entries.push((k, v));
            }
            Ok(RecordedValue::Map(entries))
        }
        22 => {
            let shape = match r.read_u8()? {
                0 => None,
                1 => Some(r.read_string(MAX_SHORT_STR)?),
                t => {
                    return Err(RecorderError::CorruptData(format!(
                        "invalid object shape tag {t}"
                    )));
                }
            };
            let supplied = match r.read_u8()? {
                0 => None,
                1 => Some(r.read_u32()?),
                t => {
                    return Err(RecorderError::CorruptData(format!(
                        "invalid object supplied tag {t}"
                    )));
                }
            };
            let count = r.read_u32()? as usize;
            if count > MAX_COLLECTION_ITEMS {
                return Err(RecorderError::LimitExceeded(format!(
                    "object field count {count} exceeds {MAX_COLLECTION_ITEMS}"
                )));
            }
            if supplied.is_some_and(|n| n as usize > count) {
                return Err(RecorderError::CorruptData(
                    "object supplied count exceeds field count".into(),
                ));
            }
            let mut fields = Vec::with_capacity(count);
            for _ in 0..count {
                let k = r.read_string(MAX_TEXT_BYTES)?;
                let v = decode_value(r, depth + 1, nodes)?;
                fields.push((k, v));
            }
            Ok(RecordedValue::Object {
                shape,
                supplied,
                fields,
            })
        }
        tag => Err(RecorderError::CorruptData(format!(
            "unknown recorded value tag {tag}"
        ))),
    }
}

fn encode_error(err: &RecordedError, out: &mut Vec<u8>) {
    match err {
        RecordedError::Panicked => out.push(0),
        RecordedError::Data(msg) => {
            out.push(1);
            push_str_raw(out, msg);
        }
        RecordedError::Compile(msg) => {
            out.push(2);
            push_str_raw(out, msg);
        }
        RecordedError::Denied => out.push(3),
        RecordedError::Duplicate => out.push(4),
        RecordedError::Missing(name) => {
            out.push(5);
            push_str_raw(out, name);
        }
        RecordedError::WrongKind => out.push(6),
        RecordedError::Argument(idx) => {
            out.push(7);
            out.extend_from_slice(&(*idx as u64).to_le_bytes());
        }
        RecordedError::Arity { expected, actual } => {
            out.push(8);
            out.extend_from_slice(&(*expected as u64).to_le_bytes());
            out.extend_from_slice(&(*actual as u64).to_le_bytes());
        }
        RecordedError::Heap(msg) => {
            out.push(9);
            push_str_raw(out, msg);
        }
        RecordedError::Failed(msg) => {
            out.push(10);
            push_str_raw(out, msg);
        }
    }
}

fn decode_error<R: Read>(r: &mut HashingReader<R>) -> Result<RecordedError, RecorderError> {
    match r.read_u8()? {
        0 => Ok(RecordedError::Panicked),
        1 => Ok(RecordedError::Data(r.read_string(MAX_SHORT_STR)?)),
        2 => Ok(RecordedError::Compile(r.read_string(MAX_TEXT_BYTES)?)),
        3 => Ok(RecordedError::Denied),
        4 => Ok(RecordedError::Duplicate),
        5 => Ok(RecordedError::Missing(r.read_string(MAX_SHORT_STR)?)),
        6 => Ok(RecordedError::WrongKind),
        7 => Ok(RecordedError::Argument(r.read_u64()? as usize)),
        8 => Ok(RecordedError::Arity {
            expected: r.read_u64()? as usize,
            actual: r.read_u64()? as usize,
        }),
        9 => Ok(RecordedError::Heap(r.read_string(MAX_SHORT_STR)?)),
        10 => Ok(RecordedError::Failed(r.read_string(MAX_TEXT_BYTES)?)),
        tag => Err(RecorderError::CorruptData(format!(
            "unknown recorded error tag {tag}"
        ))),
    }
}

fn push_bounded_str(out: &mut Vec<u8>, s: &str, max: usize) -> Result<(), RecorderError> {
    if s.len() > max {
        return Err(RecorderError::LimitExceeded(format!(
            "string length {} exceeds {max}",
            s.len()
        )));
    }
    push_str_raw(out, s);
    Ok(())
}

fn push_str_raw(out: &mut Vec<u8>, s: &str) {
    out.extend_from_slice(&(s.len() as u32).to_le_bytes());
    out.extend_from_slice(s.as_bytes());
}

struct HashingReader<R: Read> {
    inner: R,
    hasher: Sha256,
}

impl<R: Read> HashingReader<R> {
    fn new(inner: R) -> Self {
        Self {
            inner,
            hasher: Sha256::new(),
        }
    }

    fn read_exact_hashed(&mut self, buf: &mut [u8]) -> Result<(), RecorderError> {
        let mut offset = 0;
        while offset < buf.len() {
            match self.inner.read(&mut buf[offset..]) {
                Ok(0) => return Err(RecorderError::TruncatedStream),
                Ok(n) => offset += n,
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
                Err(e) => return Err(RecorderError::Io(e.to_string())),
            }
        }
        self.hasher.update(buf);
        Ok(())
    }

    fn read_u8_or_eof(&mut self) -> Result<Option<u8>, RecorderError> {
        let mut buf = [0u8; 1];
        loop {
            match self.inner.read(&mut buf) {
                Ok(0) => return Ok(None),
                Ok(1) => {
                    self.hasher.update(&buf);
                    return Ok(Some(buf[0]));
                }
                Ok(_) => unreachable!(),
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
                Err(e) => return Err(RecorderError::Io(e.to_string())),
            }
        }
    }

    fn read_array<const N: usize>(&mut self) -> Result<[u8; N], RecorderError> {
        let mut buf = [0u8; N];
        self.read_exact_hashed(&mut buf)?;
        Ok(buf)
    }

    fn read_array_unhashed<const N: usize>(&mut self) -> Result<[u8; N], RecorderError> {
        let mut buf = [0u8; N];
        let mut offset = 0;
        while offset < N {
            match self.inner.read(&mut buf[offset..]) {
                Ok(0) => return Err(RecorderError::TruncatedStream),
                Ok(n) => offset += n,
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
                Err(e) => return Err(RecorderError::Io(e.to_string())),
            }
        }
        Ok(buf)
    }

    fn has_trailing_byte(&mut self) -> Result<bool, RecorderError> {
        let mut buf = [0u8; 1];
        loop {
            match self.inner.read(&mut buf) {
                Ok(0) => return Ok(false),
                Ok(_) => return Ok(true),
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
                Err(e) => return Err(RecorderError::Io(e.to_string())),
            }
        }
    }

    fn read_u8(&mut self) -> Result<u8, RecorderError> {
        Ok(self.read_array::<1>()?[0])
    }

    fn read_bool(&mut self) -> Result<bool, RecorderError> {
        match self.read_u8()? {
            0 => Ok(false),
            1 => Ok(true),
            b => Err(RecorderError::CorruptData(format!(
                "invalid bool byte 0x{b:02x}"
            ))),
        }
    }

    fn read_u32(&mut self) -> Result<u32, RecorderError> {
        Ok(u32::from_le_bytes(self.read_array::<4>()?))
    }

    fn read_u64(&mut self) -> Result<u64, RecorderError> {
        Ok(u64::from_le_bytes(self.read_array::<8>()?))
    }

    fn read_i64(&mut self) -> Result<i64, RecorderError> {
        Ok(i64::from_le_bytes(self.read_array::<8>()?))
    }

    fn read_string(&mut self, max_len: usize) -> Result<String, RecorderError> {
        let len = self.read_u32()? as usize;
        if len > max_len {
            return Err(RecorderError::LimitExceeded(format!(
                "string length {len} exceeds {max_len}"
            )));
        }
        let mut bytes = vec![0u8; len];
        self.read_exact_hashed(&mut bytes)?;
        String::from_utf8(bytes)
            .map_err(|e| RecorderError::CorruptData(format!("invalid UTF-8: {e}")))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        Recorder, Recording, ReplayPolicy, Retention, ScriptHost, SnapshotRing,
        replay::{self, Options},
    };
    use hidl_compiler::{Module, Profile, compile};
    use hidl_runtime::{Heap, Value, Vm, frozen::FrozenRef, portable::PortableValue};
    use std::rc::Rc;

    /// Three ticks of [`SCRIPT`] with a state digest at every boundary, written
    /// by the version 1 of this crate.
    const V1_RUN: &str = "\
        4849444c5245433101000000060000007838365f363400000000070000006669787475726500000000000100\
        0000000000000000000000000000000000000000000000040a0000006869646c2e7374617465020000000200\
        0000000000000005400000003964363833356666646630626166653661366335373861626462306234623466\
        39306330653134336532346264343134623734633165306265643938383766340000c3b23abde66d63590772\
        712790b5544c3a128f75e653426691d56dddcef7124901010000000000000000000000000000000000000000\
        000000020a000000686f73742e636c6f636b000000000002000000000000000089baf1e93b6fdea116daa9a7\
        8f2128d1de2fae827b70dcf60e6c0ee1a5e59425010200000000000000010000000000000000000000000000\
        00040a0000006869646c2e737461746502000000020100000000000000054000000037623266613164306633\
        3136336562653866303166333636353332303335343864613534356235653038386263333233343035313336\
        6538313131653933356200003c569e13b3b6aab711c4cacb2bd072cf703a49b7243e9d0e49dc11883f1f87e9\
        01030000000000000001000000000000000000000000000000020a000000686f73742e636c6f636b00000000\
        000200000000000000006fa64a4adbbe0e97510333195c0a2808ce18e5e7867fdd7056b35388f1de2afc0104\
        0000000000000002000000000000000000000000000000040a0000006869646c2e7374617465020000000202\
        0000000000000005400000003963666534393630653037333230613430363966346235326365613835336533\
        35623061616134376431636330313862343134383762363537616232616131650000da430bad713bd9b96f2a\
        f0e605f6a599c464372c6e9b509e91477cbc1bac115c01050000000000000002000000000000000000000000\
        000000020a000000686f73742e636c6f636b0000000000020100000000000000823d9265bf3ac5bd42edd4e6\
        6831a00e61015d5a472799075a7e49f45d3d7c71010600000000000000030000000000000000000000000000\
        00040a0000006869646c2e737461746502000000020300000000000000054000000062336664383434303162\
        3637363432343231316233636331396465653436313935666364356365303564646463366638646439373732\
        3263386538383631386100006a4fc0e8a3795668d6068a131414a70eaef5d19b3027149e874488e42a647e58\
        0207000000000000006a4fc0e8a3795668d6068a131414a70eaef5d19b3027149e874488e42a647e581cec96\
        231e3345fd5f424999cc305098c6ce7001e09b20bd944d2afcae54895b";
    /// One effect with every value there was in version 1, written by it.
    const V1_VALUES: &str = "\
        4849444c5245433101000000060000007838365f363400000000070000006669787475726500010000000500\
        0000612e686f72ca978112ca1bbdcafac231b39a23dc4da786eff8147c4e72b9807785afee48bb0100000000\
        0000000000000000000000000000000000000000040a000000776f726c642e726561641700000000010102fb\
        ffffffffffffff030000008004000000000000f83f0502000000c3a906040000003233365007070000000000\
        00000801000000000000000902000000000000000a03000000000000000b04000000000000000c0500000000\
        0000000d06000000000000000e07000000000000000f010000000200000003000000100000803f0000004011\
        0100000002000000030000001204000000050000000600000007000000130200000002010000000000000000\
        14020000000201000000000000000202000000000000001501000000010000006b01001601040000006d3a3a\
        53010100000001000000010000006102090000000000000000110000803f0000803f0000803f1a832921892a\
        aff30e239b53eed3da4c5673f0e674dc6e63c3f049e6e1a5a7b20201000000000000001a832921892aaff30e\
        239b53eed3da4c5673f0e674dc6e63c3f049e6e1a5a7b24a9981ab7e184d49bc4456923d7f64ea7d48aea42c\
        12f61b451305195ec783a1";
    const SCRIPT: &str = "var at = vec3(1.0, 2.0, 3.0);\nvar trail = [];\n\
        func tick(n: int, clock: int) {\n    at = at * 1.5;\n    \
        trail.push(vec4(at.x, at.y, at.z, n));\n}\n";

    fn unhex(text: &str) -> Vec<u8> {
        let byte = |i| u8::from_str_radix(&text[i..i + 2], 16).unwrap();
        (0..text.len()).step_by(2).map(byte).collect()
    }
    fn machine(source: &str) -> Vm {
        let module = Module {
            path: "tick.hor",
            source,
        };
        let program = compile(&[module], Profile::Debug);
        assert!(program.error().is_none(), "{:?}", program.error());
        Vm::load(program).unwrap()
    }
    fn script() -> ScriptHost {
        let vm = machine(SCRIPT);
        let entry = vm.program().lookup("tick.hor", "tick").unwrap();
        ScriptHost::new(vm, entry).unwrap()
    }

    /// Counts four bytes more for each place of a handle, as it was before the collector worked in small steps. Until
    /// then a place also held an age. States of two builds are not meant to be the same, but nothing else may differ here.
    struct Counted(ScriptHost);
    impl replay::TickHost for Counted {
        type Snapshot = <ScriptHost as replay::TickHost>::Snapshot;
        fn capture(&mut self) -> Result<Self::Snapshot, String> {
            self.0.capture()
        }
        fn restore(&mut self, snapshot: &Self::Snapshot) -> Result<(), String> {
            self.0.restore(snapshot)
        }
        fn state_bytes(&self, snapshot: &Self::Snapshot) -> Vec<u8> {
            const USED: usize = 29;
            const PLACES: usize = 63;
            let mut bytes = self.0.state_bytes(snapshot);
            let number = |at: usize| u64::from_le_bytes(bytes[at..at + 8].try_into().unwrap());
            assert_eq!(number(USED), snapshot.heap().used() as u64);
            let used = number(USED) + 4 * number(PLACES);
            bytes[USED..USED + 8].copy_from_slice(&used.to_le_bytes());
            bytes
        }
        fn run_tick(&mut self, tick: u64, recorder: &Recorder) -> Result<(), String> {
            self.0.run_tick(tick, recorder)
        }
    }

    #[test]
    fn recording_v1_still_replays() {
        for text in [V1_RUN, V1_VALUES] {
            let bytes = unhex(text);
            let recording = Recording::from_bytes(&bytes).unwrap();
            assert_eq!(recording.header().format_version, 1);
            // Read, understood and written back without a change
            assert_eq!(recording.to_bytes().unwrap(), bytes);
            let copy = Recording::new(recording.header().clone(), recording.records().to_vec());
            assert_eq!(copy.unwrap(), recording);
        }
        let values = Recording::from_bytes(&unhex(V1_VALUES)).unwrap();
        assert_eq!(values.records()[0].args.len(), 23);

        // With this the heap is collected all the time, and a state says how far that is.
        if std::env::var_os("HIDL_GC_CHECK").is_some() {
            return;
        }

        // The state digests in the recording were made by the old code. The replay computes them again, so the canonical
        // state bytes are the same, except for what `Counted` says.
        let recording = Recording::from_bytes(&unhex(V1_RUN)).unwrap();
        let ring = || SnapshotRing::new(Retention::for_rate(60)).unwrap();
        let recorder = Recorder::replaying_unchecked(recording.clone(), ReplayPolicy::Strict);
        let run = replay::run(&mut Counted(script()), &recorder, &mut ring(), 0..3, Options::default());
        let summary = run.unwrap();
        assert_eq!((summary.ticks, summary.digests), (3, 4));
        assert_eq!(summary.effects, recording.len() as u64);
        let replayed = recorder.finish().unwrap();
        assert!(recording.compare(&replayed).is_match());

        // A run that goes on from an old recording may hold new values, so it
        // is written in the version that has them.
        let fork = Recorder::fork_from(Rc::new(recording), 0, 0).unwrap();
        for header in [replayed.header(), fork.timeline().header()] {
            assert_eq!(header.format_version, FORMAT_VERSION);
        }
    }

    #[test]
    fn versions_nobody_wrote_are_refused() {
        for version in [0, FORMAT_VERSION + 1] {
            let mut bytes = unhex(V1_RUN);
            bytes[MAGIC.len()..][..4].copy_from_slice(&version.to_le_bytes());
            assert_eq!(
                Recording::from_bytes(&bytes),
                Err(RecorderError::UnsupportedVersion(version))
            );
        }
    }

    fn empty_heap() -> Heap {
        Heap::with_limit(1 << 20).unwrap()
    }
    /// The lanes as bits, with the type.
    fn bits(value: &Value) -> (&'static str, Vec<u32>) {
        let (name, lanes): (_, &[f32]) = match value {
            Value::Quat(q) => ("quat", &q[..]),
            Value::Mat4(m) => ("mat4", &m[..]),
            other => panic!("{other:?}"),
        };
        (name, lanes.iter().map(|x| x.to_bits()).collect())
    }
    fn items(heap: &Heap, list: &Value) -> Vec<(&'static str, Vec<u32>)> {
        let Value::List(list) = list else {
            panic!("{list:?}")
        };
        heap.list(*list).unwrap().iter().map(bits).collect()
    }

    /// Lanes that a codec could lose: a negative zero, a subnormal, both
    /// infinities and the canonical NaN. Every lane of the matrix is different,
    /// so that its order counts.
    fn values() -> [Value; 2] {
        let mut matrix: [f32; 16] = std::array::from_fn(|i| i as f32 + 0.1);
        matrix[3] = f32::from_bits(1);
        matrix[7] = f32::NEG_INFINITY;
        matrix[12] = f32::from_bits(0x7fc0_0000);
        [
            Value::Quat(Rc::new([-0.0, f32::INFINITY, f32::from_bits(0x7fc0_0000), 0.1])),
            Value::Mat4(Rc::new(matrix)),
        ]
    }

    #[test]
    fn quat_and_mat4_survive_every_codec() {
        let mut heap = empty_heap();
        let expected = values().each_ref().map(bits);

        // Portable: what a worker is given and gives back
        for (value, expected) in values().iter().zip(&expected) {
            let (sent, frozen) = PortableValue::extract_for_worker(&mut heap, value).unwrap();
            assert!(!frozen);
            let returned = PortableValue::extract_from_worker(&mut heap, value).unwrap();
            for portable in [sent, returned] {
                let mut other = empty_heap();
                assert_eq!(&bits(&portable.into_heap(&mut other).unwrap()), expected);
            }
        }
        let encoded = |value: &Value| {
            let mut out = Vec::new();
            PortableValue::extract_from_worker(&mut empty_heap(), value)
                .unwrap()
                .encode(&mut out);
            out
        };
        let [quat, matrix] = values();
        let Value::Quat(lanes) = &quat else {
            unreachable!()
        };
        assert_ne!(encoded(&quat), encoded(&Value::Vec4(lanes.clone())));
        assert_eq!(encoded(&matrix), encoded(&values()[1]));

        // Frozen: alone, inside a list, and from a portable value
        for (value, expected) in values().iter().zip(&expected) {
            let from_heap = FrozenRef::freeze_value(&heap, value).unwrap();
            let portable = PortableValue::extract_from_worker(&mut heap, value).unwrap();
            let from_portable = FrozenRef::freeze_portable(&portable).unwrap();
            let mut encodings = [vec![], vec![]];
            for (frozen, out) in [from_heap, from_portable].iter().zip(&mut encodings) {
                assert_eq!(&bits(&frozen.thaw(&mut heap).unwrap()), expected);
                frozen.encode(out);
            }
            assert_eq!(encodings[0], encodings[1]);
        }
        let list = Value::List(heap.list_from(values().to_vec()).unwrap());
        let frozen = FrozenRef::freeze_value(&heap, &list).unwrap();
        for (i, expected) in expected.iter().enumerate() {
            let item = frozen.get_value(i, &mut heap).unwrap().unwrap();
            assert_eq!(&bits(&item), expected);
        }
        let thawed = frozen.thaw(&mut heap).unwrap();
        assert_eq!(items(&heap, &thawed), expected);

        // Snapshot
        let saved = heap.snapshot();
        let Value::List(handle) = list else {
            unreachable!()
        };
        let [quat, matrix] = values();
        heap.list_set(handle, 0, matrix).unwrap();
        heap.list_set(handle, 1, quat).unwrap();
        assert_ne!(heap.snapshot().to_bytes(), saved.to_bytes());
        heap.restore(&saved).unwrap();
        assert_eq!(items(&heap, &list), expected);
        assert_eq!(heap.snapshot().to_bytes(), saved.to_bytes());

        // Checkpoint: in a global and in a list
        let mut vm = machine(
            "var q = quat(-0.0, 1.0, 2.0, 3.0);\n\
             var all: list<dynamic> = [mat4.trs(vec3(1.0, 2.0, 3.0), quat.identity, vec3(4.0, 5.0, 6.0))];\n\
             func step() { q = q * q; all.push(q); }\n\
             func read() => [q, all[0]];\n",
        );
        let call = |vm: &mut Vm, name: &str| {
            let id = vm.program().lookup("tick.hor", name).unwrap();
            let result = vm.call(id, &[]).unwrap();
            // Nobody else has the list, so it is only there until the tick is over.
            let found = match &result {
                Value::List(_) => items(vm.heap(), &result),
                _ => vec![],
            };
            vm.finish_tick().unwrap();
            found
        };
        let read = |vm: &mut Vm| call(vm, "read");
        vm.initialize().unwrap();
        vm.finish_tick().unwrap();
        let saved = vm.checkpoint().unwrap();
        call(&mut vm, "step");
        let stepped = vm.checkpoint().unwrap().to_bytes();
        assert!(stepped != saved.to_bytes());
        let after = read(&mut vm);
        let mut copy = saved.restore().unwrap();
        vm.restore(&saved).unwrap();
        for vm in [&mut vm, &mut copy] {
            assert!(vm.checkpoint().unwrap().to_bytes() == saved.to_bytes());
            call(vm, "step");
            assert!(vm.checkpoint().unwrap().to_bytes() == stepped);
            assert_eq!(read(vm), after);
            vm.restore(&saved).unwrap();
            let before = read(vm);
            assert_eq!(before[0].1, [-0.0f32, 1.0, 2.0, 3.0].map(f32::to_bits));
            assert_eq!((before[0].0, before[1].0), ("quat", "mat4"));
            assert_ne!(before[0], after[0]);
            assert_eq!(before[1], after[1]);
        }

        // Recorder: through the bytes of a recording and back into a heap
        let recorded = values().map(|v| RecordedValue::from_vm(&heap, &v).unwrap());
        let recorder = Recorder::recording(RecordingHeader::current("test"));
        let result = recorded[1].clone();
        recorder
            .record_external("world.read", recorded.to_vec(), || Ok(result))
            .unwrap()
            .unwrap();
        let recording = recorder.finish().unwrap();
        let bytes = recording.to_bytes().unwrap();
        let read = Recording::from_bytes(&bytes).unwrap();
        assert_eq!(read.header().format_version, 2);
        assert_eq!(read, recording);
        assert_eq!(read.to_bytes().unwrap(), bytes);
        let record = &read.records()[0];
        assert_eq!(record.args, recorded);
        assert_eq!(record.outcome, EffectOutcome::Value(recorded[1].clone()));
        let mut other = empty_heap();
        for (value, expected) in record.args.iter().zip(&expected) {
            assert_eq!(&bits(&value.to_vm(&mut other).unwrap()), expected);
        }
    }
}
