//! `hidl replay record|verify`: deterministic tick recording and replay-check
//! mode (WP-5.2) over a snapshot ring (WP-5.3).
use crate::execute;
use hidl_compiler::{Profile, Resolution, mir::FnId};
use hidl_debug::{
    Recorder, Recording, RecordingHeader, ReplayPolicy, Retention, ScriptHost, SnapshotRing,
    recorder::sha256,
    replay::{self, Options, Summary},
};
use hidl_runtime::vm::Checkpoint;
use std::{collections::BTreeMap, ffi::OsString, io::Read, path::PathBuf, rc::Rc};

pub(crate) const USAGE: &str = "hidl replay record [--ticks N] [--entry NAME] [--digest-every N] [--rate HZ] [--out FILE] INPUT [DEPENDENCY_ROOT ...]
hidl replay verify [--entry NAME] [--digest-every N] [--rate HZ] RECORDING INPUT [DEPENDENCY_ROOT ...]";

const HOST: &str = "hidl-cli";

pub(crate) struct Request {
    pub ticks: u64,
    pub entry: String,
    pub options: Options,
    pub rate: u64,
    pub out: Option<PathBuf>,
    pub recording: Option<PathBuf>,
    pub paths: Vec<PathBuf>,
}

fn number(args: &mut impl Iterator<Item = OsString>, flag: &str) -> Result<u64, String> {
    args.next()
        .and_then(|s| s.into_string().ok())
        .and_then(|s| s.parse().ok())
        .ok_or_else(|| format!("{flag} requires an integer\n{USAGE}"))
}

pub(crate) fn parse(mut args: impl Iterator<Item = OsString>) -> Result<Request, String> {
    let verify = match args.next().as_deref().and_then(|s| s.to_str()) {
        Some("record") => false,
        Some("verify") => true,
        _ => return Err(USAGE.into()),
    };
    let mut request = Request {
        ticks: 600,
        entry: "tick".into(),
        options: Options::default(),
        rate: 60,
        out: None,
        recording: None,
        paths: vec![],
    };
    while let Some(arg) = args.next() {
        match arg.to_str() {
            Some("--ticks") if !verify => request.ticks = number(&mut args, "--ticks")?,
            Some("--digest-every") => {
                request.options.digest_every = number(&mut args, "--digest-every")?
            }
            Some("--rate") => request.rate = number(&mut args, "--rate")?.max(1),
            Some("--entry") => {
                request.entry = args
                    .next()
                    .and_then(|s| s.into_string().ok())
                    .ok_or(USAGE)?
            }
            Some("--out") if !verify => request.out = Some(args.next().ok_or(USAGE)?.into()),
            Some(s) if s.starts_with('-') => return Err(USAGE.into()),
            _ if verify && request.recording.is_none() => request.recording = Some(arg.into()),
            _ => request.paths.push(arg.into()),
        }
    }
    if request.paths.is_empty() || (verify && request.recording.is_none()) {
        return Err(USAGE.into());
    }
    Ok(request)
}

fn find_entry(
    res: &Resolution<'_>,
    program: &hidl_compiler::Program,
    name: &str,
) -> Result<FnId, String> {
    let mut found = res
        .files
        .iter()
        .filter_map(|f| {
            program
                .lookup(&f.path, name)
                .map(|id| (f.path.as_str(), id))
        })
        .collect::<Vec<_>>();
    match found.len() {
        1 => Ok(found.remove(0).1),
        0 => Err(format!("R001 no tick function named {name}")),
        _ => Err(format!(
            "R001 tick function {name} is ambiguous: {}",
            found.iter().map(|(p, _)| *p).collect::<Vec<_>>().join(", ")
        )),
    }
}

/// The version, and behind a plus what tells this program from others of the same version.
fn build_id() -> String {
    format!("{HOST} {}+{}", env!("CARGO_PKG_VERSION"), mark().unwrap_or_default())
}

/// Each linked program has a number of its own in its first bytes, so not all of it has to be read.
fn mark() -> Option<String> {
    const HEAD: u64 = 64 << 10;
    let program = std::fs::File::open(std::env::current_exe().ok()?).ok()?;
    let mut bytes = program.metadata().ok()?.len().to_le_bytes().to_vec();
    program.take(HEAD).read_to_end(&mut bytes).ok()?;
    Some(sha256(&bytes)[..4].iter().map(|byte| format!("{byte:02x}")).collect())
}

fn version(build_id: &str) -> &str {
    build_id.split('+').next().unwrap_or(build_id)
}

/// What to say behind a replay that went another way. The state of a program may look different in each build.
fn reason(recorded: &str, now: &str) -> &'static str {
    if recorded == now {
        return "";
    }
    ". The recording was made with a different build of the same hidl version, so its states can differ. Record it again to be sure"
}

fn data_hashes(program: &hidl_compiler::Program) -> BTreeMap<String, [u8; 32]> {
    program
        .mir()
        .files
        .values()
        .map(|f| (f.path.clone(), sha256(f.text.as_bytes())))
        .collect()
}

