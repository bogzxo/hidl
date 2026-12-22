//! Independent scorer for two sets of balanced, fresh process launches.
//! See docs/agent/runtime/fighter.md for control protocol and acceptance rules.
#![forbid(unsafe_code)]
use std::{env, fs, process::ExitCode};

const NAMES: [&str; 4] = ["Masher", "Jumper", "Turtle", "Runner"];
const HEADER: &str = "set\tlaunch\tround\ttier\tbefore100ns\tafter100ns\tbehavior\tsample\tns";
const CPU_MIN: u64 = 32 * 156_250; // 32 times 15.625 ms, in 100 ns units
const LAUNCHES: usize = 8;
const SAMPLES: usize = 9;
const TOTAL: usize = LAUNCHES * SAMPLES;

#[derive(Clone, Copy, Default)]
struct Observation {
    wall: f64,
    cpu: u64,
}
type Pair = [Observation; 2]; // C# then VM regardless of observed order
type Behavior = [[Pair; SAMPLES]; LAUNCHES];
type Set = [Behavior; NAMES.len()];

fn decode(input: &str) -> Result<[Set; 2], String> {
    let mut lines = input.lines();
    if lines.next() != Some(HEADER) {
        return Err("unexpected raw header".into());
    }
    let mut sets = [[[[[Observation::default(); 2]; SAMPLES]; LAUNCHES]; NAMES.len()]; 2];
    for (set, behaviors) in sets.iter_mut().enumerate() {
        for launch in 0..LAUNCHES {
            let mut last = [0; 2];
            for round in 0..76 {
                let behavior = round / 19;
                let sample = (round % 19) as i32 - 10;
                let first = usize::from(matches!(round % 4, 1 | 2)) ^ (launch % 2);
                for tier in [first, 1 - first] {
                    let line = lines.next().ok_or("truncated launch")?;
                    let bad = || format!("invalid control row {line:?}");
                    let f: Vec<_> = line.split('\t').collect();
                    if f.len() != 9
                        || f[0] != (set + 1).to_string()
                        || f[1] != (launch + 1).to_string()
                        || f[2] != round.to_string()
                        || f[3] != ["cs", "vm"][tier]
                        || f[6] != NAMES[behavior]
                        || f[7] != sample.to_string()
                    {
                        return Err(bad());
                    }
                    let start = f[4].parse::<u64>().map_err(|_| bad())?;
                    let end = f[5].parse::<u64>().map_err(|_| bad())?;
                    if start < last[tier]
                        || end < start
                        || end > i64::MAX as u64 / (2 * TOTAL as u64)
                    {
                        return Err(bad());
                    }
                    last[tier] = end;
                    if sample < 0 {
                        if f[8] != "-" {
                            return Err(bad());
                        }
                        continue;
                    }
                    let wall = f[8].parse::<f64>().map_err(|_| bad())?;
                    if !(wall > 0.0 && wall.is_finite()) {
                        return Err(bad());
                    }
                    behaviors[behavior][launch][sample as usize][tier] = Observation {
                        wall,
                        cpu: end - start,
                    };
                }
            }
        }
    }
    if lines.next().is_some() {
        return Err("extra control rows".into());
    }
    Ok(sets)
}

fn median(values: &mut [f64; TOTAL]) -> f64 {
    values.sort_unstable_by(f64::total_cmp);
    values[TOTAL / 2 - 1] * 0.5 + values[TOTAL / 2] * 0.5
}

// Enumerate the full stratified bootstrap distribution. Each launch is
// a cluster. Four even and four odd launch indices are drawn with replacement.
fn upper(ratios: &[f64; TOTAL]) -> f64 {
    const DRAWS: usize = 4usize.pow(8);
    let mut distribution = Vec::with_capacity(DRAWS);
    for mut bits in 0..DRAWS {
        let mut sample = [0.; TOTAL];
        for (i, out) in sample.chunks_exact_mut(SAMPLES).enumerate() {
            let launch = 2 * (bits & 3) + i % 2;
            bits >>= 2;
            let start = launch * SAMPLES;
            out.copy_from_slice(&ratios[start..start + SAMPLES]);
        }
        distribution.push(median(&mut sample));
    }
    let rank = (95 * DRAWS).div_ceil(100);
    *distribution
        .select_nth_unstable_by(rank - 1, f64::total_cmp)
        .1
}

#[derive(Debug)]
struct Report {
    wall: [f64; 2],
    cpu: [u64; 2],
    zero: [usize; 2],
    ratio: f64,
    upper: f64,
}
impl Report {
    fn passes(&self) -> bool {
        self.wall[1] < self.wall[0]
            && self.cpu[1] < self.cpu[0]
            && self.ratio < 1.0
            && self.upper < 1.0
    }
}

fn score(data: &Behavior) -> Result<Report, String> {
    let mut times = [[0.; TOTAL]; 2];
    let mut ratios = [0.; TOTAL];
    let mut cpu = [0; 2];
    let mut zero = [0; 2];
    for (i, pair) in data.iter().flatten().enumerate() {
        ratios[i] = pair[1].wall / pair[0].wall;
        if !ratios[i].is_finite() || ratios[i] <= 0.0 {
            return Err("invalid wall ratio".into());
        }
        for (tier, obs) in pair.iter().enumerate() {
            times[tier][i] = obs.wall;
            cpu[tier] += obs.cpu;
            zero[tier] += usize::from(obs.cpu == 0);
        }
    }
    if cpu.iter().any(|&sum| sum < CPU_MIN) {
        return Err(format!("insufficient aggregate CPU ticks {cpu:?}"));
    }
    // Resample before sorting individual ratios for the point estimate.
    let upper = upper(&ratios);
    Ok(Report {
        wall: times.map(|mut a| median(&mut a)),
        cpu,
        zero,
        ratio: median(&mut ratios),
        upper,
    })
}

