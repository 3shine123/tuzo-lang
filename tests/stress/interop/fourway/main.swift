@_cdecl("swift_step")
public func swiftStep(_ x: Int32) -> Int32 {
    tuzo_step(x) + 30
}

let actual = tuzo_run()
precondition(actual == 43, "expected 43, got \(actual)")
print("Swift -> Tuzo -> C++ -> Rust -> Swift -> Tuzo: \(actual)")

precondition(MemoryLayout<FourwayValue>.size == 16)
precondition(MemoryLayout<FourwayValue>.alignment == 8)
precondition(MemoryLayout<FourwayValue>.offset(of: \.count) == 0)
precondition(MemoryLayout<FourwayValue>.offset(of: \.tag) == 4)
precondition(MemoryLayout<FourwayValue>.offset(of: \.scale) == 8)
let transformed = tuzo_transform(FourwayValue(count: 7, tag: 2, scale: 1.25))
precondition(transformed.count == 11 && transformed.tag == -2 && transformed.scale == 2.5,
             "unexpected aggregate: \(transformed)")
let other = tuzo_transform(FourwayValue(count: -5, tag: 6, scale: -0.5))
precondition(other.count == -1 && other.tag == 3 && other.scale == -0.5,
             "unexpected aggregate: \(other)")
let lowered = tuzo_transform(FourwayValue(count: 4, tag: -5, scale: 3.0))
precondition(lowered.count == 2 && lowered.tag == -3 && lowered.scale == 6.0,
             "unexpected aggregate: \(lowered)")
print("Swift -> Tuzo -> C++ -> Rust: all 3 aggregate round-trips passed")

private protocol Accumulating: AnyObject {
    associatedtype Value: FixedWidthInteger
    func add(_ value: Value) -> Value
}

private enum Interop {
    final class Accumulator<Value: FixedWidthInteger>: Accumulating {
        private(set) var calls: Value = 0
        private(set) var total: Value = 0

        func add(_ value: Value) -> Value {
            calls += 1
            total += value
            return value + calls
        }
    }

    static func apply<T: Accumulating>(_ target: T, value: T.Value) -> T.Value {
        target.add(value)
    }
}

let accumulate: FourwayCallback = { context, value in
    let state = Unmanaged<Interop.Accumulator<Int32>>.fromOpaque(context!).takeUnretainedValue()
    return Interop.apply(state, value: value)
}
private let state = Interop.Accumulator<Int32>()
let callbackResult = withExtendedLifetime(state) {
    tuzo_call_twice(accumulate, Unmanaged.passUnretained(state).toOpaque(), 5)
}
precondition(callbackResult == 13 && state.calls == 2 && state.total == 16,
             "unexpected callback result: \(callbackResult), state: \(state)")
print("Swift -> Tuzo -> Swift: callback returned \(callbackResult) after \(state.calls) calls")

private enum ProbeError: Error {
    case mismatch(String, Int32, Int32)
}

@resultBuilder
private enum Probes {
    static func buildBlock(_ probes: Probe...) -> [Probe] { probes }
}

private struct Probe {
    let name: String
    let expected: Int32
    let run: () -> Int32

    func check() throws {
        let actual = run()
        guard actual == expected else { throw ProbeError.mismatch(name, actual, expected) }
    }
}

private func verify(@Probes _ probes: () -> [Probe]) throws -> Int {
    var checked = 0
    for probe in probes() {
        defer { checked += 1 }
        try probe.check()
    }
    return checked
}

let advanced = Result {
    try verify {
        Probe(name: "Tuzo async -> C++ RAII -> Rust batch", expected: 4417) { tuzo_advanced(3) }
        Probe(name: "Tuzo failed await and cleanup", expected: -294) { tuzo_advanced(-1) }
        Probe(name: "Tuzo async recovers after failure", expected: 4417) { tuzo_advanced(3) }
        Probe(name: "C++ exception and destructor", expected: -99) { cpp_advanced(-1) }
        Probe(name: "Rust negative input", expected: -20) { rust_advanced(-1) }
        Probe(name: "Rust overflow", expected: -20) { rust_advanced(Int32.max) }
        Probe(name: "Rust const-generic batch", expected: 18) { rust_advanced(5) }
        Probe(name: "Tuzo Foundation strings, containers, and bytes", expected: 1) { tuzo_foundation() }
    }
}
switch advanced {
case .success(let count): print("Advanced syntax: \(count) success and failure probes passed")
case .failure(let error): preconditionFailure("advanced probe failed: \(error)")
}
