//! Names of a program's nominal types, published on the heap so that host
//! callbacks, which only see the heap, can encode and decode typed data.

/// The nominal types of one loaded program. Not part of snapshot state.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TypeNames {
    /// Indexed by class ID. An instance's tag is `CLASS_TAG | id`.
    pub classes: Vec<ClassNames>,
    /// Sealed identities of the shape records.
    pub records: Vec<String>,
    /// Every case of every enum and union.
    pub variants: Vec<VariantNames>,
}

/// One class layout.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ClassNames {
    pub name: String,
    /// Data fields in slot order.
    pub fields: Vec<String>,
}

/// One case of an enum or union.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct VariantNames {
    /// The shape identity of a value of this case.
    pub identity: String,
    pub enum_name: String,
    pub case: String,
    pub tag: u32,
    /// Keys of the payload fields, in order.
    pub keys: Vec<String>,
}

#[cfg(feature = "vm")]
impl TypeNames {
    pub(crate) fn of(program: &hidl_compiler::Program) -> Self {
        let classes = program.classes().iter().map(|class| ClassNames {
            name: class.name.clone(),
            fields: class.fields.iter().map(|(name, _)| name.clone()).collect(),
        });
        let cases = program.enums().iter().flat_map(|layout| layout.variants.iter().map(move |case| (layout, case)));
        let variants = cases.map(|(layout, case)| VariantNames {
            identity: case.identity.clone(),
            enum_name: layout.name.clone(),
            case: case.name.clone(),
            tag: case.tag,
            keys: (0..case.payload_types.len()).map(|index| format!("$hidl.{index}")).collect(),
        });
        Self { classes: classes.collect(), records: program.mir().records.clone(), variants: variants.collect() }
    }
}
