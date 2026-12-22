//! R9 audit. Run on isolated source copies, writing a fresh output directory.
use hidl_compiler::{Module, Profile, compile_resolved, resolve};
use hidl_runtime::{Value, Vm};
use hidl_services::{Kind, migrate};
use hidl_syntax::NodeKind as N;
use sha2::{Digest, Sha256};
use std::{
    env, fs, io,
    path::{Path, PathBuf},
};

fn walk(dir: &Path, files: &mut Vec<PathBuf>) -> io::Result<()> {
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let kind = entry.file_type()?;
        if kind.is_dir() {
            walk(&entry.path(), files)?;
        } else if kind.is_file() && entry.path().extension().is_some_and(|e| e == "hor") {
            files.push(entry.path());
        }
    }
    Ok(())
}

fn text(out: &mut Vec<u8>, s: &str) {
    out.extend((s.len() as u64).to_le_bytes());
    out.extend(s.as_bytes());
}

fn encode(vm: &Vm, v: &Value, out: &mut Vec<u8>, depth: u8) -> Result<(), String> {
    if depth > 64 || out.len() > 16 * 1024 * 1024 {
        return Err("observation limit".into());
    }
    let number = |out: &mut Vec<u8>, x: f64| {
        out.push(b'n');
        out.extend(x.to_le_bytes())
    };
    match v {
        Value::Null => out.push(b'0'),
        Value::Bool(v) => out.push(if *v { b't' } else { b'f' }),
        Value::Int(i) if i.unsigned_abs() <= 1 << 53 => number(out, *i as f64),
        Value::F64(v) => number(out, *v),
        Value::F32(v) => number(out, f64::from(*v)),
        Value::Vec2(_) | Value::Vec3(_) | Value::Vec4(_) => {
            let lanes = v.lanes().unwrap();
            out.push(b'v');
            out.push(lanes.len() as u8);
            for lane in lanes {
                out.extend(lane.to_le_bytes())
            }
        }
        Value::Text(t) => {
            out.push(b's');
            text(out, t.as_str());
        }
        Value::Object(h) => {
            out.push(b'{');
            for (k, v) in vm.heap().object(*h).map_err(|e| format!("{e:?}"))?.iter() {
                out.push(b'k');
                text(out, k.as_str());
                encode(vm, v, out, depth + 1)?;
            }
            out.push(b'}');
        }
        Value::List(h) => {
            out.push(b'[');
            for v in vm.heap().list(*h).map_err(|e| format!("{e:?}"))? {
                encode(vm, v, out, depth + 1)?;
            }
            out.push(b']');
        }
        other => return Err(format!("unsupported global {other:?}")),
    }
    Ok(())
}

