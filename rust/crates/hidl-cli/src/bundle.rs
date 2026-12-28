//! The programs that `hidl build --release` makes: the runner with the project at its end.
//!
//! Layout at end of the runner executable:
//! `[runner bytes][payload bytes][payload_len: u64 LE][magic: 8 bytes]`

use hidl_compiler::TypingMode;
use std::{
    env, fs,
    io::{Read, Seek, SeekFrom, Write},
    path::Path,
};

pub const BUNDLE_MAGIC: &[u8; 8] = b"HIDLBUN1";
const FOOTER_LEN: u64 = 16; // u64 len + 8-byte magic

/// A package of a bundled project: `using` and names between its files only
/// resolve with it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BundledPackage {
    pub manifest_path: String,
    pub manifest: String,
    /// Positions in [`Bundle::modules`].
    pub modules: Vec<u32>,
}

/// Decoded standalone bundle payload appended to a runner executable.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Bundle {
    pub entry_file: Option<String>,
    pub entry_fn: Option<String>,
    pub target_name: String,
    /// The scripts are read step by step, although there may be machine code.
    pub interpreted: bool,
    /// How the scripts were checked, and so are again when they are read.
    pub typing: TypingMode,
    pub modules: Vec<(String, String)>,
    /// Empty for a standalone script.
    pub packages: Vec<BundledPackage>,
    pub mir_text: Vec<u8>,
    pub baked_data: Vec<u8>,
    /// Precompiled `HZNI0001` NativeAOT image (present in AOT bundles).
    pub aot_image: Option<Vec<u8>>,
    /// The capability names of the project's `uses:`; `None` grants everything. It is
    /// the last field and always present, so that a truncated payload never decodes
    /// with more rights than the program that was built.
    pub uses: Option<Vec<String>>,
}

fn push_opt_str(out: &mut Vec<u8>, s: &Option<String>) {
    match s {
        Some(v) => {
            out.push(1);
            push_str(out, v);
        }
        None => out.push(0),
    }
}

fn push_str(out: &mut Vec<u8>, s: &str) {
    let b = s.as_bytes();
    out.extend_from_slice(&(b.len() as u32).to_le_bytes());
    out.extend_from_slice(b);
}

fn push_bytes(out: &mut Vec<u8>, b: &[u8]) {
    out.extend_from_slice(&(b.len() as u64).to_le_bytes());
    out.extend_from_slice(b);
}

fn le_u32(bytes: &[u8]) -> Option<u32> {
    Some(u32::from_le_bytes(bytes.get(..4)?.try_into().ok()?))
}
fn le_u64(bytes: &[u8]) -> Option<u64> {
    Some(u64::from_le_bytes(bytes.get(..8)?.try_into().ok()?))
}

fn read_str(bytes: &mut &[u8]) -> Result<String, String> {
    let len = le_u32(bytes).ok_or("truncated bundle string length")? as usize;
    *bytes = &bytes[4..];
    if bytes.len() < len {
        return Err("truncated bundle string".into());
    }
    let s = String::from_utf8(bytes[..len].to_vec()).map_err(|_| "invalid UTF-8 in bundle")?;
    *bytes = &bytes[len..];
    Ok(s)
}

fn read_opt_str(bytes: &mut &[u8]) -> Result<Option<String>, String> {
    let flag = *bytes.first().ok_or("truncated bundle")?;
    *bytes = &bytes[1..];
    if flag != 0 {
        read_str(bytes).map(Some)
    } else {
        Ok(None)
    }
}

fn read_bytes(bytes: &mut &[u8]) -> Result<Vec<u8>, String> {
    let len = le_u64(bytes).ok_or("truncated bundle byte length")?;
    *bytes = &bytes[8..];
    let len = usize::try_from(len).map_err(|_| "bundle bytes too large")?;
    if bytes.len() < len {
        return Err("truncated bundle bytes".into());
    }
    let data = bytes[..len].to_vec();
    *bytes = &bytes[len..];
    Ok(data)
}

