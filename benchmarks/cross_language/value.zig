const std = @import("std");

const Scorer = struct {
    state: u64,

    fn nextScore(self: *Scorer) u16 {
        self.state ^= self.state << 13;
        self.state ^= self.state >> 7;
        self.state ^= self.state << 17;
        return @truncate(self.state ^ (self.state >> 23));
    }
};

fn digest(input: Scorer) u64 {
    var scorer = input;
    var counts: [32768]u32 = @splat(0);
    for (0..20000) |_| {
        const score = scorer.nextScore();
        if (score >= 32768) counts[score - 32768] += 1;
    }
    var hash: u64 = 14695981039346656037;
    for (counts, 0..) |count, i| {
        for (0..count) |_| {
            hash = (hash ^ (@as(u64, i) + 32768)) *% 1099511628211;
        }
    }
    return hash;
}

pub fn main(init: std.process.Init) !void {
    const args = try init.minimal.args.toSlice(init.arena.allocator());
    if (args.len != 3) return error.InvalidArguments;
    const seed = try std.fmt.parseInt(u64, args[1], 10);
    const batches = try std.fmt.parseInt(usize, args[2], 10);
    if (seed == 0 or (batches != 1 and batches != 40)) return error.InvalidArguments;
    var total: u64 = 0;
    for (0..batches) |i| {
        total = total *% 33 +% digest(.{ .state = seed +% i });
    }
    var buffer: [128]u8 = undefined;
    var output = std.Io.File.stdout().writer(init.io, &buffer);
    try output.interface.print("{d}\n", .{total});
    try output.interface.flush();
}
