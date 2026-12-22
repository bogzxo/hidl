# System capabilities

WP-3.5 implements D6, D11 and I3. Every system function is a C3 effect.
The normal core installation and the staging evaluator have no system grants.
A host can install a separate system with `System::install` or use
`hidl_std::install` with `Capabilities::with_sys`.

```rust
use hidl_std::sys::{self, Op, Outcome, Recorder, Reply, Request, System};
use hidl_compiler::{Module, Profile, compile_resolved, resolve_with_effects};
use hidl_runtime::{Value, Vm};
struct Audit(Vec<Outcome>);
impl Recorder for Audit {
    fn finish(&mut self, _: u64, _: Op, _: Option<&Request>, answer: &Outcome) {
        self.0.push(answer.clone());
    }
}
let module = Module { path: "clock.hor", source: "func main()=>sys.time.now();" };
let resolution = resolve_with_effects(&[module], sys::NAMES);
let program = compile_resolved(&resolution, Profile::Debug).unwrap();
let main = program.lookup(module.path, "main").unwrap();
let mut vm = Vm::load(program).unwrap();
let mut system = System::new(Audit(Vec::new()));
system.grant(Op::Now, |_| Ok(Reply::Integer(12))).unwrap();
system.install(&mut vm).unwrap();
assert_eq!(vm.call(main, &[]), Ok(Value::Int(12)));
```

## Host contract

A declaration only resolves a name. Grant an operation explicitly in each
instance. Root names can be shadowed. Providers receive owned request data
by reference and return text, integer or completion. Completion maps to null.
There is no ambient OS fallback. Supply bounded, scoped providers for the following operations.

- `sys.fs.read(path)`, `sys.fs.write(path,text)` and `sys.path.resolve(path)`
  on a virtual root. Paths use relative slash-separated components. Resolution
  returns a relative path. Providers must enforce confinement at open time,
  including reparse points, aliases and platform-specific device names.
- `sys.env.get(key)` on an explicit dictionary and `sys.process.run(tool,args)`
  with a registered tool ID and at most 128 separate text arguments totalling
  64 KiB. Validate arguments per tool. Never splice them into shell commands.
- `sys.time.now()` in integer milliseconds and `sys.task.schedule(name,delay_ms)`
  with unsigned 32-bit milliseconds and an integer ticket from the host.
- `sys.net.send(endpoint,text)` with an endpoint ID mapped to a specific host
  service and a text response, and `sys.log.write(text)` to a granted sink.

Keys and IDs use 1 through 128 ASCII letters, digits, underscores or hyphens.
Paths stop at 4,096 bytes. Text stops at 1 MiB. Failure traps at the call.
Treat recorder inputs as sensitive. A recorder can supply a previous result
before dispatch, subject to the same grant and reply checks. Bind recordings
to the exact grants and resources of their session. A missing result selects
live execution. Recorder implementations own divergence tracking and storage.
Every operation reaching the system records its zero-based sequence and outcome,
including denial and provider panic. Invalid requests have no body. Earlier
binding errors such as wrong arity, wrong route and stale handles perform no
effect. The recorder itself must be reliable. Its own panics are contained by
the binding boundary. Durable playback and tick snapshots remain WP-5.1 work.