impl Bundle {
    pub fn encode(&self) -> Vec<u8> {
        let mut out = Vec::new();
        push_opt_str(&mut out, &self.entry_file);
        push_opt_str(&mut out, &self.entry_fn);
        push_str(&mut out, &self.target_name);
        out.push(self.interpreted.into());
        out.push(self.typing as u8);
        out.extend_from_slice(&(self.modules.len() as u32).to_le_bytes());
        for (path, source) in &self.modules {
            push_str(&mut out, path);
            push_str(&mut out, source);
        }
        out.extend_from_slice(&(self.packages.len() as u32).to_le_bytes());
        for p in &self.packages {
            push_str(&mut out, &p.manifest_path);
            push_str(&mut out, &p.manifest);
            out.extend_from_slice(&(p.modules.len() as u32).to_le_bytes());
            for module in &p.modules {
                out.extend_from_slice(&module.to_le_bytes());
            }
        }
        push_bytes(&mut out, &self.mir_text);
        push_bytes(&mut out, &self.baked_data);
        if let Some(image) = &self.aot_image {
            out.push(1);
            push_bytes(&mut out, image);
        } else {
            out.push(0);
        }
        if let Some(uses) = &self.uses {
            out.push(1);
            out.extend_from_slice(&(uses.len() as u32).to_le_bytes());
            for name in uses {
                push_str(&mut out, name);
            }
        } else {
            out.push(0);
        }
        out
    }

    pub fn decode(mut bytes: &[u8]) -> Result<Self, String> {
        let entry_file = read_opt_str(&mut bytes)?;
        let entry_fn = read_opt_str(&mut bytes)?;
        let target_name = read_str(&mut bytes)?;
        let (&how, rest) = bytes.split_first().ok_or("truncated bundle")?;
        let interpreted = how != 0;
        let (&typing, rest) = rest.split_first().ok_or("truncated bundle")?;
        let modes = [TypingMode::Loose, TypingMode::Checked, TypingMode::Strict];
        let typing = modes.into_iter().find(|&mode| mode as u8 == typing).ok_or("invalid bundle typing")?;
        bytes = rest;
        let mod_count = le_u32(bytes).ok_or("truncated bundle module count")? as usize;
        bytes = &bytes[4..];
        // Each module needs at least two 4-byte lengths: do not trust the
        // count for the allocation.
        if mod_count > bytes.len() / 8 {
            return Err("invalid bundle module count".into());
        }
        let mut modules = Vec::with_capacity(mod_count);
        for _ in 0..mod_count {
            let path = read_str(&mut bytes)?;
            let source = read_str(&mut bytes)?;
            modules.push((path, source));
        }
        let package_count = le_u32(bytes).ok_or("truncated bundle package count")?;
        bytes = &bytes[4..];
        let mut packages = Vec::new();
        for _ in 0..package_count {
            let manifest_path = read_str(&mut bytes)?;
            let manifest = read_str(&mut bytes)?;
            let count = le_u32(bytes).ok_or("truncated bundle package")?;
            bytes = &bytes[4..];
            let mut members = Vec::new();
            for _ in 0..count {
                let module = le_u32(bytes).ok_or("truncated bundle package")?;
                bytes = &bytes[4..];
                if module as usize >= modules.len() {
                    return Err("invalid bundle package".into());
                }
                members.push(module);
            }
            packages.push(BundledPackage {
                manifest_path,
                manifest,
                modules: members,
            });
        }
        let mir_text = read_bytes(&mut bytes)?;
        let baked_data = read_bytes(&mut bytes)?;
        let (&flag, rest) = bytes.split_first().ok_or("truncated bundle")?;
        bytes = rest;
        let aot_image = match flag {
            0 => None,
            _ => Some(read_bytes(&mut bytes)?),
        };
        let uses = match bytes.split_first() {
            Some((0, _)) => None,
            Some((1, rest)) => {
                bytes = rest;
                let count = le_u32(bytes).ok_or("truncated bundle capability count")? as usize;
                bytes = &bytes[4..];
                // Each name needs at least its 4-byte length.
                if count > bytes.len() / 4 {
                    return Err("invalid bundle capability count".into());
                }
                let mut names = Vec::with_capacity(count);
                for _ in 0..count {
                    names.push(read_str(&mut bytes)?);
                }
                Some(names)
            }
            _ => return Err("truncated or invalid bundle capabilities".into()),
        };
        Ok(Self {
            entry_file,
            entry_fn,
            target_name,
            interpreted,
            typing,
            modules,
            packages,
            mir_text,
            baked_data,
            aot_image,
            uses,
        })
    }
}

