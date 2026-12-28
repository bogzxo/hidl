#![doc = include_str!("../../../../../docs/agent/language/mir.md")]
mod builder;
mod lower;
mod renew;
pub mod opt;
mod text;
mod verify;

pub use crate::bytecode::Profile;
pub use crate::types::Unit;
pub use builder::Builder;
pub(crate) use lower::{all_errors, gives, gives_nothing, lower_symbols};
pub(crate) use lower::lower_with_buttons;
pub use lower::{LowerError, lower};
pub use renew::Renewal;
pub(crate) use renew::{Constructor, Had, Part, PartKind};
pub use opt::{Pass, PassReport, optimize};
pub use text::{ParseError, parse, print};
pub use verify::{VerifyError, verify};

/// Stable shape identifier indexing `Module::records`.
pub type ShapeId = u32;
/// Stable host function identifier indexing `Module::host_functions`.
pub type HostFnId = u32;
/// Inline-cache slot identifier for dynamic property lookup sites.
pub type IcSlot = u32;

use cranelift_entity::{PrimaryMap, entity_impl};
use hidl_syntax::Span;
use smallvec::SmallVec;

macro_rules! id {
    ($name:ident,$prefix:literal) => {
        #[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
        pub struct $name(pub u32);
        entity_impl!($name, $prefix);
    };
}
id!(FnId, "f");
id!(Block, "b");
id!(Inst, "i");
id!(Value, "v");
id!(Var, "x");
id!(Cell, "c");
id!(Global, "g");
id!(Source, "s");

