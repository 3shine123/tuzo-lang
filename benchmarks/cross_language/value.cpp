#include <array>
#include <charconv>
#include <cstdio>
#include <string_view>

using U64 = unsigned long long;

struct Scorer {
    U64 state;

    unsigned nextScore() {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        return static_cast<unsigned>((state ^ (state >> 23)) & 65535);
    }
};

static U64 digest(Scorer scorer) {
    std::array<unsigned, 32768> counts{};
    for (int i = 0; i < 20000; ++i) {
        unsigned score = scorer.nextScore();
        if (score >= 32768) ++counts[score - 32768];
    }
    U64 hash = 14695981039346656037ULL;
    for (unsigned i = 0; i < counts.size(); ++i) {
        for (unsigned j = 0; j < counts[i]; ++j) {
            hash = (hash ^ (i + 32768)) * 1099511628211ULL;
        }
    }
    return hash;
}

int main(int argc, char **argv) {
    if (argc != 3) return 2;
    std::string_view text(argv[1]), batches(argv[2]);
    U64 seed = 0;
    auto [end, error] = std::from_chars(text.begin(), text.end(), seed);
    if (error != std::errc{} || end != text.end() || !seed || (batches != "1" && batches != "40")) return 2;
    U64 total = 0;
    for (int i = 0; i < (batches == "1" ? 1 : 40); ++i) {
        total = total * 33 + digest(Scorer{seed + static_cast<U64>(i)});
    }
    std::printf("%llu\n", total);
}
