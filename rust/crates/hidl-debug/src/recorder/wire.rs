//! Canonical binary wire format (`HIDLREC1` v1) for buffered and streaming recordings.
//!
//! Every frame is little-endian, length-prefixed, and bounded. A rolling SHA-256
//! chain hash links every [`EffectRecord`] to all preceding records, and the
//! stream footer carries both the final chain hash and a SHA-256 digest of the
//! entire byte stream for tamper and truncation detection.
use super::{
    EffectKind, EffectOutcome, EffectRecord, RecordedError, RecordedValue, RecorderError,
    RecordingHeader,
    hash::{Sha256, normalize_commit_hash},
    value::{MAX_TEXT_BYTES, MAX_VALUE_DEPTH, MAX_VALUE_NODES},
};
use std::{
    collections::BTreeMap,
    io::{Read, Write},
};

const MAGIC: &[u8; 8] = b"HIDLREC1";
const FORMAT_VERSION: u32 = 1;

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
    if header.format_version != FORMAT_VERSION {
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
    if format_version != FORMAT_VERSION {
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
