//! Packed typed `Buffer<T>` with **`O(1)` zero-copy handle transfer** across
//! thread boundaries (C2).
//!
//! Ownership moves strictly by swapping out the backing `Vec<u8>` header
//! (`(ptr, len, cap)`) — zero byte copies for a `64*64` or `1,000,000`-byte buffer.
//! Accessing a buffer after it has been moved out traps cleanly.

use crate::{Trap, Value};

/// Element type for packed zero-copy movable `Buffer<T>` values.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum BufferElem {
    U8,
    Int,
    F32,
    F64,
}

impl BufferElem {
    pub const fn stride(self) -> usize {
        match self {
            Self::U8 => 1,
            Self::F32 => 4,
            Self::Int | Self::F64 => 8,
        }
    }
}

#[cfg(feature = "vm")]
impl From<hidl_compiler::mir::BufferElem> for BufferElem {
    fn from(e: hidl_compiler::mir::BufferElem) -> Self {
        match e {
            hidl_compiler::mir::BufferElem::U8 => Self::U8,
            hidl_compiler::mir::BufferElem::Int => Self::Int,
            hidl_compiler::mir::BufferElem::F32 => Self::F32,
            hidl_compiler::mir::BufferElem::F64 => Self::F64,
        }
    }
}

/// Uniquely owned contiguous byte storage for a packed typed `Buffer<T>`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BufferData {
    pub elem: BufferElem,
    pub bytes: Vec<u8>,
}

impl BufferData {
    pub fn new(elem: BufferElem, len: usize) -> Result<Self, Trap> {
        let byte_len = len.checked_mul(elem.stride()).ok_or(Trap::HeapLimit)?;
        let mut bytes = Vec::new();
        bytes.try_reserve_exact(byte_len)?;
        bytes.resize(byte_len, 0);
        Ok(Self { elem, bytes })
    }

    /// Logical element count (`buf.len`).
    #[inline]
    pub fn len(&self) -> usize {
        self.bytes.len() / self.elem.stride()
    }

    #[inline]
    pub fn is_empty(&self) -> bool {
        self.bytes.is_empty()
    }

    /// Underlying buffer allocation address for host/test assertions proving
    /// `O(1)` zero-copy move across threads. Never exposed to scripts (I13).
    #[inline]
    pub fn ptr_id(&self) -> usize {
        self.bytes.as_ptr() as usize
    }

    /// Raw read-only byte slice backing this packed buffer.
    #[inline]
    pub fn as_bytes(&self) -> &[u8] {
        &self.bytes
    }

    /// Raw mutable byte slice backing this packed buffer.
    #[inline]
    pub fn as_bytes_mut(&mut self) -> &mut [u8] {
        &mut self.bytes
    }

    /// Raw `(ptr, element_len)` view for native Cranelift JIT/AOT kernels.
    #[inline]
    pub fn raw_ptr_len(&self) -> (*const u8, usize) {
        (self.bytes.as_ptr(), self.len())
    }

    /// Raw mutable `(ptr, element_len)` view for native Cranelift JIT/AOT kernels.
    #[inline]
    pub fn raw_mut_ptr_len(&mut self) -> (*mut u8, usize) {
        let len = self.len();
        (self.bytes.as_mut_ptr(), len)
    }

    /// Fast typed `f32` read without `Value` boxing.
    #[inline]
    pub fn get_f32(&self, index: usize) -> Result<f32, Trap> {
        if self.elem != BufferElem::F32 {
            return Err(Trap::ExpectedReference);
        }
        let start = index.checked_mul(4).ok_or(Trap::OutOfBounds)?;
        let slice = self.bytes.get(start..start + 4).ok_or(Trap::OutOfBounds)?;
        Ok(f32::from_le_bytes([slice[0], slice[1], slice[2], slice[3]]))
    }

    /// Fast typed `f32` store with canonical positive quiet NaN.
    #[inline]
    pub fn set_f32(&mut self, index: usize, value: f32) -> Result<(), Trap> {
        if self.elem != BufferElem::F32 {
            return Err(Trap::ExpectedReference);
        }
        let start = index.checked_mul(4).ok_or(Trap::OutOfBounds)?;
        let slice = self
            .bytes
            .get_mut(start..start + 4)
            .ok_or(Trap::OutOfBounds)?;
        let canon = crate::canonical_f32(value);
        slice.copy_from_slice(&canon.to_le_bytes());
        Ok(())
    }

    /// Fast typed `i64` read without `Value` boxing.
    #[inline]
    pub fn get_i64(&self, index: usize) -> Result<i64, Trap> {
        if self.elem != BufferElem::Int {
            return Err(Trap::ExpectedReference);
        }
        let start = index.checked_mul(8).ok_or(Trap::OutOfBounds)?;
        let slice = self.bytes.get(start..start + 8).ok_or(Trap::OutOfBounds)?;
        Ok(i64::from_le_bytes(slice.try_into().unwrap()))
    }

    /// Fast typed `i64` store without `Value` boxing.
    #[inline]
    pub fn set_i64(&mut self, index: usize, value: i64) -> Result<(), Trap> {
        if self.elem != BufferElem::Int {
            return Err(Trap::ExpectedReference);
        }
        let start = index.checked_mul(8).ok_or(Trap::OutOfBounds)?;
        let slice = self
            .bytes
            .get_mut(start..start + 8)
            .ok_or(Trap::OutOfBounds)?;
        slice.copy_from_slice(&value.to_le_bytes());
        Ok(())
    }