/// Write a self-contained executable by copying the current `hidl` runner
/// binary (or `HIDL_RUNNER_STUB` when set) and appending `bundle` with its
/// length + magic footer. Strips any prior bundle trailer before stamping.
pub fn write_self_contained(out_path: &Path, bundle: &Bundle) -> Result<(), String> {
    let exe = match env::var_os("HIDL_RUNNER_STUB").filter(|v| !v.is_empty()) {
        Some(stub) => std::path::PathBuf::from(stub),
        None => env::current_exe().map_err(|e| format!("can't find the runner executable: {e}"))?,
    };
    if let (Ok(a), Ok(b)) = (exe.canonicalize(), out_path.canonicalize())
        && a == b
    {
        return Err(format!(
            "{}: the output would overwrite the running hidl executable. Use -o with another path",
            out_path.display()
        ));
    }
    if let Some(dir) = out_path.parent().filter(|d| !d.as_os_str().is_empty())
        && !dir.is_dir()
    {
        return Err(format!("{}: output folder not found", dir.display()));
    }
    // Stream the runner instead of loading it: hidl itself is tens of MB.
    let mut runner = fs::File::open(&exe).map_err(|e| format!("{}: {e}", exe.display()))?;
    let runner_len = runner.metadata().map_err(|e| format!("{}: {e}", exe.display()))?.len();
    let keep = embedded_payload(&mut runner, runner_len)
        .map_err(|e| format!("{}: {e}", exe.display()))?
        .map_or(runner_len, |(start, _)| start);
    runner
        .seek(SeekFrom::Start(0))
        .map_err(|e| format!("{}: {e}", exe.display()))?;
    let payload = bundle.encode();
    let len = payload.len() as u64;
    let tmp = out_path.with_extension("hidl-partial");
    let mut write = || -> std::io::Result<()> {
        let mut file = std::io::BufWriter::new(fs::File::create(&tmp)?);
        let copied = std::io::copy(&mut (&mut runner).take(keep), &mut file)?;
        if copied != keep {
            return Err(std::io::ErrorKind::UnexpectedEof.into());
        }
        file.write_all(&payload)?;
        file.write_all(&len.to_le_bytes())?;
        file.write_all(BUNDLE_MAGIC)?;
        file.into_inner().map_err(|e| e.into_error())?.sync_all()
    };
    if let Err(e) = write() {
        let _ = fs::remove_file(&tmp);
        return Err(format!("{}: {e}", out_path.display()));
    }
    let _ = fs::remove_file(out_path);
    fs::rename(&tmp, out_path).map_err(|e| {
        let _ = fs::remove_file(&tmp);
        format!("{}: {e}", out_path.display())
    })?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if let Ok(meta) = fs::metadata(out_path) {
            let mut perms = meta.permissions();
            perms.set_mode(perms.mode() | 0o755);
            let _ = fs::set_permissions(out_path, perms);
        }
    }
    Ok(())
}

/// Where an appended bundle payload starts in an executable, and its
/// length, read from the 16-byte footer. `None` without a footer.
fn embedded_payload(file: &mut fs::File, file_len: u64) -> Result<Option<(u64, u64)>, String> {
    if file_len < FOOTER_LEN {
        return Ok(None);
    }
    file.seek(SeekFrom::End(-(FOOTER_LEN as i64)))
        .map_err(|e| e.to_string())?;
    let mut footer = [0u8; 16];
    file.read_exact(&mut footer).map_err(|e| e.to_string())?;
    if &footer[8..] != BUNDLE_MAGIC {
        return Ok(None);
    }
    let payload_len = le_u64(&footer).ok_or("invalid bundle footer")?;
    let total = payload_len
        .checked_add(FOOTER_LEN)
        .ok_or("invalid bundle footer length")?;
    if total > file_len {
        return Err("bundle footer exceeds executable size".into());
    }
    Ok(Some((file_len - total, payload_len)))
}

