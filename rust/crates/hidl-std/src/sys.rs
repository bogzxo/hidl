#![doc = include_str!("../../../../docs/agent/runtime/sys.md")]
use hidl_runtime::{
    Heap, Value, Vm,
    bindings::{self, Error},
};
use std::{
    cell::RefCell,
    collections::BTreeMap,
    panic::{AssertUnwindSafe, catch_unwind},
    rc::Rc,
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Request {
    Read(String),
    Write { path: String, text: String },
    Resolve(String),
    Get(String),
    Run { tool: String, args: Vec<String> },
    Now,
    Send { endpoint: String, text: String },
    Schedule { name: String, delay_ms: u32 },
    Log(String),
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Reply {
    Text(String),
    Integer(i64),
    Done,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Failure {
    Denied,
    Invalid,
    Limit,
    Unavailable,
    Panicked,
    BadReply,
}
pub type Outcome = Result<Reply, Failure>;

/// A call cannot reach the provider before interception. Only validated,
/// granted requests can replay. Failed decoding has no request body.
pub trait Recorder: 'static {
    fn replay(&mut self, _sequence: u64, _request: &Request) -> Option<Outcome> {
        None
    }
    fn finish(&mut self, sequence: u64, op: Op, request: Option<&Request>, outcome: &Outcome);
}

macro_rules! operations {
    ($($id:ident $name:literal ($($key:ident : $ty:literal),*) -> $ret:literal),+ $(,)?) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
        pub enum Op { $($id),+ }
        pub const NAMES: &[&str] = &[$(concat!("sys.", $name)),+];
        impl Op {
            pub const ALL: &[Op] = &[$(Op::$id),+];
            pub fn name(self) -> &'static str {
                match self { $(Op::$id => concat!("sys.", $name)),+ }
            }
            fn params(self) -> &'static [(&'static str, &'static str)] {
                match self { $(Op::$id => &[$((stringify!($key), $ty)),*]),+ }
            }
            fn result(self) -> &'static str {
                match self { $(Op::$id => $ret),+ }
            }
        }
    }
}
operations! {
    Read "fs.read"(path:"text") -> "text",
    Write "fs.write"(path:"text", text:"text") -> "unit",
    Resolve "path.resolve"(path:"text") -> "text",
    Get "env.get"(key:"text") -> "text",
    Run "process.run"(tool:"text", args:"list<text>") -> "int",
    Now "time.now"() -> "int",
    Send "net.send"(endpoint:"text", text:"text") -> "text",
    Schedule "task.schedule"(name:"text", delay_ms:"int") -> "int",
    Log "log.write"(text:"text") -> "unit",
}

fn path(s: &str) -> bool {
    s.len() <= 4096
        && s.split('/').all(|part| {
            !matches!(part, "" | "." | "..")
                && !part.ends_with([' ', '.'])
                && !part.contains(['\\', ':'])
                && !part.chars().any(char::is_control)
        })
}
fn identifier(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 128
        && s.bytes()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'_' | b'-'))
}
impl Op {
    fn decode(self, heap: &Heap, args: &[Value]) -> Result<Request, Failure> {
        // Bindings has already checked arity and handle liveness.
        let text = |i| {
            super::text(args, i).map_err(|e| {
                if e == super::TOO_LONG {
                    Failure::Limit
                } else {
                    Failure::Invalid
                }
            })
        };
        let first = |valid: fn(&str) -> bool| {
            let s = text(0)?;
            valid(s).then(|| s.to_owned()).ok_or(Failure::Invalid)
        };
        Ok(match self {
            Self::Read => Request::Read(first(path)?),
            Self::Write => Request::Write {
                path: first(path)?,
                text: text(1)?.into(),
            },
            Self::Resolve => Request::Resolve(first(path)?),
            Self::Get => Request::Get(first(identifier)?),
            Self::Now => Request::Now,
            Self::Send => Request::Send {
                endpoint: first(identifier)?,
                text: text(1)?.into(),
            },
            Self::Log => Request::Log(text(0)?.into()),
            Self::Schedule => Request::Schedule {
                name: first(identifier)?,
                delay_ms: super::int(args, 1)
                    .ok()
                    .and_then(|i| u32::try_from(i).ok())
                    .ok_or(Failure::Invalid)?,
            },
            Self::Run => {
                let tool = first(identifier)?;
                let Value::List(h) = args[1] else {
                    return Err(Failure::Invalid);
                };
                let values = heap.list(h).map_err(|_| Failure::Invalid)?;
                if values.len() > 128 {
                    return Err(Failure::Limit);
                }
                let mut remaining = 65536usize;
                let mut args = vec![];
                for item in values {
                    let Value::Text(s) = item else {
                        return Err(Failure::Invalid);
                    };
                    let s = s.as_str();
                    remaining = remaining.checked_sub(s.len()).ok_or(Failure::Limit)?;
                    if s.contains('\0') {
                        return Err(Failure::Invalid);
                    }
                    args.push(s.to_owned());
                }
                Request::Run { tool, args }
            }
        })
    }
    fn check(self, reply: Reply) -> Outcome {
        match (self.result(), &reply) {
            ("text", Reply::Text(s)) if s.len() > super::LIMIT => Err(Failure::Limit),
            ("text", Reply::Text(s)) if self == Op::Resolve && !path(s) => Err(Failure::BadReply),
            ("text", Reply::Text(_)) | ("unit", Reply::Done) | ("int", Reply::Integer(_)) => {
                Ok(reply)
            }
            _ => Err(Failure::BadReply),
        }
    }
}

