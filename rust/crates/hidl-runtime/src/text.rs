use std::{borrow::Borrow, fmt, rc::Rc};

/// Immutable UTF-8 outside the tracing heap. A thin Rc fits the tagged payload.
#[derive(Clone, Debug, Eq, PartialEq, Ord, PartialOrd, Hash)]
pub struct Text(Rc<String>);

impl Text {
    #[inline]
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// For checking interning in the host. Script equality always compares content.
    #[inline]
    pub fn shares_storage(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }

    /// Where it is. No other text is there as long as this one lives.
    #[cfg(feature = "vm")]
    #[inline]
    pub(crate) fn address(&self) -> u64 {
        Rc::as_ptr(&self.0) as usize as u64
    }
}

impl From<&str> for Text {
    fn from(value: &str) -> Self {
        Self(Rc::new(value.to_owned()))
    }
}

impl From<String> for Text {
    fn from(value: String) -> Self {
        Self(Rc::new(value))
    }
}

impl Borrow<str> for Text {
    fn borrow(&self) -> &str {
        self.as_str()
    }
}

impl fmt::Display for Text {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}
