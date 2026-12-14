struct Scorer {
    state: u64,
}

impl Scorer {
    fn next_score(&mut self) -> usize {
        self.state ^= self.state << 13;
        self.state ^= self.state >> 7;
        self.state ^= self.state << 17;
        ((self.state ^ (self.state >> 23)) & 65535) as usize
    }
}

fn digest(mut scorer: Scorer) -> u64 {
    let mut counts = [0u32; 32768];
    for _ in 0..20000 {
        let score = scorer.next_score();
        if score >= 32768 {
            counts[score - 32768] += 1;
        }
    }
    let mut hash = 14695981039346656037u64;
    for (i, count) in counts.iter().enumerate() {
        for _ in 0..*count {
            hash = (hash ^ (i as u64 + 32768)).wrapping_mul(1099511628211);
        }
    }
    hash
}

fn main() {
    let args: Vec<_> = std::env::args().collect();
    if args.len() != 3 {
        std::process::exit(2);
    }
    let seed = args[1].parse::<u64>().unwrap_or(0);
    let batches = args[2].parse::<u64>().unwrap_or(0);
    if seed == 0 || !matches!(batches, 1 | 40) {
        std::process::exit(2);
    }
    let mut total = 0u64;
    for i in 0..batches {
        total = total.wrapping_mul(33).wrapping_add(digest(Scorer {
            state: seed.wrapping_add(i),
        }));
    }
    println!("{total}");
}
