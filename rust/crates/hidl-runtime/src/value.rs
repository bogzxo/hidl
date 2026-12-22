use crate::{Text, arena::Handle};
use std::rc::Rc;

// Type witnesses for opaque table references. Only the arena constructs handles.
macro_rules! kinds {
    ($($name:ident),*) => {
        $(
            #[derive(Clone, Copy, Debug, Eq, PartialEq)]
            pub enum $name {}
        )*

        #[derive(Clone, Copy, Debug, Eq, PartialEq)]
        pub(crate) enum Kind { $($name),* }

        $(impl From<Handle<$name>> for Value {
            fn from(handle: Handle<$name>) -> Self { Self::$name(handle) }
        })*

        /// Runtime register. Equality here compares references by identity
        /// and floats by IEEE equality. Replay compares snapshot bytes instead.
        ///
        /// `repr(u8)` fixes the layout (a tag byte, then the payload at its
        /// natural alignment), which compiled code reads and writes in place.
        #[derive(Clone, Debug, PartialEq)]
        #[repr(u8)]
        pub enum Value {
            Null,
            Bool(bool),
            Int(i64),
            F32(f32),
            F64(f64),
            Text(Text),
            Motion(Text),
            Frames(i64),
            Px(f64),
            Pt(f64),
            Em(f64),
            Percent(f64),
            Degrees(f64),
            Milliseconds(f64),
            Seconds(f64),
            Tuple(Handle<List>),
            Version([u32;3]),
            Vec2([f32; 2]),
            Vec3([f32; 3]),
            Vec4(Rc<[f32; 4]>),
            $($name(Handle<$name>),)*
            // After the handles, so that no earlier tag moves.
            /// A rotation: `x, y, z, w`.
            Quat(Rc<[f32; 4]>),
            /// Four columns of four lanes.
            Mat4(Rc<[f32; 16]>),
        }

        impl Value {
            /// The lanes of a vector. A `quat` and a `mat4` are not vectors:
            /// nothing that works on any vector may take them for one.
            pub fn lanes(&self)->Option<&[f32]> {
                match self{
                    Self::Vec2(v)=>Some(v),Self::Vec3(v)=>Some(v),Self::Vec4(v)=>Some(v.as_ref()),_=>None
                }
            }
            /// Whether this value holds a heap handle that requires generation validation.
            #[inline]
            pub fn is_reference(&self) -> bool {
                self.reference().is_some()
            }
            #[inline]
            pub(crate) fn reference(&self) -> Option<(Kind, crate::arena::Key)> {
                match self {
                    Self::Tuple(h)=>Some((Kind::List,h.key)),
                    $(Self::$name(h) => Some((Kind::$name, h.key)),)*
                    _ => None,
                }
            }
        }
    };
}

kinds!(
    Object, Map, List, Cell, Closure, Coroutine, Frozen, Buffer, Task
);

const _: () = assert!(size_of::<Value>() == 16);

impl Value {
    /// Logical bytes beyond the register, conservatively charged per stored copy.
    #[inline]
    pub(crate) fn extra(&self) -> usize {
        match self {
            Self::Text(t) | Self::Motion(t) => {
                t.as_str().len() + size_of::<String>() + 2 * size_of::<usize>()
            }
            Self::Vec4(_) | Self::Quat(_) => size_of::<[f32; 4]>() + 2 * size_of::<usize>(),
            Self::Mat4(_) => size_of::<[f32; 16]>() + 2 * size_of::<usize>(),
            _ => 0,
        }
    }
}

/// The one NaN a script can observe. Works on the bits: an optimizer may treat
/// every NaN as equal and drop a `v.is_nan()` select, which would keep the
/// negative NaN that x86 makes from `0.0 / 0.0` or `sqrt(-1.0)`.
#[inline(always)]
pub fn canonical_f64(v: f64) -> f64 {
    let bits = v.to_bits();
    f64::from_bits(if bits << 1 > 0xffe0_0000_0000_0000 {
        0x7ff8_0000_0000_0000
    } else {
        bits
    })
}
/// A cast between the float widths, which yields the one NaN like arithmetic.
#[inline]
pub(crate) fn narrow(x: f64) -> f32 {
    canonical_f32(x as f32)
}
#[inline]
pub(crate) fn widen(x: f32) -> f64 {
    canonical_f64(f64::from(x))
}

/// [`canonical_f64`] at the narrow width.
#[inline(always)]
pub fn canonical_f32(v: f32) -> f32 {
    let bits = v.to_bits();
    f32::from_bits(if bits << 1 > 0xff00_0000 {
        0x7fc0_0000
    } else {
        bits
    })
}
