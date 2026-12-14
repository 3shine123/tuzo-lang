use std::process::ExitCode;

trait Scoring {
    fn score(&mut self) -> u16;
}

struct Scores(u64);

impl Scoring for Scores {
    fn score(&mut self) -> u16 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 ^ (self.0 >> 23)) as u16
    }
}

fn digest(mut scorer: impl Scoring) -> u64 {
    let mut kept: Vec<_> = std::iter::repeat_with(|| scorer.score())
        .take(20_000)
        .filter(|&value| value >= 32768)
        .collect();
    kept.sort_unstable();
    kept.into_iter().fold(14695981039346656037, |hash, value| {
        (hash ^ u64::from(value)).wrapping_mul(1099511628211)
    })
}

fn run() -> Result<u64, ()> {
    let args: Vec<_> = std::env::args().skip(1).collect();
    let [seed, batches] = args.as_slice() else { return Err(()) };
    let count = match batches.as_str() { "1" => 1, "40" => 40, _ => return Err(()) };
    let seed = seed.parse::<std::num::NonZeroU64>().map_err(|_| ())?.get();
    Ok((0..count).fold(0u64, |total, i| {
        total.wrapping_mul(33).wrapping_add(digest(Scores(seed.wrapping_add(i))))
    }))
}

fn main() -> ExitCode {
    match run() {
        Ok(total) => { println!("{total}"); ExitCode::SUCCESS }
        Err(()) => ExitCode::from(2),
    }
}