fn audit(
    path: &str,
    src: &str,
    dest: &Path,
    reference: Option<&Path>,
) -> io::Result<(String, String)> {
    let (source, notes) = migrate(src);
    fs::create_dir_all(dest.parent().unwrap())?;
    fs::write(dest, &source)?;
    let log = notes
        .iter()
        .map(|n| format!("{} {:?} {}", n.line, n.kind, n.message))
        .collect::<Vec<_>>()
        .join("\n");
    fs::write(dest.with_extension("notes"), log)?;
    let fail = |stage: &str, reason: String| Ok((stage.to_owned(), reason));
    if let Some(e) = notes.iter().find(|n| n.kind == Kind::Error) {
        return fail("blocked", format!("{} {}", e.line, e.message));
    }
    let (again, second_notes) = migrate(&source);
    if again != source || second_notes.iter().any(|n| n.kind == Kind::Error) {
        return fail(
            "unstable",
            "second migration changed or rejected the output".into(),
        );
    }
    let res = resolve(&[Module {
        path,
        source: &source,
    }]);
    if !res.errors.is_empty() {
        let mut errors = res
            .errors
            .iter()
            .map(|e| {
                if e.code == "R001" {
                    format!("R001 {}", e.site.span.text(&source).unwrap_or(&e.message))
                } else {
                    format!("{} {}", e.code, e.message)
                }
            })
            .collect::<Vec<_>>();
        errors.sort();
        errors.dedup();
        return fail("syntax", errors.join(", "));
    }
    let program = match compile_resolved(&res, Profile::Debug) {
        Ok(p) => p,
        Err(e) => return fail("resolved", format!("{e:?}")),
    };
    let ast = &res.files[0].ast;
    let mut names = vec![];
    for &id in &ast.nodes[ast.root].children {
        let n = &ast.nodes[id];
        if matches!(n.kind, N::Let | N::Var | N::Const)
            && let Some(span) = n.name
        {
            names.push(span.text(&source).unwrap());
        } else if n.kind != N::Header {
            return fail("compiled", "requires a host or executable entry".into());
        }
    }
    if names.is_empty() || names.len() != program.mir().globals.len() {
        return fail("compiled", "no complete set of data globals".into());
    }
    let mut vm = Vm::load(program).unwrap();
    hidl_std::install(&mut vm, Default::default()).unwrap();
    if let Err(e) = vm.initialize() {
        return fail("compiled", format!("{e:?}"));
    }
    if let Some(f) = vm.fault() {
        return fail("compiled", format!("{f:?}"));
    }
    let mut observed = vec![];
    for (id, name) in vm.program().mir().globals.keys().zip(&names) {
        text(&mut observed, name);
        if let Err(e) = encode(&vm, vm.global(id).unwrap(), &mut observed, 0) {
            return fail("compiled", e);
        }
    }
    fs::write(dest.with_extension("names"), names.join("\n"))?;
    fs::write(dest.with_extension("bin"), &observed)?;
    if let Some(dir) = reference {
        match fs::read(dir.join(path).with_extension("bin")) {
            Ok(bytes) if bytes == observed => return fail("matched", names.join(",")),
            Ok(bytes) => {
                return fail(
                    "different",
                    format!(
                        "first byte {}",
                        bytes
                            .iter()
                            .zip(&observed)
                            .position(|(a, b)| a != b)
                            .unwrap_or(bytes.len().min(observed.len()))
                    ),
                );
            }
            Err(e) => return fail("evaluated", e.to_string()),
        }
    }
    fail("evaluated", names.join(","))
}
fn main() -> io::Result<()> {
    let mut args = env::args_os().skip(1).map(PathBuf::from);
    let input = args.next().expect("isolated source root");
    let output = args.next().expect("fresh destination");
    let reference = args.next();
    let mut files = vec![];
    walk(&input, &mut files)?;
    files.sort();
    fs::create_dir(&output)?;
    let mut report =
        String::from("path\tstage\tdetail\tinput_sha256\toutput_sha256\tvalue_sha256\n");
    for file in files {
        let name = file
            .strip_prefix(&input)
            .unwrap()
            .to_str()
            .unwrap()
            .replace('\\', "/");
        let contents = fs::read(file)?;
        let input_hash = Sha256::digest(&contents);
        let dest = output.join(&name);
        let (stage, reason) = match std::str::from_utf8(&contents) {
            Ok(source) => audit(&name, source, &dest, reference.as_deref())?,
            Err(e) => ("blocked".to_owned(), e.to_string()),
        };
        let digest = |path: &Path| -> io::Result<String> {
            if path.try_exists()? {
                Ok(format!("{:x}", Sha256::digest(fs::read(path)?)))
            } else {
                Ok("-".into())
            }
        };
        let output_hash = digest(&dest)?;
        let value_hash = digest(&dest.with_extension("bin"))?;
        report.push_str(&format!(
            "{name}\t{stage}\t{}\t{input_hash:x}\t{output_hash}\t{value_hash}\n",
            reason.replace(['\t', '\r', '\n'], " ")
        ));
    }
    fs::write(output.join("report.tsv"), report)
}