type Provider = Box<dyn FnMut(&Request) -> Outcome>;
pub struct System {
    next: u64,
    grants: BTreeMap<Op, Provider>,
    recorder: Box<dyn Recorder>,
}
pub(crate) fn check_available(vm: &Vm) -> bindings::Result<()> {
    if NAMES.iter().any(|name| vm.bindings.lookup(name).is_some()) {
        return Err(Error::Duplicate);
    }
    Ok(())
}
impl System {
    pub fn new(recorder: impl Recorder) -> Self {
        Self {
            next: 0,
            grants: BTreeMap::new(),
            recorder: Box::new(recorder),
        }
    }
    /// The provider owns the resource and enforces its own allowlist.
    pub fn grant(
        &mut self,
        op: Op,
        provider: impl FnMut(&Request) -> Outcome + 'static,
    ) -> bindings::Result<()> {
        let std::collections::btree_map::Entry::Vacant(slot) = self.grants.entry(op) else {
            return Err(Error::Duplicate);
        };
        slot.insert(Box::new(provider));
        Ok(())
    }
    pub fn install(self, vm: &mut Vm) -> bindings::Result<()> {
        check_available(vm)?;
        let instance = Rc::new(RefCell::new(self));
        for &op in Op::ALL {
            let instance = instance.clone();
            vm.bindings.install_effect(
                op.name(),
                op.params(),
                op.result(),
                move |heap, args| {
                    instance
                        .try_borrow_mut()
                        .map_err(|_| Error::Denied)?
                        .invoke(op, heap, args)
                },
            )?;
        }
        Ok(())
    }
    fn invoke(&mut self, op: Op, heap: &Heap, args: &[Value]) -> bindings::Result<Value> {
        let sequence = self.next;
        self.next = sequence.checked_add(1).ok_or(Error::Denied)?;
        let request = op.decode(heap, args);
        let outcome = match (&request, self.grants.get_mut(&op)) {
            (_, None) => Err(Failure::Denied),
            (Err(e), _) => Err(*e),
            (Ok(req), Some(provider)) => catch_unwind(AssertUnwindSafe(|| {
                self.recorder
                    .replay(sequence, req)
                    .unwrap_or_else(|| provider(req))
            }))
            .unwrap_or_else(|payload| {
                if let Err(secondary) = catch_unwind(AssertUnwindSafe(|| drop(payload))) {
                    std::mem::forget(secondary)
                }
                Err(Failure::Panicked)
            })
            .and_then(|r| op.check(r)),
        };
        self.recorder
            .finish(sequence, op, request.as_ref().ok(), &outcome);
        match outcome {
            Ok(Reply::Integer(n)) => Ok(Value::Int(n)),
            Ok(Reply::Text(s)) => Ok(Value::Text(s.into())),
            Ok(Reply::Done) => Ok(Value::Null),
            Err(Failure::Denied) => Err(Error::Denied),
            Err(Failure::Invalid) => Err(Error::Data("invalid system request")),
            Err(Failure::Limit) => Err(Error::Data("system limit exceeded")),
            Err(Failure::BadReply) => Err(Error::Data("invalid system reply")),
            Err(Failure::Unavailable) => Err(Error::Data("system operation failed")),
            Err(Failure::Panicked) => Err(Error::Panicked),
        }
    }
}
