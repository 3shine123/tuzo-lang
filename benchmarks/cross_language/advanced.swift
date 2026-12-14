protocol Scoring {
    mutating func score() -> UInt16
}

struct Scores: Scoring {
    var state: UInt64

    mutating func score() -> UInt16 {
        state ^= state << 13
        state ^= state >> 7
        state ^= state << 17
        return UInt16(truncatingIfNeeded: state ^ (state >> 23))
    }
}

func digest<S: Scoring>(_ scorer: S) -> UInt64 {
    var scorer = scorer
    let kept = (0..<20_000).map { _ in scorer.score() }
        .filter { $0 >= 32768 }.sorted()
    return kept.reduce(14695981039346656037) { ($0 ^ UInt64($1)) &* 1099511628211 }
}

let args = CommandLine.arguments
if args.count == 3, let seed = UInt64(args[1]), seed != 0,
   let count = Int(args[2]), count == 1 || count == 40 {
    print((0..<count).reduce(UInt64(0)) {
        $0 &* 33 &+ digest(Scores(state: seed &+ UInt64($1)))
    })
} else {
    fatalError("Expected a nonzero seed and batch count 1 or 40")
}