fn report(label: &str, s: &Summary) {
    println!(
        "[hidl replay] {label}: {} ticks, {} windows, {} effects, {} digests, {} state bytes compared in {:.1} ms (captures {:.1} ms)",
        s.ticks,
        s.windows,
        s.effects,
        s.digests,
        s.bytes_compared,
        s.run_time.as_secs_f64() * 1e3,
        s.capture_time.as_secs_f64() * 1e3
    );
}

fn ring_report(ring: &SnapshotRing<Checkpoint>) {
    let f = ring.footprint();
    let s = ring.stats();
    println!(
        "Snapshot ring: {} entries (ticks {}..={}), {} distinct of {} pages, {} shared, {} KiB retained vs {} KiB copied, {} evicted",
        f.entries,
        ring.oldest_tick().unwrap_or(0),
        ring.newest_tick().unwrap_or(0),
        f.unique_pages,
        f.pages,
        f.shared_pages,
        f.retained_bytes / 1024,
        f.copied_bytes / 1024,
        s.evicted
    );
}

pub(crate) fn run(request: &Request, res: &Resolution<'_>, root: &str) -> Result<u8, String> {
    let launch = execute::link(res, root, "replay", Profile::Debug)?;
    let entry = find_entry(res, &launch.program, &request.entry)?;
    let fresh = || -> Result<ScriptHost, String> {
        ScriptHost::new(execute::machine_isolated(&launch.program)?, entry)
    };
    let mut ring =
        SnapshotRing::new(Retention::for_rate(request.rate)).map_err(|e| e.to_string())?;
    let hashes = data_hashes(&launch.program);
    let (recording, mut host) = if let Some(path) = &request.recording {
        let recording =
            Recording::load_from_file(path).map_err(|e| format!("{}: {e}", path.display()))?;
        let header = recording.header();
        if header.host != HOST || version(&header.build_id) != version(&build_id()) {
            return Err(format!(
                "{}: recorded by {} ({}), not this build ({})",
                path.display(),
                header.host,
                header.build_id,
                build_id()
            ));
        }
        header
            .verify_data_hashes(&hashes)
            .map_err(|e| format!("{}: sources have changed since the recording: {e}", path.display()))?;
        let end = replay::recorded_end(&recording)
            .ok_or("the recording has no state digests. Record it with --digest-every 1")?;
        let why = reason(&header.build_id, &build_id());
        let recording = Rc::new(recording);
        let recorder = Recorder::replaying_from(recording.clone(), ReplayPolicy::Strict, 0, 0)
            .map_err(|e| e.to_string())?;
        let mut host = fresh()?;
        let summary = replay::run(&mut host, &recorder, &mut ring, 0..end, request.options)
            .map_err(|e| format!("replay failed: {e}{why}"))?;
        print_output(&mut host);
        let consumed = recorder.replay_cursor().unwrap_or(0);
        if consumed != recording.len() {
            return Err(format!(
                "replay used {consumed} of {} recorded effects",
                recording.len()
            ));
        }
        report("Replayed", &summary);
        (recording, host)
    } else {
        let mut header = RecordingHeader::current(HOST).with_build_id(build_id());
        for (path, digest) in &hashes {
            header = header.with_data_hash(path.clone(), *digest);
        }
        let recorder = Recorder::recording(header);
        let mut host = fresh()?;
        let summary = replay::run(
            &mut host,
            &recorder,
            &mut ring,
            0..request.ticks,
            request.options,
        )
        .map_err(|e| format!("recording failed: {e}"))?;
        print_output(&mut host);
        report("Recorded", &summary);
        let recording = recorder.finish().map_err(|e| e.to_string())?;
        if let Some(out) = &request.out {
            let saved = recording
                .save_to_file(out)
                .map_err(|e| format!("{}: {e}", out.display()))?;
            println!("Saved {} effects to {}", saved.record_count, out.display());
        }
        (Rc::new(recording), host)
    };
    ring_report(&ring);
    let checked = replay::verify(&mut host, &recording, &ring, request.options)
        .map_err(|e| format!("replay check failed: {e}"))?;
    host.take_output();
    report("Replay check", &checked);
    Ok(0)
}

fn print_output(host: &mut ScriptHost) {
    for (tick, line) in host.take_output() {
        println!("[{tick}] {line}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_recording_of_another_build_is_told_when_it_goes_another_way() {
        let now = build_id();
        assert_eq!(build_id(), now);
        assert!(now.starts_with("hidl-cli ") && now.rsplit('+').next().is_some_and(|mark| mark.len() == 8), "{now}");
        assert_eq!(reason(&now, &now), "");
        // One from before the mark counts as another build of the same version.
        for other in [format!("{}+00000000", version(&now)), version(&now).to_owned()] {
            assert_eq!(version(&other), version(&now));
            assert!(reason(&other, &now).contains(". The recording was made with a different build of the same"));
        }
    }
}
