//! Native, bounded source-to-VM stress. Mutations may be rejected at any
//! compiler stage. Successful compiles must run, suspend or report a script
//! fault without escaping the CPU, stack or heap caps.
use hidl_compiler::{Module, Profile, try_compile};
use hidl_runtime::{
    Trap, Value, Vm,
    vm::{Limits, Status},
};

struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    fn range(&mut self, n: usize) -> usize {
        self.next() as usize % n
    }
}

#[test]
fn generated_arithmetic_matches_wrapping_execution() {
    let mut rng = Rng(0x2412_205a_d0ea_2b2d);
    for _ in 0..if cfg!(debug_assertions) { 192 } else { 2048 } {
        let mut src = "func run(x:int):int{var n=x;".to_string();
        let x = rng.next() as i64;
        let mut n = x;
        for _ in 0..1 + rng.range(14) {
            let v = rng.next() as i64;
            let b = match rng.range(5) {
                0 => {
                    n = n.wrapping_add(v);
                    "+"
                }
                1 => {
                    n = n.wrapping_sub(v);
                    "-"
                }
                2 => {
                    n = n.wrapping_mul(v);
                    "*"
                }
                3 => {
                    n = n.wrapping_div(v);
                    "/"
                }
                _ => {
                    n = n.wrapping_rem(v);
                    "%"
                }
            };
            src.push_str(&format!("n=n {b} ({v});"));
        }
        src.push_str("n }");
        let code = try_compile(
            &[Module {
                path: "numeric.hor",
                source: &src,
            }],
            Profile::Debug,
        )
        .unwrap();
        let id = code.lookup("numeric.hor", "run").unwrap();
        let mut vm = Vm::load(code).unwrap();
        assert_eq!(vm.call(id, &[Value::Int(x)]), Ok(Value::Int(n)), "{src}");
    }
}

#[test]
fn mutated_programs_stop_within_vm_limits() {
    let templates = [
        "let x=4; while(true){let y=x*3;}",
        "func run(n:int):int=>run(n+1);let y=run(0);",
        "let xs:list<int>=[1,2,3];for(k,v in xs){xs.push(v);}",
        "let a=new {foo:5};let {foo}=a; let b=new {bar:foo+a.foo};",
        "let m:map<text,int>={a:3};m[\"a\"]=1;for(k,v in m){let x=m[k];}",
        "let a:dynamic=null;let b:int=a?.field(7)[2]??3;",
        "let (a,b)=(1,2);let c=a<b<4?1:2;",
        "func f(n:int):int{var c=n;let g=()=>{c+=1;};g();c} let answer=f(0);",
        "let x=[1,2,3];let y=x[1..^1];let z=y[^0];",
        "var t=\"abc\";while(true){t+=t;}",
    ];
    let fragments = [
        "", "0", ";", "-", "1.0", "..", "[", "]", " ", "let ", "x", "n", "null", "true", "/",
        "await ", "=>", "^", ",", ":", "\"x\"", "%", "()",
    ];
    let limits = Limits {
        depth: 12,
        steps: 128,
        registers: 256,
        heap_bytes: 16 * 1024,
    };
    let mut rng = Rng(0xc3ea_3291_b27c_1021);
    let count = if cfg!(debug_assertions) { 2048 } else { 20000 };
    let mut ran = 0;
    for i in 0..count {
        let mut src = templates[rng.range(templates.len())].to_string();
        if i % 8 != 0 {
            for _ in 0..1 + rng.range(3) {
                let at = rng.range(src.len() + 1);
                let end = (at + rng.range(4)).min(src.len());
                src.replace_range(at..end, fragments[rng.range(fragments.len())]);
            }
        }
        let Ok(code) = try_compile(
            &[Module {
                path: "edited.hor",
                source: &src,
            }],
            Profile::Debug,
        ) else {
            continue;
        };
        ran += 1;
        let mut vm = Vm::with_limits(code, limits).unwrap();
        match vm.initialize() {
            Ok(Value::Null) => assert_eq!(vm.status(), Status::Ready),
            Err(Trap::Fault) => {
                assert_eq!(vm.status(), Status::Paused);
                let f = vm.fault().unwrap();
                assert!(f.site.span.text(&src).is_some(), "{src}");
            }
            other => panic!("{src}: {other:?}"),
        }
        assert!(
            vm.steps() <= limits.steps
                && vm.frames().len() <= limits.depth
                && vm.heap().used_bytes() <= limits.heap_bytes
        );
    }
    assert!(ran > count / 8, "only unedited templates reached execution");
    println!("{ran} of {count} inputs reached the VM");
}
