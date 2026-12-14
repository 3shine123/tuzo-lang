const std = @import("std");
const digits = 3000;
const rounds = digits + 21;
const slots = rounds * 10 / 3 + 1;

fn loopBenchmark(seed: u64) u64 {
    var value = seed;
    for (0..100_000_000) |i| {
        value ^= value << 7;
        value ^= value >> 9;
        value +%= i;
    }
    return value;
}

fn printPi(writer: *std.Io.Writer) !void {
    var remainder: [slots]i32 = undefined;
    @memset(&remainder, 2);
    var result: [rounds + 2]u8 = undefined;
    var length: usize = 0;
    var pending: u8 = 0;
    var nines: usize = 0;
    for (0..rounds) |_| {
        var quotient: i32 = 0;
        var index: usize = slots;
        while (index > 0) : (index -= 1) {
            const i: i32 = @intCast(index);
            const x = 10 * remainder[index - 1] + quotient * i;
            const divisor = 2 * i - 1;
            remainder[index - 1] = @rem(x, divisor);
            quotient = @divTrunc(x, divisor);
        }
        remainder[0] = @rem(quotient, 10);
        quotient = @divTrunc(quotient, 10);
        if (quotient == 9) {
            nines += 1;
        } else {
            const carry = quotient == 10;
            result[length] = '0' + pending + @intFromBool(carry);
            length += 1;
            while (nines > 0) : (nines -= 1) {
                result[length] = if (carry) '0' else '9';
                length += 1;
            }
            pending = if (carry) 0 else @intCast(quotient);
        }
    }
    result[length] = '0' + pending;
    try writer.print("{c}.{s}\n", .{ result[1], result[2 .. digits + 2] });
}

fn maze(width: i32, seed: u64) u64 {
    var grid: [256 * 256]u8 = undefined;
    var stack: [256 * 256]i32 = undefined;
    const cells = width * width;
    @memset(grid[0..@intCast(cells)], 0);
    grid[0] = 16;
    stack[0] = 0;
    var depth: usize = 1;
    var state = seed;
    while (depth > 0) {
        const cell = stack[depth - 1];
        const x = @rem(cell, width);
        const next = [4]i32{ cell - 1, cell + 1, cell - width, cell + width };
        const valid = [4]bool{ x > 0, x + 1 < width, cell >= width, cell + width < cells };
        var choices: [4]usize = undefined;
        var count: usize = 0;
        for (0..4) |d| {
            if (valid[d] and grid[@intCast(next[d])] == 0) {
                choices[count] = d;
                count += 1;
            }
        }
        if (count == 0) {
            depth -= 1;
            continue;
        }
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        const d = choices[state % count];
        grid[@intCast(cell)] |= @as(u8, 1) << @intCast(d);
        grid[@intCast(next[d])] = 16 | (@as(u8, 1) << @intCast(d ^ 1));
        stack[depth] = next[d];
        depth += 1;
    }
    var hash: u64 = 14695981039346656037;
    for (grid[0..@intCast(cells)]) |value| hash = (hash ^ value) *% 1099511628211;
    return hash;
}

pub fn main(init: std.process.Init) !void {
    const args = try init.minimal.args.toSlice(init.arena.allocator());
    if (args.len != 3) return error.InvalidArguments;
    const seed = try std.fmt.parseInt(u64, args[2], 10);
    if (seed == 0) return error.InvalidSeed;
    var buffer: [4096]u8 = undefined;
    var output = std.Io.File.stdout().writer(init.io, &buffer);
    const writer = &output.interface;
    const mode = args[1][0];
    if (mode == 'p') {
        try printPi(writer);
    } else {
        var result: u64 = 0;
        if (mode == 'l') {
            result = loopBenchmark(seed);
        } else {
            const width: i32 = if (mode == 'm') 64 else if (mode == 'h') 256 else 128;
            const count: usize = if (mode == 'b') 1000 else 1;
            for (0..count) |i| result = result *% 33 +% maze(width, seed +% i);
        }
        try writer.print("{d}\n", .{result});
    }
    try writer.flush();
}
