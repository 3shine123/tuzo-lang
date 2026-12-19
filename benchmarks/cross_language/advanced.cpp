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
#if defined(SORT_STACK_CONTROL) || defined(SORT_STACK_INT_CONTROL)
#ifdef SORT_STACK_INT_CONTROL
    using Number = int;
#else
    struct Number { int value; };
#endif
    Number kept[20000];
    int count = 0;
    for (int i = 0; i < 20000; ++i) {
        int value = score();
        if (value >= 32768) {
#ifdef SORT_REPEATED_KEYS
            value = 32768 | (value & 31);
#endif
            kept[count++] = {value};
        }
    }
    auto values = std::ranges::subrange(kept, kept + count);
#ifdef SORT_STACK_INT_CONTROL
    std::ranges::sort(values);
    auto key = [](Number number) { return number; };
#else
    std::ranges::sort(values, std::ranges::less{}, &Number::value);
    auto key = [](Number number) { return number.value; };
#endif
    U64 hash = UINT64_C(14695981039346656037);
    for (Number number : values) {
        hash = (hash ^ key(number)) * UINT64_C(1099511628211);
    }
    return hash;
#else
    auto scores = std::vector<int>(20000);
    std::ranges::generate(scores, [&] { return score(); });
    auto kept = scores | std::views::filter([](int value) { return value >= 32768; })
        | std::ranges::to<std::vector>();
#ifdef SORT_REPEATED_KEYS
    for (int& value : kept) value = 32768 | (value & 31);
#endif
    std::ranges::sort(kept);
    return std::ranges::fold_left(kept, UINT64_C(14695981039346656037),
        [](U64 hash, int value) { return (hash ^ value) * UINT64_C(1099511628211); });
#endif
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
