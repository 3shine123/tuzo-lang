struct Scorer {
    var state: UInt64

    mutating func nextScore() -> Int {
        state ^= state << 13
        state ^= state >> 7
        state ^= state << 17
        return Int((state ^ (state >> 23)) & 65535)
    }
}

func digest(_ input: Scorer) -> UInt64 {
    var scorer = input
    var counts = [UInt32](repeating: 0, count: 32768)
    for _ in 0..<20000 {
        let score = scorer.nextScore()
        if score >= 32768 {
            counts[score - 32768] += 1
        }
    }
    var hash: UInt64 = 14695981039346656037
    for (i, count) in counts.enumerated() {
        for _ in 0..<count {
            hash = (hash ^ (UInt64(i) + 32768)) &* 1099511628211
        }
    }
    return hash
}

let args = CommandLine.arguments
guard args.count == 3, let seed = UInt64(args[1]), seed != 0,
      let batches = Int(args[2]), batches == 1 || batches == 40 else {
    fatalError("Expected a nonzero seed and 1 or 40 batches")
}
var total: UInt64 = 0
for i in 0..<batches {
    total = (total &* 33) &+ digest(Scorer(state: seed &+ UInt64(i)))
}
print(total)