/// Marks a program for Windows as one with windows, so that the system opens no terminal for it. Programs for other systems have no
/// such mark and stay as they are.
pub fn without_terminal(path: &Path) -> Result<(), String> {
    let wrong = |why: std::io::Error| format!("{}: {why}", path.display());
    let mut file = fs::OpenOptions::new().read(true).write(true).open(path).map_err(wrong)?;
    if let Some(at) = subsystem(&mut file).map_err(wrong)? {
        file.seek(SeekFrom::Start(at)).map_err(wrong)?;
        // IMAGE_SUBSYSTEM_WINDOWS_GUI
        file.write_all(&2u16.to_le_bytes()).map_err(wrong)?;
    }
    Ok(())
}

/// Where the subsystem stands in the head of a program for Windows.
fn subsystem(file: &mut (impl Read + Seek)) -> std::io::Result<Option<u64>> {
    let mut head = [0; 64];
    file.seek(SeekFrom::Start(0))?;
    if file.take(64).read(&mut head)? < 64 || !head.starts_with(b"MZ") {
        return Ok(None);
    }
    let start = u64::from(u32::from_le_bytes([head[60], head[61], head[62], head[63]]));
    let mut mark = [0; 4];
    file.seek(SeekFrom::Start(start))?;
    file.read_exact(&mut mark)?;
    // The mark, the head of the file with 20 bytes, and 68 bytes of the head that says how it is loaded.
    Ok((mark == *b"PE\0\0").then_some(start + 24 + 68))
}

/// Detect whether the currently running executable carries an appended bundle.
pub fn load_embedded() -> Result<Option<Bundle>, String> {
    let exe = match env::current_exe() {
        Ok(p) => p,
        Err(_) => return Ok(None),
    };
    let mut file = match fs::File::open(&exe) {
        Ok(f) => f,
        Err(_) => return Ok(None),
    };
    let file_len = file.metadata().map_err(|e| e.to_string())?.len();
    let Some((start, payload_len)) = embedded_payload(&mut file, file_len)? else {
        return Ok(None);
    };
    file.seek(SeekFrom::Start(start))
        .map_err(|e| e.to_string())?;
    let size = usize::try_from(payload_len).map_err(|_| "bundle too large")?;
    let mut payload = vec![0u8; size];
    file.read_exact(&mut payload).map_err(|e| e.to_string())?;
    Bundle::decode(&payload).map(Some)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn round_trip_and_reject_corrupt_payloads() {
        let b = Bundle {
            entry_file: Some("main.hor".into()),
            entry_fn: None,
            target_name: "windows-x64".into(),
            interpreted: false,
            typing: TypingMode::Loose,
            modules: vec![("main.hor".into(), "func main(): int => 3;".into())],
            packages: vec![BundledPackage {
                manifest_path: "project.hor".into(),
                manifest: "project {}".into(),
                modules: vec![0],
            }],
            mir_text: b"mir".to_vec(),
            baked_data: vec![1, 2, 3],
            aot_image: None,
            uses: None,
        };
        let bytes = b.encode();
        assert_eq!(Bundle::decode(&bytes), Ok(b));
        for cut in 0..bytes.len() {
            assert!(Bundle::decode(&bytes[..cut]).is_err(), "prefix {cut}");
        }
        // AOT bundle with precompiled `.hni` image and no source modules.
        let aot = Bundle {
            entry_file: Some("main.hor".into()),
            entry_fn: Some("main".into()),
            target_name: "windows-x64".into(),
            interpreted: true,
            typing: TypingMode::Strict,
            modules: vec![],
            packages: vec![],
            mir_text: vec![],
            baked_data: vec![],
            aot_image: Some(b"HZNI0001payload".to_vec()),
            uses: Some(vec!["fs".into()]),
        };
        let aot_bytes = aot.encode();
        assert_eq!(Bundle::decode(&aot_bytes), Ok(aot));
        for cut in 0..aot_bytes.len() {
            assert!(
                Bundle::decode(&aot_bytes[..cut]).is_err(),
                "aot prefix {cut}"
            );
        }
        // A forged module count must not allocate gigabytes.
        let mut forged = vec![0, 0];
        push_str(&mut forged, "t");
        forged.extend([0, 1]);
        forged.extend_from_slice(&u32::MAX.to_le_bytes());
        assert_eq!(
            Bundle::decode(&forged),
            Err("invalid bundle module count".into())
        );
    }
}
