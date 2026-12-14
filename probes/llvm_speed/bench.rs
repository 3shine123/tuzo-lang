use std::{env, process::ExitCode, time::Instant};

const SAMPLE_COUNT: u32 = 1_048_576;

struct StressBench;

impl StressBench {
    fn chain(&self, mut value: u32, steps: u32) -> u32 {
        for _ in 0..steps {
            value ^= value << 13;
            value ^= value >> 17;
            value ^= value << 5;
        }
        value
    }

    fn scan(&self, samples: &mut [u32], passes: u32) -> u32 {
        let mut checksum = 0u32;
        for _ in 0..passes {
            for value in samples.iter_mut() {
                *value = (*value ^ (*value >> 16)).wrapping_mul(2_246_822_519);
                checksum = checksum.wrapping_add(*value);
            }
        }
        checksum
    }
}

fn main() -> ExitCode {
    let args: Vec<_> = env::args().skip(1).collect();
    let [mode, seed, rounds] = args.as_slice() else {
        return ExitCode::from(2);
    };
    let (Ok(seed), Ok(rounds)) = (seed.parse::<u32>(), rounds.parse::<u32>()) else {
        return ExitCode::from(2);
    };
    if rounds == 0 {
        return ExitCode::from(2);
    }
    if mode != "chain" && mode != "scan" {
        return ExitCode::from(2);
    }
    let bench = StressBench;
    let mut samples = Vec::new();
    if mode == "scan" {
        samples.reserve_exact(SAMPLE_COUNT as usize);
        samples.extend((0..SAMPLE_COUNT).map(|index| {
            seed.wrapping_add(index.wrapping_mul(2_654_435_761))
        }));
    }
    let start = Instant::now();
    let checksum = match mode.as_str() {
        "chain" => bench.chain(seed, rounds),
        "scan" => bench.scan(&mut samples, rounds),
        _ => unreachable!(),
    };
    let elapsed = start.elapsed().as_nanos();
    println!("{checksum} {elapsed}");
    ExitCode::SUCCESS
}
