#include <algorithm>
#include <array>
#include <cstdint>
#include <cstdio>
#include <cstdlib>

using U64 = std::uint64_t;
constexpr int digits = 3000;
constexpr int rounds = digits + 21;
constexpr int slots = rounds * 10 / 3 + 1;
constexpr int max_cells = 256 * 256;

U64 loop_benchmark(U64 value) {
    for (U64 i = 0; i < 100000000; ++i) {
        value ^= value << 7;
        value ^= value >> 9;
        value += i;
    }
    return value;
}

void print_pi() {
    std::array<int, slots> remainder;
    remainder.fill(2);
    std::array<char, rounds + 2> result;
    int length = 0, pending = 0, nines = 0;
    for (int j = 0; j < rounds; ++j) {
        int quotient = 0;
        for (int i = slots; i > 0; --i) {
            int x = 10 * remainder[i - 1] + quotient * i;
            int divisor = 2 * i - 1;
            remainder[i - 1] = x % divisor;
            quotient = x / divisor;
        }
        remainder[0] = quotient % 10;
        quotient /= 10;
        if (quotient == 9) {
            ++nines;
        } else {
            bool carry = quotient == 10;
            result[length++] = '0' + pending + carry;
            while (nines > 0) {
                result[length++] = carry ? '0' : '9';
                --nines;
            }
            pending = carry ? 0 : quotient;
        }
    }
    result[length++] = '0' + pending;
    if (length < digits + 2) std::abort();
    std::printf("%c.%.*s\n", result[1], digits, result.data() + 2);
}

U64 maze(int width, U64 state) {
    std::array<unsigned char, max_cells> grid;
    std::array<int, max_cells> stack;
    int cells = width * width;
    std::fill_n(grid.begin(), cells, 0);
    grid[0] = 16;
    stack[0] = 0;
    int depth = 1;
    while (depth > 0) {
        int cell = stack[depth - 1], x = cell % width;
        int next[] = {cell - 1, cell + 1, cell - width, cell + width};
        bool valid[] = {x > 0, x + 1 < width, cell >= width, cell + width < cells};
        int choices[4], count = 0;
        for (int d = 0; d < 4; ++d) {
            if (valid[d] && grid[next[d]] == 0) choices[count++] = d;
        }
        if (count == 0) {
            --depth;
            continue;
        }
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        int d = choices[state % count];
        grid[cell] |= 1 << d;
        grid[next[d]] = 16 | (1 << (d ^ 1));
        stack[depth++] = next[d];
    }
    U64 hash = 14695981039346656037ULL;
    for (int i = 0; i < cells; ++i) hash = (hash ^ grid[i]) * 1099511628211ULL;
    return hash;
}

int main(int argc, char **argv) {
    if (argc != 3) return 2;
    U64 seed = std::strtoull(argv[2], nullptr, 10);
    if (seed == 0) return 2;
    char mode = argv[1][0];
    if (mode == 'p') {
        print_pi();
        return 0;
    }
    U64 result = 0;
    if (mode == 'l') {
        result = loop_benchmark(seed);
    } else {
        int width = mode == 'm' ? 64 : mode == 'h' ? 256 : 128;
        int count = mode == 'b' ? 1000 : 1;
        for (int i = 0; i < count; ++i) result = result * 33 + maze(width, seed + i);
    }
    std::printf("%llu\n", static_cast<unsigned long long>(result));
}
