let digits = 3000
let rounds = digits + 21
let slots = rounds * 10 / 3 + 1

func loopBenchmark(_ seed: UInt64) -> UInt64 {
    var value = seed
    for i: UInt64 in 0..<100_000_000 {
        value ^= value << 7
        value ^= value >> 9
        value &+= i
    }
    return value
}

func printPi() {
    var remainder = [Int32](repeating: 2, count: slots)
    var result: [UInt8] = []
    result.reserveCapacity(rounds + 2)
    remainder.withUnsafeMutableBufferPointer { values in
        var pending: UInt8 = 0
        var nines = 0
        for _ in 0..<rounds {
            var quotient: Int32 = 0
            for index in values.indices.reversed() {
                let i = Int32(index + 1)
                let x = 10 * values[index] + quotient * i
                let divisor = 2 * i - 1
                values[index] = x % divisor
                quotient = x / divisor
            }
            values[0] = quotient % 10
            quotient /= 10
            if quotient == 9 {
                nines += 1
            } else {
                let carry = quotient == 10
                result.append(48 + pending + (carry ? 1 : 0))
                while nines > 0 {
                    result.append(carry ? 48 : 57)
                    nines -= 1
                }
                pending = carry ? 0 : UInt8(quotient)
            }
        }
        result.append(48 + pending)
    }
    print("\(String(decoding: result[1..<2], as: UTF8.self)).\(String(decoding: result[2..<digits + 2], as: UTF8.self))")
}

func maze(_ width: Int, _ seed: UInt64) -> UInt64 {
    let cells = width * width
    return withUnsafeTemporaryAllocation(of: UInt8.self, capacity: 256 * 256) { grid in
        withUnsafeTemporaryAllocation(of: Int32.self, capacity: 256 * 256) { stack in
            grid.baseAddress!.initialize(repeating: 0, count: cells)
            grid[0] = 16
            stack[0] = 0
            var depth = 1
            var state = seed
            while depth > 0 {
                let cell = Int(stack[depth - 1])
                let x = cell % width
                let neighbors = SIMD4<Int32>(Int32(cell - 1), Int32(cell + 1), Int32(cell - width), Int32(cell + width))
                let valid = [x > 0, x + 1 < width, cell >= width, cell + width < cells]
                var choices = SIMD4<Int32>(repeating: 0)
                var count = 0
                for d in 0..<4 {
                    if valid[d] && grid[Int(neighbors[d])] == 0 {
                        choices[count] = Int32(d)
                        count += 1
                    }
                }
                if count == 0 { depth -= 1; continue }
                state ^= state << 13
                state ^= state >> 7
                state ^= state << 17
                let direction = Int(choices[Int(state % UInt64(count))])
                let next = Int(neighbors[direction])
                grid[cell] |= 1 << direction
                grid[next] = 16 | (1 << (direction ^ 1))
                stack[depth] = Int32(next)
                depth += 1
            }
            var hash: UInt64 = 14695981039346656037
            for i in 0..<cells { hash = (hash ^ UInt64(grid[i])) &* 1099511628211 }
            return hash
        }
    }
}

let args = CommandLine.arguments
let seed = UInt64(args[2])!
switch args[1] {
case "p": printPi()
case "l": print(loopBenchmark(seed))
default:
    let width = args[1] == "m" ? 64 : args[1] == "h" ? 256 : 128
    let count = args[1] == "b" ? 1000 : 1
    var result: UInt64 = 0
    for i in 0..<count { result = result &* 33 &+ maze(width, seed &+ UInt64(i)) }
    print(result)
}