pub type Args = SmallVec<[Value; 3]>;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Element {
    Measure(Unit),
    Motion,
    Record(u32),
    U8,
    Int,
    Text,
    Bool,
    F32,
    F64,
    /// Only `list<T>` in a `typing: checked` or `strict` file has these.
    Vec2,
    Vec3,
    Vec4,
    Quat,
    Mat4,
    /// Instances of a sealed class, or null.
    Class(u32),
    /// Cases of an enum or union, or null. A `map<text, T>` has them too.
    Enum(u32),
    /// Only `map<text, T>` has it, for every `T` that is none of the others. What is in there is checked where it
    /// is used, as with a `dynamic`.
    Any,
}
impl Element {
    pub fn ty(self) -> Type {
        match self {
            Self::Vec2 => Type::Vec2,
            Self::Vec3 => Type::Vec3,
            Self::Vec4 => Type::Vec4,
            Self::Quat => Type::Quat,
            Self::Mat4 => Type::Mat4,
            Self::Class(id) => Type::Class(id),
            Self::Enum(id) => Type::Enum(id),
            Self::Record(id) => Type::Record(id),
            Self::U8 | Self::Int => Type::Int,
            Self::Text => Type::Str,
            Self::Bool => Type::Bool,
            Self::F32 => Type::F32,
            Self::F64 => Type::F64,
            Self::Motion => Type::Motion,
            Self::Measure(u) => Type::Measure(u),
            Self::Any => Type::Dynamic,
        }
    }
    pub fn parse(name: &str) -> Option<Self> {
        Some(match name {
            "u8" | "byte" => Self::U8,
            "int" => Self::Int,
            "text" | "str" => Self::Text,
            "bool" => Self::Bool,
            "f32" => Self::F32,
            "float" | "f64" | "number" => Self::F64,
            "motion" => Self::Motion,
            _ => Self::Measure(Unit::parse(name)?),
        })
    }
    /// The element a list of `ty` values has. `u8` is spelled out in the
    /// source, so a plain integer always means `int`.
    pub fn of(ty: Type) -> Option<Self> {
        Some(match ty {
            Type::Record(id) => Self::Record(id),
            Type::Int => Self::Int,
            Type::Str => Self::Text,
            Type::Bool => Self::Bool,
            Type::F32 => Self::F32,
            Type::F64 => Self::F64,
            Type::Motion => Self::Motion,
            Type::Measure(u) => Self::Measure(u),
            Type::Vec2 => Self::Vec2,
            Type::Vec3 => Self::Vec3,
            Type::Vec4 => Self::Vec4,
            Type::Quat => Self::Quat,
            Type::Mat4 => Self::Mat4,
            Type::Class(id) => Self::Class(id),
            Type::Enum(id) => Self::Enum(id),
            _ => return None,
        })
    }
    pub fn to_buffer_elem(self) -> Option<BufferElem> {
        match self {
            Self::U8 => Some(BufferElem::U8),
            Self::Int => Some(BufferElem::Int),
            Self::F32 => Some(BufferElem::F32),
            Self::F64 => Some(BufferElem::F64),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Type {
    Product(u32),
    Measure(Unit),
    Motion,
    Tuple,
    Record(u32),
    Unit,
    Null,
    Bool,
    Int,
    F32,
    F64,
    Vec2,
    Vec3,
    Vec4,
    /// A rotation: `x, y, z, w` as `f32`. Not a vector, so it has its own
    /// arithmetic and never stands in for a `vec4`.
    Quat,
    /// Four columns of four `f32` lanes.
    Mat4,
    Class(u32),
    Enum(u32),
    Buffer(Element),
    Task,
    Frozen,
    Str,
    Version,
    List(Element),
    Map(Element),
    Dynamic,
    Func(FnId),
    Cell(Cell),
}

impl Type {
    #[inline]
    pub fn number(self) -> bool {
        matches!(self, Self::Int | Self::F32 | Self::F64)
    }
    #[inline]
    pub fn is_vec(self) -> bool {
        matches!(self, Self::Vec2 | Self::Vec3 | Self::Vec4)
    }
    #[inline]
    pub fn vec_lanes(self) -> Option<u8> {
        match self {
            Self::Vec2 => Some(2),
            Self::Vec3 => Some(3),
            Self::Vec4 => Some(4),
            _ => None,
        }
    }
    /// A rotation or a matrix.
    #[inline]
    pub fn spatial(self) -> bool {
        matches!(self, Self::Quat | Self::Mat4)
    }
    #[inline]
    pub fn public(self) -> bool {
        !matches!(self, Self::Unit | Self::Cell(_))
    }
}

/// Fixed-slot class layout metadata produced by MIR lowering and exposed on `Program`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClassLayout {
    pub id: u32,
    pub name: String,
    pub fields: Vec<(String, Type)>,
    pub methods: Vec<(String, FnId)>,
    pub sealed: bool,
    /// The class it builds on. Its own fields and methods stand behind those of that one.
    pub base: Option<u32>,
}

/// What the fields of a component or a class are declared to hold, where its objects don't say so themselves. That goes for
/// all fields of a component, and in a class for one that can have anything in its place, such as an `f32?`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Declared {
    /// As [`Op::MadeAs`] gives it.
    pub kind: i64,
    pub fields: Vec<DeclaredField>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeclaredField {
    pub name: String,
    pub ty: Type,
    /// `null` fits as well.
    pub or_null: bool,
}

/// Variant metadata for an integer-tagged `enum` or `union`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EnumVariantLayout {
    pub name: String,
    pub tag: u32,
    pub identity: String,
    pub payload_types: Vec<Type>,
}

/// The function whose default values the one with this name works out.
pub fn filled(name: &str) -> Option<&str> {
    let name = name.strip_prefix("<given:").or_else(|| name.strip_prefix("<ask:"))?;
    name.split(':').next()
}

impl Module {
    /// Whether a function only leads to others and no script has written it. It works out default values, starts an
    /// `async func`, calls the hooks of a variable or lets a `once func` run again.
    pub fn only_leads(&self, id: FnId) -> bool {
        let name = &self.functions[id].name;
        let of_object = [crate::bytecode::CHANGE, crate::bytecode::RESET];
        filled(name).is_some() || of_object.iter().any(|start| name.starts_with(start)) || self.starts.contains_key(&id)
    }
}

/// Integer-tagged `enum` / `union` layout metadata exposed on `Module` and `Program`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EnumLayout {
    pub id: u32,
    pub name: String,
    pub variants: Vec<EnumVariantLayout>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SourceData {
    pub path: String,
    pub text: String,
}
impl SourceData {
    /// The line that a place is in, the first of which is 1. Of a script that was made of a layout it is the one of the layout.
    pub fn line_of(&self, at: usize) -> usize {
        let line = |text: &str, at: usize| 1 + text.as_bytes()[..at.min(text.len())].iter().filter(|&&byte| byte == b'\n').count();
        match crate::layouts::is_made(&self.text).then(|| crate::layouts::home(&self.text)).flatten() {
            Some(home) => line(&home.text, home.span(Span { start: at, end: at }).start),
            None => line(&self.text, at),
        }
    }
    /// What stands in a line, the first of which is 1, without the blanks around it.
    pub fn line(&self, line: usize) -> Option<Span> {
        if let Some(home) = crate::layouts::is_made(&self.text).then(|| crate::layouts::home(&self.text)).flatten() {
            return home.line(line);
        }
        let mut start = 0;
        for (at, text) in self.text.split_inclusive('\n').enumerate() {
            if at + 1 == line {
                let start = start + (text.len() - text.trim_start().len());
                return Some(Span { start, end: start + text.trim().len() });
            }
            start += text.len();
        }
        None
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Storage {
    pub owner: FnId,
    pub ty: Type,
    pub mutable: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Module {
    /// Ordered fields of a typed tuple, interned in declaration order.
    pub products: Vec<Vec<Type>>,
    /// What the traps say that have a sentence of their own, [`TrapKind::Said`].
    pub sentences: Vec<String>,
    /// Empty selects the standalone P/K alphabet.
    pub motion_buttons: Vec<String>,
    /// Module-qualified names in deterministic declaration order.
    pub records: Vec<String>,
    /// Fixed-slot class layouts in deterministic declaration order.
    pub classes: Vec<ClassLayout>,
    /// In the order of [`Declared::kind`].
    pub declared: Vec<Declared>,
    /// Integer-tagged enum/union layouts in deterministic declaration order.
    pub enums: Vec<EnumLayout>,
    /// Host function names referenced by `Op::CallHost` for native ABI lowering.
    pub host_functions: Vec<String>,
    pub files: PrimaryMap<Source, SourceData>,
    pub cells: PrimaryMap<Cell, Storage>,
    pub globals: PrimaryMap<Global, Storage>,
    pub functions: PrimaryMap<FnId, Function>,
    /// Each file initializer runs once in the resolver's dependency order.
    pub initializers: Vec<FnId>,
    /// Functions and lambdas declared with the `thread` modifier (dispatch to worker pool).
    pub thread_functions: Vec<FnId>,
    /// Functions that do a part of what another one does, and use its cells.
    pub twins: std::collections::BTreeMap<FnId, FnId>,
    /// For each `async func` the one that has what is written there. The function that calls get only starts that as a task.
    pub starts: std::collections::BTreeMap<FnId, FnId>,
    /// Those of [`Self::starts`] that need no task where the caller waits for them right away.
    pub in_place: std::collections::BTreeSet<FnId>,
    /// For a function with default values one that takes fewer, for each number of them. It works out the rest.
    pub shorter: std::collections::BTreeMap<FnId, Vec<FnId>>,
}
impl Module {
    /// What a call of `id` with so many values runs, which is `id` itself if none are missing.
    pub fn called_with(&self, id: FnId, count: usize) -> FnId {
        if self.functions.get(id).is_none_or(|f| f.params.len() == count) {
            return id;
        }
        let takes = |&&one: &&FnId| self.functions[one].params.len() == count;
        self.shorter.get(&id).and_then(|all| all.iter().find(takes)).copied().unwrap_or(id)
    }
    /// What this field of an object is declared to hold, if [`Self::declared`] has it. `kind` is what the object was made as.
    pub fn declared_field(&self, kind: i64, name: &str) -> Option<&DeclaredField> {
        let at = self.declared.binary_search_by_key(&kind, |of| of.kind).ok()?;
        self.declared[at].fields.iter().find(|field| field.name == name)
    }
    /// A class and those below it, up to the one that builds on nothing.
    pub fn line(&self, class: u32) -> impl Iterator<Item = u32> + '_ {
        let below = |&id: &u32| self.classes.get(id as usize)?.base;
        // The compiler refuses circles, and a file with one doesn't hang.
        std::iter::successors(Some(class), below).take(self.classes.len().max(1))
    }
    /// The class that this one builds on.
    pub fn base_of(&self, class: u32) -> Option<u32> {
        self.line(class).nth(1)
    }
    /// Whether an object of one class is one of the other too.
    pub fn is_a(&self, class: u32, base: u32) -> bool {
        class == base || self.line(class).any(|id| id == base)
    }
    /// Whether other classes build on this one.
    pub fn is_base(&self, class: u32) -> bool {
        self.classes.iter().any(|other| other.base == Some(class))
    }
    /// What the classes that build on this one have in the place of one of its methods.
    pub fn replacements(&self, class: u32, method: usize) -> impl Iterator<Item = FnId> + '_ {
        let own = self.classes.get(class as usize).and_then(|class| class.methods.get(method));
        let above = self.classes.iter().filter(move |other| other.id != class && self.is_a(other.id, class));
        let methods = above.flat_map(|other| &other.methods);
        methods.filter(move |(name, id)| own.is_some_and(|(own, was)| name == own && id != was)).map(|&(_, id)| id)
    }
    /// How a script writes a type, for messages.
    pub fn spelled(&self, ty: Type) -> String {
        match ty {
            Type::Str => "text".into(),
            Type::F64 => "float".into(),
            Type::Bool => "bool".into(),
            Type::Int => "int".into(),
            Type::F32 => "f32".into(),
            Type::Null => "null".into(),
            Type::Vec2 => "vec2".into(),
            Type::Vec3 => "vec3".into(),
            Type::Vec4 => "vec4".into(),
            Type::Quat => "quat".into(),
            Type::Mat4 => "mat4".into(),
            Type::Dynamic => "dynamic".into(),
            Type::Motion => "motion".into(),
            Type::Measure(unit) => match unit {
                Unit::Deg => "angle".into(),
                Unit::Frames => "frames".into(),
                Unit::Percent => "percent".into(),
                unit if unit.time() => "duration".into(),
                _ => "length".into(),
            },
            Type::Class(id) => self.classes[id as usize].name.clone(),
            Type::Enum(id) => self.enums[id as usize].name.clone(),
            Type::Record(id) => {
                let name = &self.records[id as usize];
                name.rsplit([':', '.', '/']).next().unwrap_or(name).into()
            }
            Type::List(Element::U8) => "list<u8>".into(),
            Type::List(el) => format!("list<{}>", self.spelled(el.ty())),
            Type::Map(Element::U8) => "map<text, u8>".into(),
            Type::Map(el) => format!("map<text, {}>", self.spelled(el.ty())),
            Type::Buffer(Element::U8) => "Buffer<u8>".into(),
            Type::Buffer(el) => format!("Buffer<{}>", self.spelled(el.ty())),
            Type::Task => "Task".into(),
            Type::Tuple => "tuple".into(),
            Type::Product(id) => {
                let items = self.products[id as usize].iter();
                let items: Vec<_> = items.map(|&ty| self.spelled(ty)).collect();
                format!("({})", items.join(", "))
            }
            Type::Func(_) => "a function".into(),
            Type::Unit => "nothing".into(),
            _ => "a value of another type".into(),
        }
    }
    pub fn invalid_motion<'a>(&self, text: &'a str) -> Option<&'a str> {
        if self.motion_buttons.is_empty() {
            crate::types::invalid_motion(text, &["P", "K"])
        } else {
            crate::types::invalid_motion(text, &self.motion_buttons)
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Function {
    pub name: String,
    pub source: Source,
    pub span: Span,
    pub parent: Option<FnId>,
    pub params: Vec<Type>,
    pub captures: Vec<Cell>,
    pub result: Type,
    pub blocks: PrimaryMap<Block, BlockData>,
    pub insts: PrimaryMap<Inst, InstData>,
    pub values: PrimaryMap<Value, ValueData>,
}

impl Function {
    pub fn new(name: impl Into<String>, source: Source, span: Span) -> Self {
        Self {
            name: name.into(),
            source,
            span,
            parent: None,
            params: vec![],
            captures: vec![],
            result: Type::Unit,
            blocks: PrimaryMap::new(),
            insts: PrimaryMap::new(),
            values: PrimaryMap::new(),
        }
    }
    /// Whether the instruction right behind the one that gives `value` waits for it.
    pub fn is_awaited(&self, value: Value) -> bool {
        let Def::Inst(made) = self.values[value].def else { return false };
        let next = self.blocks.values().find_map(|block| {
            let at = block.insts.iter().position(|&inst| inst == made)?;
            Some(block.insts.get(at + 1))
        });
        let next = next.flatten().map(|&next| &self.insts[next]);
        next.is_some_and(|next| next.op == Op::Yield && next.args[0] == value)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct BlockData {
    pub params: Vec<Value>,
    pub insts: Vec<Inst>,
    pub end: Option<Terminator>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Def {
    Param(Block, u32),
    Inst(Inst),
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ValueData {
    pub ty: Type,
    pub def: Def,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Effects(pub u8);
impl Effects {
    pub const PURE: Self = Self(0);
    pub const READ: Self = Self(1);
    pub const WRITE: Self = Self(2);
    pub const CALL: Self = Self(4);
    pub const TRAP: Self = Self(8);
    pub fn contains(self, other: Self) -> bool {
        self.0 & other.0 == other.0
    }
}
impl std::ops::BitOr for Effects {
    type Output = Self;
    fn bitor(self, rhs: Self) -> Self {
        Self(self.0 | rhs.0)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Binary {
    Add,
    Sub,
    Mul,
    Div,
    Rem,
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
}

impl Binary {
    pub fn comparison(self) -> bool {
        matches!(
            self,
            Self::Eq | Self::Ne | Self::Lt | Self::Le | Self::Gt | Self::Ge
        )
    }
    /// I8 signed arithmetic. ZeroDivisor represents V001 at the instruction span.
    #[inline]
    pub fn integer(self, l: i64, r: i64) -> Result<i64, IntError> {
        Ok(match self {
            Self::Add => l.wrapping_add(r),
            Self::Sub => l.wrapping_sub(r),
            Self::Mul => l.wrapping_mul(r),
            Self::Div | Self::Rem if r == 0 => return Err(IntError::ZeroDivisor),
            Self::Div => l.wrapping_div(r),
            Self::Rem => l.wrapping_rem(r),
            _ => return Err(IntError::NotArithmetic),
        })
    }
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IntError {
    ZeroDivisor,
    NotArithmetic,
}

/// Element type for packed zero-copy movable `Buffer<T>` values.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum BufferElem {
    U8,
    Int,
    F32,
    F64,
}
impl BufferElem {
    pub fn parse(name: &str) -> Option<Self> {
        Some(match name {
            "u8" | "byte" => Self::U8,
            "int" | "i64" => Self::Int,
            "f32" => Self::F32,
            "f64" | "float" | "number" => Self::F64,
            _ => return None,
        })
    }
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::U8 => "u8",
            Self::Int => "int",
            Self::F32 => "f32",
            Self::F64 => "f64",
        }
    }
    pub const fn stride(self) -> usize {
        match self {
            Self::U8 => 1,
            Self::F32 => 4,
            Self::Int | Self::F64 => 8,
        }
    }
    pub const fn to_element(self) -> Element {
        match self {
            Self::U8 => Element::U8,
            Self::Int => Element::Int,
            Self::F32 => Element::F32,
            Self::F64 => Element::F64,
        }
    }
    pub const fn value_ty(self) -> Type {
        match self {
            Self::U8 | Self::Int => Type::Int,
            Self::F32 => Type::F32,
            Self::F64 => Type::F64,
        }
    }
}

macro_rules! spatial_ops {
    ($($(#[$doc:meta])* $op:ident = $name:literal,)*) => {
        /// The operations of `quat` and `mat4`, and the vector functions that
        /// go with them. `hidl-std/src/spatial.rs` says what each one computes.
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
        #[repr(u8)]
        pub enum SpatialOp {
            $($(#[$doc])* $op,)*
        }
        impl SpatialOp {
            pub const ALL: &[Self] = &[$(Self::$op,)*];
            /// Its name in MIR text, after `spatial:`.
            pub const fn name(self) -> &'static str {
                match self {
                    $(Self::$op => $name,)*
                }
            }
        }
    };
}
spatial_ops! {
    /// `q * q`.
    QuatMul = "quat.mul",
    /// `q * v` and `rotate_vec3(q, v)`.
    QuatRotate = "quat.rotate",
    Slerp = "quat.slerp",
    Nlerp = "quat.nlerp",
    RotateToward = "quat.rotate_toward",
    AxisAngle = "quat.axis_angle",
    LookAt = "quat.look_at",
    FromEuler = "quat.from_euler",
    /// `q.euler`.
    ToEuler = "quat.to_euler",
    /// `m * m`.
    Mat4Mul = "mat4.mul",
    /// `m * v` for a `vec4`.
    Mat4MulVec4 = "mat4.mul_vec4",
    TransformPoint = "mat4.point",
    TransformVector = "mat4.vector",
    Transpose = "mat4.transpose",
    Trs = "mat4.trs",
    Perspective = "mat4.perspective",
    /// Of a `quat` or a `mat4`.
    Inverse = "inverse",
    /// Of a vector or a `quat`.
    Normalize = "normalize",
    /// Of two vectors of one width, or two `quat`s.
    Dot = "dot",
    /// Of two `vec3`, or the Z lane of that for two `vec2`.
    Cross = "cross",
    Length = "length",
    Distance = "distance",
}
impl SpatialOp {
    pub fn parse(name: &str) -> Option<Self> {
        Self::ALL.iter().copied().find(|op| op.name() == name)
    }
    /// The operands of an operation that has only one form.
    pub const fn operands(self) -> Option<&'static [Type]> {
        use Type::{F32, Mat4, Quat, Vec3, Vec4};
        Some(match self {
            Self::QuatMul => &[Quat, Quat],
            Self::QuatRotate => &[Quat, Vec3],
            Self::Slerp | Self::Nlerp | Self::RotateToward => &[Quat, Quat, F32],
            Self::AxisAngle => &[Vec3, F32],
            Self::LookAt => &[Vec3, Vec3, Vec3],
            Self::FromEuler => &[Vec3],
            Self::ToEuler => &[Quat],
            Self::Mat4Mul => &[Mat4, Mat4],
            Self::Mat4MulVec4 => &[Mat4, Vec4],
            Self::TransformPoint | Self::TransformVector => &[Mat4, Vec3],
            Self::Transpose => &[Mat4],
            Self::Trs => &[Vec3, Quat, Vec3],
            Self::Perspective => &[F32, F32, F32],
            Self::Inverse
            | Self::Normalize
            | Self::Dot
            | Self::Cross
            | Self::Length
            | Self::Distance => return None,
        })
    }
    /// The type these operands give, or `None` where the operation has no
    /// meaning. The operations with several forms also take operands that are
    /// all `dynamic`: they choose the form at run time and may fault.
    pub fn result(self, args: &[Type]) -> Option<Type> {
        use Type as T;
        if let Some(operands) = self.operands() {
            return (args == operands).then_some(match self {
                Self::QuatMul
                | Self::Slerp
                | Self::Nlerp
                | Self::RotateToward
                | Self::AxisAngle
                | Self::LookAt
                | Self::FromEuler => T::Quat,
                Self::QuatRotate
                | Self::ToEuler
                | Self::TransformPoint
                | Self::TransformVector => T::Vec3,
                Self::Mat4MulVec4 => T::Vec4,
                _ => T::Mat4,
            });
        }
        let lanes = |t: T| t.is_vec() || t == T::Dynamic;
        match (self, args) {
            (Self::Inverse, &[t @ (T::Quat | T::Mat4 | T::Dynamic)]) => Some(t),
            (Self::Normalize, &[t]) if lanes(t) || t == T::Quat => Some(t),
            (Self::Dot, &[a, b]) if a == b && (lanes(a) || a == T::Quat) => Some(T::F32),
            (Self::Cross, [T::Vec3, T::Vec3]) => Some(T::Vec3),
            (Self::Cross, [T::Vec2, T::Vec2]) => Some(T::F32),
            (Self::Cross, [T::Dynamic, T::Dynamic]) => Some(T::Dynamic),
            (Self::Length, &[t]) if lanes(t) => Some(T::F32),
            (Self::Distance, &[a, b]) if a == b && lanes(a) => Some(T::F32),
            _ => None,
        }
    }
}

/// What [`Op::MadeAs`] gives for a component is this and the number of its struct. For an object it is the number of its class.
pub const COMPONENT_KIND: i64 = 1 << 32;

/// Floating literals retain all bits. Binary operations never fuse.
/// Mixed numeric comparisons are exact and do not convert through f64.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Op {
    /// The result type specifies a unit. Frames use two's complement, other units use f64 bits.
    Measure(u64),
    ConvertUnit,
    Motion(String),
    Tuple,
    Int(i64),
    F32(u32),
    F64(u64),
    Bool(bool),
    Null,
    Str(String),
    Version([u32; 3]),
    Binary(Binary),
    Neg,
    Not,
    Widen,
    Copy,
    Box,
    /// A number written out in the source for something only the running program
    /// knows: a parameter, a field or an entry. If that is an `f32` or an `f64`
    /// it gets these bits, as where the compiler knows it. For everything else
    /// this is `Box`.
    Literal(u32, u64),
    Guard,
    /// Numeric cast (`int as f32`, `f64 as int`, `dynamic as f32`, etc.).
    CastNum,
    /// Explicit checked type guard for dynamic-to-typed boundaries (I9).
    GuardType(Type),
    /// Whether a value is an object of this class, or of one that builds on it.
    IsA(u32),
    /// Whether a value is this struct.
    IsRecord(u32),
    /// The same for data that the library read, where nothing is left to do then. A function from before a reload always
    /// hears no, so that it makes the struct itself and the machine notes that it has to be renewed.
    IsFinished(u32),
    /// Whether the first value is an item of the second one, a list, or a key of it, a map or an object, or a part of
    /// it, a text.
    In,
    /// Whether the second value is no other one than the first, for a hook `on change`. That is `==`, but not a number is
    /// the same as not a number.
    Same,
    /// Whether the first value lies between the two others, for a range such as `int in 0 to max`. An end that is null is open,
    /// and `true` means that the last one is in it. What is no number of that kind belongs to nobody's range, so it fits. A
    /// float may miss an end that is in the range by a millionth, since what is calculated is never quite right.
    Inside(bool),
    /// What an object was made as, a number that only its class or its component has, see [`COMPONENT_KIND`]. It is -1 for
    /// everything else.
    MadeAs,
    IsNull,
    Format,
    /// A value on one line as a script writes it, a text with its quotes.
    Written,
    /// Both sides of a comparison that failed, a line for each, and where they differ if nobody sees it there. `true` stands
    /// for a comparison of what two lists or two maps hold, and `false` for `==`.
    Sides(bool),
    Function(FnId),
    Closure(FnId),
    /// A function that works default values out, with the variables around the closure of the one it does that for.
    Beside(FnId),
    Call,
    /// Direct static call to a known top-level or sealed-class method without closure lookup.
    CallStatic {
        target: FnId,
    },
    /// Known Rust host binding callable with a native ABI and no boxing.
    CallHost(HostFnId),
    /// Dynamic lookup retains the receiver when the member is a method.
    Member(String),
    /// Dynamic field lookup paired with an inline-cache slot.
    GetFieldDyn {
        name: String,
        ic: IcSlot,
    },
    /// Fixed-offset field load on a known record/shape layout.
    LoadField {
        shape: ShapeId,
        offset: u32,
    },
    /// Fixed-slot field load on a statically typed class instance.
    LoadSlot {
        class_id: u32,
        slot: u16,
    },
    /// Fixed-slot field store on a statically typed class instance.
    StoreSlot {
        class_id: u32,
        slot: u16,
    },
    /// Construct a typed `Vec2` from 2 `f32` lanes.
    Vec2,
    /// Construct a typed `Vec3` from 3 `f32` lanes.
    Vec3,
    /// Construct a typed `Vec4` from 4 `f32` lanes.
    Vec4,
    /// Construct a `Quat` from 4 `f32` lanes, as they are.
    Quat,
    /// Construct a `Mat4` from 4 `Vec4` columns.
    Mat4,
    /// An operation on rotations, matrices and vectors. Pure when its operands
    /// are typed.
    Spatial(SpatialOp),
    /// Extract lane `0..4` (`x`/`y`/`z`/`w`) as `f32` from a typed vector or a `Quat`.
    VecLane(u8),
    /// Typed load from a `Buffer<T>` at integer index.
    BufLoad {
        elem: BufferElem,
        unchecked: bool,
    },
    /// Typed store into a `Buffer<T>` at integer index.
    BufStore {
        elem: BufferElem,
        unchecked: bool,
    },
    /// Read element count of a `Buffer<T>` as `int`.
    BufLen,
    /// A `list<T>` of the operands, which all have the element type.
    ListNew,
    /// Element count of a `list<T>` as `int`.
    ListLen,
    /// Element at an integer index. The value is checked against the element
    /// type even when `unchecked` says the index is known to be in bounds,
    /// because a host may write to the list behind the type's back.
    ListGet {
        unchecked: bool,
    },
    /// Replace the element at an integer index.
    ListSet {
        unchecked: bool,
    },
    /// Append an element.
    ListPush,
    /// Remove and return the last element. An empty list faults like `xs[^1]`.
    ListPop,
    /// A new list with the same elements: what `for (x in xs)` walks, so the
    /// body may change `xs`. The optimiser drops it when nothing does.
    ListCopy,
    /// Construct an integer-tagged enum/union variant with positional payload slots.
    MakeVariantTag {
        enum_id: u32,
        tag: u32,
    },
    /// Compare an enum/union value's integer tag against `tag`.
    VariantTagEq {
        tag: u32,
    },
    /// Read positional payload slot `index` from a tagged enum/union variant.
    VariantPayload {
        index: u16,
    },
    Index,
    IndexFromEnd,
    List,
    Map,
    Core,
    Vector,
    Object,
    Record(u32),
    /// Record with an explicit prefix and omitted defaults.
    PartialRecord(u32, u32),
    /// Merge supplied fields before applying the nominal converter.
    Layer(u32),
    Put,
    /// Check nominal identity or the allowed keys of a loose candidate.
    RecordInput(u32),
    Has(String),
    /// Construct an immutable case with its positional payload.
    Variant(String),
    /// Test the identity of a unit or payload case.
    VariantIs(String),
    /// Copy a candidate in source order, replacing values with checked
    /// ones and appending omitted defaults in declaration order.
    Materialize(u32),
    Spread,
    Push,
    Entries,
    Slice {
        lower_end: bool,
        upper_end: bool,
    },
    /// Allocate a pending timer for a frame count or duration.
    Wait,
    /// The operand of an await whose type is not known: a frame count or
    /// duration becomes a timer, and anything else stays as it is.
    Awaitable,
    /// Await a host completion. An already available value continues inline.
    Yield,
    /// Attach a frame-count or duration deadline to an awaited task (`await task within Nfr`).
    WaitWithin,
    /// Dispatch a `thread func` immediately to the worker pool, returning `Task<T>`.
    SpawnThread(FnId),
    /// Dispatch a `thread` lambda/closure to the worker pool, returning `Task<T>`.
    SpawnThreadDyn,
    /// Convert a value/graph into a deep-immutable `FrozenSegment`-backed `frozen T`.
    Freeze,
    /// Allocate a packed typed `Buffer<T>(len)` movable in `O(1)` by handle.
    BufferNew(BufferElem),
    /// A call that stands directly in `race(…)`, `all(…)` or before `within`: a task of its own, which the host starts once
    /// the function that made it waits. Its operands are those of a call.
    Begin,
    /// Structured combinator `all(t1, t2, ...)`.
    TaskAll,
    /// Structured combinator `race(t1, t2, ...)` cancelling losing tasks.
    TaskRace,
    /// Deterministic fixed-256-chunk parallel map.
    ParMap(u32),
    /// Install a handler for a `try`: true now, false when a recoverable
    /// fault in the protected operand unwinds back to it. It ends its block,
    /// whose branch on the result picks the operand or what stands for it.
    TryEnter,
    /// Leave the innermost handler of this frame once its operand completed.
    TryLeave,
    /// What unwound to the handler this is the first instruction behind, as
    /// the object that `catch (error)` names.
    Caught,
    /// What stands behind it happens next to never, such as saying which value was outside of its range. Machine code hands
    /// over to the interpreter here, so a function is no slower for having it.
    Rare,
    /// Fail with a text, or once more with what a `catch` gave. Nothing runs
    /// behind it.
    Throw,
    Effect(String),
    CallDyn,
    NewCell(Cell),
    ReadCell,
    WriteCell,
    Init(Global),
    Load(Global),
    Store(Global),
}
impl Op {
    pub fn effects(&self, ty: Type, mut operands: impl Iterator<Item = Type>) -> Effects {
        use Effects as E;
        match self {
            Self::Guard | Self::GuardType(_) | Self::CastNum | Self::ConvertUnit | Self::Vector => {
                E::TRAP
            }
            Self::Binary(_) | Self::Neg if ty == Type::Dynamic => E::TRAP,
            Self::RecordInput(_) | Self::Has(_) | Self::VariantIs(_) | Self::LoadField { .. } => {
                E::READ | E::TRAP
            }
            Self::Layer(_) | Self::Materialize(_) => E::READ | E::WRITE | E::TRAP,
            Self::Binary(Binary::Div | Binary::Rem) if ty == Type::Int => E::TRAP,
            Self::Call | Self::CallDyn | Self::CallHost(_) | Self::CallStatic { .. } => {
                E::READ | E::WRITE | E::CALL | E::TRAP
            }
            Self::BufLen | Self::ListLen | Self::VariantTagEq { .. } => E::READ,
            Self::IsA(_) | Self::IsRecord(_) | Self::IsFinished(_) | Self::In | Self::Same | Self::Inside(_) | Self::MadeAs => E::READ | E::TRAP,
            Self::ListGet { .. } => E::READ | E::TRAP,
            Self::ListNew
            | Self::ListSet { .. }
            | Self::ListPush
            | Self::ListPop
            | Self::ListCopy => E::READ | E::WRITE | E::TRAP,
            // The receiver may be null, and a stored field may hold another type.
            Self::LoadSlot { .. } => E::READ | E::TRAP,
            Self::StoreSlot { .. } => E::WRITE | E::TRAP,
            Self::BufLoad { unchecked, .. } => {
                if *unchecked {
                    E::READ
                } else {
                    E::READ | E::TRAP
                }
            }
            Self::BufStore { unchecked, .. } => {
                if *unchecked {
                    E::WRITE
                } else {
                    E::WRITE | E::TRAP
                }
            }
            Self::MakeVariantTag { .. } => E::WRITE,
            Self::VariantPayload { .. } => E::READ | E::TRAP,
            Self::Vec2 | Self::Vec3 | Self::Vec4 | Self::VecLane(_) | Self::Copy => E::PURE,
            Self::Spatial(_) if operands.any(|t| t == Type::Dynamic) => E::TRAP,
            Self::Quat | Self::Mat4 | Self::Spatial(_) => E::PURE,
            Self::Member(_)
            | Self::GetFieldDyn { .. }
            | Self::Index
            | Self::IndexFromEnd
            | Self::Wait
            | Self::Awaitable
            | Self::WaitWithin
            | Self::Yield
            | Self::SpawnThread(_)
            | Self::SpawnThreadDyn
            | Self::Freeze
            | Self::BufferNew(_)
            | Self::Begin
            | Self::TaskAll
            | Self::TaskRace
            | Self::ParMap(_)
            | Self::Effect(_) => E::READ | E::WRITE | E::TRAP,
            Self::List | Self::Tuple => E::WRITE | E::TRAP,
            Self::TryEnter | Self::TryLeave | Self::Rare => E::READ | E::WRITE,
            Self::Caught | Self::Throw => E::READ | E::WRITE | E::TRAP,
            Self::Core => E::READ | E::TRAP,
            Self::Object
            | Self::Map
            | Self::Record(_)
            | Self::PartialRecord(_, _)
            | Self::Variant(_) => E::WRITE | E::TRAP,
            Self::Put | Self::Spread | Self::Push | Self::Entries | Self::Slice { .. } => {
                E::READ | E::WRITE | E::TRAP
            }
            Self::Load(_) | Self::ReadCell => E::READ | E::TRAP,
            Self::Init(_)
            | Self::Store(_)
            | Self::WriteCell
            | Self::NewCell(_)
            | Self::Closure(_)
            | Self::Beside(_) => E::WRITE | E::TRAP,
            Self::Str(_) | Self::Motion(_) | Self::Format | Self::Written | Self::Sides(_) => E::READ | E::WRITE | E::TRAP,
            Self::Binary(_) if matches!(ty, Type::Measure(_)) => E::READ | E::TRAP,
            Self::Binary(Binary::Add) if ty == Type::Str => E::READ | E::WRITE | E::TRAP,
            Self::Binary(b)
                if b.comparison()
                    && operands.any(|t| {
                        matches!(
                            t,
                            Type::Str
                                | Type::Dynamic
                                | Type::Record(_)
                                | Type::Measure(_)
                                | Type::Motion
                                | Type::Tuple
                                | Type::Product(_)
                        )
                    }) =>
            {
                E::READ | E::TRAP
            }
            _ => E::PURE,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InstData {
    pub op: Op,
    pub args: Args,
    pub result: Value,
    pub span: Span,
    pub effects: Effects,
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Edge {
    pub target: Block,
    pub args: Args,
}
impl Edge {
    pub fn new(target: Block, args: &[Value]) -> Self {
        Self {
            target,
            args: Args::from_slice(args),
        }
    }
}
/// Unconditional traps use the same failure categories as checked ops.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrapKind {
    ZeroDivisor,
    TypeCheck,
    Index,
    Member,
    /// A value that doesn't fit, for the reason that stands in the sentences of the module.
    Said(u32),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Term {
    Jump(Edge),
    Branch(Value, [Edge; 2]),
    Return(Option<Value>),
    Trap(TrapKind),
}
impl Term {
    pub fn edges(&self) -> &[Edge] {
        match self {
            Self::Jump(e) => std::slice::from_ref(e),
            Self::Branch(_, pair) => pair,
            _ => &[],
        }
    }
    pub fn edges_mut(&mut self) -> &mut [Edge] {
        match self {
            Self::Jump(e) => std::slice::from_mut(e),
            Self::Branch(_, pair) => pair,
            _ => &mut [],
        }
    }
    pub fn effects(&self) -> Effects {
        if matches!(self, Self::Trap(_)) {
            Effects::TRAP
        } else {
            Effects::PURE
        }
    }
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Terminator {
    pub term: Term,
    pub span: Span,
    pub effects: Effects,
}
