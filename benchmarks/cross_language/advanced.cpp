#include <algorithm>
#include <charconv>
#include <concepts>
#include <cstdint>
#include <cstdio>
#include <ranges>
#include <string_view>
#include <vector>

using U64 = std::uint64_t;

struct Scores {
    U64 state;
    int operator()() {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        return (state ^ (state >> 23)) & 65535;
    }
};

template<std::invocable<> Scorer>
U64 digest(Scorer score) {
    auto scores = std::vector<int>(20000);
    std::ranges::generate(scores, [&] { return score(); });
    auto kept = scores | std::views::filter([](int value) { return value >= 32768; })
        | std::ranges::to<std::vector>();
    std::ranges::sort(kept);
    return std::ranges::fold_left(kept, UINT64_C(14695981039346656037),
        [](U64 hash, int value) { return (hash ^ value) * UINT64_C(1099511628211); });
}

int main(int argc, char **argv) {
    if (argc != 3) return 2;
    std::string_view text(argv[1]), batches(argv[2]);
    U64 seed = 0;
    auto [end, error] = std::from_chars(text.begin(), text.end(), seed);
    if (error != std::errc{} || end != text.end() || !seed || (batches != "1" && batches != "40")) return 2;
    U64 total = 0;
    for (int i : std::views::iota(0, batches == "1" ? 1 : 40))
        total = total * 33 + digest(Scores{seed + i});
    std::printf("%llu\n", static_cast<unsigned long long>(total));
}
