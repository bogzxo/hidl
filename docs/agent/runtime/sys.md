# System capabilities

System functions are explicit host effects installed via `System::install` or `hidl_std::install` with `Capabilities::with_sys`. Pure core installations and compile-time evaluation grant no system capabilities.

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

- Name resolution doesn't grant execution: each operation must be granted explicitly per VM instance, with no ambient OS fallback (root names can be shadowed).
- Providers receive owned request data by reference and return text, an integer, or completion (mapped to `null`).
- `sys.fs.read(path)`, `sys.fs.write(path, text)`, and `sys.path.resolve(path)` operate on a virtual root with relative slash-separated paths (returning relative paths).
- **Filesystem confinement:** providers must enforce root confinement at open time, including reparse points, aliases, and platform-specific device names.
- `sys.env.get(key)` reads an explicit dictionary, and `sys.process.run(tool, args)` executes a registered tool ID with at most 128 separate text arguments totaling 64 KiB.
- **Process safety:** validate arguments per tool and never splice them into shell commands.
- `sys.time.now()` returns integer milliseconds, and `sys.task.schedule(name, delay_ms)` takes unsigned 32-bit milliseconds and returns an integer ticket.
- `sys.net.send(endpoint, text)` dispatches to a host-mapped endpoint ID returning text, and `sys.log.write(text)` writes to a granted sink.
- Validation limits: keys and IDs take 1 to 128 ASCII letters, digits, `_`, or `-`, paths cap at 4,096 bytes, and text caps at 1 MiB (failures trap at the call).
- **Recorder security:** treat recorded inputs as sensitive and bind recordings to the exact grants and resources of their session.
- A recorder may supply a prior result before dispatch (subject to the same grant and reply checks), falling back to live execution when absent.
- Every operation reaching `System` records its 0-based sequence number and outcome, including denials and provider panics (invalid requests omit the body, and earlier binding errors like wrong arity, wrong route, or stale handles trigger no effect).
- Recorder implementations own divergence tracking and storage, and panics inside the recorder are contained at the binding boundary.