fn run() -> Result<bool, String> {
    let file = env::args_os().nth(1).ok_or("expected controls.tsv")?;
    let data = decode(&fs::read_to_string(file).map_err(|e| e.to_string())?)?;
    let mut pass = true;
    println!(
        "set\tbehavior\tcs_ns\tvm_ns\tmedian_ratio\tupper95\tcs_100ns\tvm_100ns\tcs_zero\tvm_zero\tpass"
    );
    for (set, sets) in data.iter().enumerate() {
        for (name, obs) in NAMES.iter().zip(sets) {
            let r = score(obs)?;
            pass &= r.passes();
            println!(
                "{}\t{}\t{:.4}\t{:.4}\t{:.9}\t{:.9}\t{}\t{}\t{}\t{}\t{}",
                set + 1,
                name,
                r.wall[0],
                r.wall[1],
                r.ratio,
                r.upper,
                r.cpu[0],
                r.cpu[1],
                r.zero[0],
                r.zero[1],
                r.passes()
            );
        }
    }
    Ok(pass)
}
fn main() -> ExitCode {
    match run() {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::from(2),
        Err(e) => {
            eprintln!("{e}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fmt::Write;

    fn fixture() -> String {
        let mut out = format!("{HEADER}\n");
        for set in 1..=2 {
            for launch in 1..=8 {
                for round in 0..76 {
                    let cs = (round % 4 == 0 || round % 4 == 3) == (launch % 2 == 1);
                    let start = round * 500_000;
                    let index = round % 19 - 10;
                    for tier in if cs { ["cs", "vm"] } else { ["vm", "cs"] } {
                        let cost = if tier == "cs" { 312_500 } else { 156_250 };
                        let time = if index < 0 {
                            "-"
                        } else if tier == "vm" {
                            "250.000"
                        } else {
                            "500.000"
                        };
                        writeln!(
                            out,
                            "{set}\t{launch}\t{round}\t{tier}\t{start}\t{}\t{}\t{index}\t{time}",
                            start + cost,
                            NAMES[(round / 19) as usize]
                        )
                        .unwrap();
                    }
                }
            }
        }
        out
    }
    #[test]
    fn control_integrity_and_timer_positions() {
        let text = fixture();
        let sets = decode(&text).unwrap();
        let data = &sets[1][2];
        assert_eq!(data[7][0][0].cpu, 312_500);
        assert_eq!(data[7][0][1].wall, 250.);
        assert!(decode(&text.replacen("\tcs\t", "\tvm\t", 1)).is_err());
        assert!(decode(&text.replacen("\t0\t312500", "\t5\t4", 1)).is_err());
        assert!(decode(&text.replacen("\t0\t312500", "\t0\t", 1)).is_err());
        assert!(decode(&text.replacen("250.000", "NaN", 1)).is_err());
        assert!(decode(&text.replacen("250.000", "0", 1)).is_err());
        assert!(decode(&text[..text.len() / 2]).is_err());
        assert!(decode(&(text + "extra")).is_err());
    }

    #[test]
    fn cpu_quantization_zeros_are_retained_but_insufficient_cpu_is_invalid() {
        let mut data = decode(&fixture()).unwrap()[0][0];
        for obs in &mut data[0] {
            obs[1].cpu = 0;
        }
        let r = score(&data).unwrap();
        assert_eq!(r.zero, [0, 9]);
        assert_eq!(r.cpu, [72 * 312_500, 63 * 156_250]);
        assert!(r.passes());
        for obs in data.iter_mut().flatten() {
            obs[1].cpu = 0;
        }
        assert!(score(&data).is_err());
    }

    #[test]
    fn each_start_order_is_stratified_and_whole_launches_stay_together() {
        let mut ratios = [0.; TOTAL];
        for (i, cluster) in ratios.chunks_exact_mut(9).enumerate() {
            cluster.fill(if i % 2 == 0 { 0.5 } else { 1.5 });
        }
        // Every bootstrap sample contains exactly half from each stratum.
        assert_eq!(upper(&ratios), 1.);
        let mut data = decode(&fixture()).unwrap()[0][0];
        for launch in &mut data[..2] {
            for pair in launch {
                pair[1].wall = 900.;
            }
        }
        let r = score(&data).unwrap();
        assert_eq!(r.ratio, 0.5);
        assert!(r.upper >= 1.);
        assert!(!r.passes());
    }
    #[test]
    fn no_pass_on_cpu_tie_or_reversal() {
        let mut r = Report {
            wall: [500., 400.],
            cpu: [10_000_000, 10_000_000],
            zero: [0, 0],
            ratio: 0.8,
            upper: 0.9,
        };
        assert!(!r.passes());
        r.cpu[1] += 1;
        assert!(!r.passes());
    }
}
