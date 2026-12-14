const std = @import("std");

const Scores = struct {
    state: u64,

    fn score(self: *Scores) u16 {
        self.state ^= self.state << 13;
        self.state ^= self.state >> 7;
        self.state ^= self.state << 17;
        return @truncate(self.state ^ (self.state >> 23));
    }
};

fn digest(allocator: std.mem.Allocator, source: anytype) !u64 {
    var scorer = source;
    var kept = try std.ArrayList(u16).initCapacity(allocator, 20000);
    defer kept.deinit(allocator);
    for (0..20000) |_| {
        const value = scorer.score();
        if (value >= 32768) kept.appendAssumeCapacity(value);
    }
    std.mem.sort(u16, kept.items, {}, comptime std.sort.asc(u16));
    var hash: u64 = 14695981039346656037;
    for (kept.items) |value| hash = (hash ^ value) *% 1099511628211;
    return hash;
}

pub fn main(init: std.process.Init) !void {
    const args = try init.minimal.args.toSlice(init.arena.allocator());
    if (args.len != 3) return error.InvalidArguments;
    const seed = try std.fmt.parseInt(u64, args[1], 10);
    const count = try std.fmt.parseInt(usize, args[2], 10);
    if (seed == 0 or (count != 1 and count != 40)) return error.InvalidArguments;
    var total: u64 = 0;
    for (0..count) |i| {
        total = total *% 33 +% try digest(init.gpa, Scores{ .state = seed +% i });
    }
    var buffer: [128]u8 = undefined;
    var output = std.Io.File.stdout().writer(init.io, &buffer);
    try output.interface.print("{d}\n", .{total});
    try output.interface.flush();
}