    /// Fast typed `f64` read without `Value` boxing.
    #[inline]
    pub fn get_f64(&self, index: usize) -> Result<f64, Trap> {
        if self.elem != BufferElem::F64 {
            return Err(Trap::ExpectedReference);
        }
        let start = index.checked_mul(8).ok_or(Trap::OutOfBounds)?;
        let slice = self.bytes.get(start..start + 8).ok_or(Trap::OutOfBounds)?;
        Ok(f64::from_le_bytes(slice.try_into().unwrap()))
    }

    /// Fast typed `f64` store with canonical positive quiet NaN.
    #[inline]
    pub fn set_f64(&mut self, index: usize, value: f64) -> Result<(), Trap> {
        if self.elem != BufferElem::F64 {
            return Err(Trap::ExpectedReference);
        }
        let start = index.checked_mul(8).ok_or(Trap::OutOfBounds)?;
        let slice = self
            .bytes
            .get_mut(start..start + 8)
            .ok_or(Trap::OutOfBounds)?;
        let canon = crate::canonical_f64(value);
        slice.copy_from_slice(&canon.to_le_bytes());
        Ok(())
    }

    pub fn get(&self, index: usize) -> Result<Value, Trap> {
        let stride = self.elem.stride();
        let start = index.checked_mul(stride).ok_or(Trap::OutOfBounds)?;
        let slice = self
            .bytes
            .get(start..start + stride)
            .ok_or(Trap::OutOfBounds)?;
        Ok(match self.elem {
            BufferElem::U8 => Value::Int(i64::from(slice[0])),
            BufferElem::Int => Value::Int(i64::from_le_bytes(slice.try_into().unwrap())),
            BufferElem::F32 => Value::F32(f32::from_le_bytes(slice.try_into().unwrap())),
            BufferElem::F64 => Value::F64(f64::from_le_bytes(slice.try_into().unwrap())),
        })
    }

    pub fn set(&mut self, index: usize, value: &Value) -> Result<(), Trap> {
        let stride = self.elem.stride();
        let start = index.checked_mul(stride).ok_or(Trap::OutOfBounds)?;
        let slice = self
            .bytes
            .get_mut(start..start + stride)
            .ok_or(Trap::OutOfBounds)?;
        match self.elem {
            BufferElem::U8 => {
                let b = match *value {
                    Value::Int(i) => (i & 0xff) as u8,
                    Value::F32(f) => f as u8,
                    Value::F64(f) => f as u8,
                    _ => return Err(Trap::ExpectedReference),
                };
                slice[0] = b;
            }
            BufferElem::Int => {
                let i = match *value {
                    Value::Int(i) => i,
                    Value::F32(f) => f as i64,
                    Value::F64(f) => f as i64,
                    _ => return Err(Trap::ExpectedReference),
                };
                slice.copy_from_slice(&i.to_le_bytes());
            }
            BufferElem::F32 => {
                let f = match *value {
                    Value::F32(f) => f,
                    Value::F64(f) => crate::value::narrow(f),
                    Value::Int(i) => i as f32,
                    _ => return Err(Trap::ExpectedReference),
                };
                slice.copy_from_slice(&f.to_le_bytes());
            }
            BufferElem::F64 => {
                let f = match *value {
                    Value::F64(f) => f,
                    Value::F32(f) => crate::value::widen(f),
                    Value::Int(i) => i as f64,
                    _ => return Err(Trap::ExpectedReference),
                };
                slice.copy_from_slice(&f.to_le_bytes());
            }
        }
        Ok(())
    }

    /// Canonical byte encoding for snapshots & replay hashing.
    pub fn encode(&self, out: &mut Vec<u8>) {
        out.push(match self.elem {
            BufferElem::U8 => 1,
            BufferElem::Int => 2,
            BufferElem::F32 => 3,
            BufferElem::F64 => 4,
        });
        out.extend((self.bytes.len() as u64).to_le_bytes());
        out.extend(&self.bytes);
    }
}

/// Slot inside the heap's buffer slab: uniquely owned `Live` buffer or `Moved`
/// tombstone left behind after an `O(1)` transfer to/from a worker isolate.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BufferSlot {
    Live(BufferData),
    Moved,
}

impl BufferSlot {
    pub fn live(&self) -> Result<&BufferData, Trap> {
        match self {
            Self::Live(data) => Ok(data),
            Self::Moved => Err(Trap::StaleHandle),
        }
    }

    pub fn live_mut(&mut self) -> Result<&mut BufferData, Trap> {
        match self {
            Self::Live(data) => Ok(data),
            Self::Moved => Err(Trap::StaleHandle),
        }
    }

    /// Move ownership out in `O(1)` time (zero bytes copied!).
    pub fn take(&mut self) -> Result<BufferData, Trap> {
        match std::mem::replace(self, Self::Moved) {
            Self::Live(data) => Ok(data),
            Self::Moved => Err(Trap::StaleHandle),
        }
    }
}
