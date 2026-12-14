#include <chrono>
#include <cstdint>
#include <iostream>
#include <string>
#include <string_view>
#include <vector>

constexpr std::size_t sample_count = 1048576;

class StressBench {
public:
    std::uint32_t chain(std::uint32_t value, int steps) const {
        for (int i = 0; i < steps; ++i) {
            value ^= value << 13;
            value ^= value >> 17;
            value ^= value << 5;
        }
        return value;
    }

    std::uint32_t scan(std::vector<std::uint32_t> &samples, int passes) const {
        std::uint32_t checksum = 0;
        for (int pass = 0; pass < passes; ++pass) {
            for (auto &value : samples) {
                value = (value ^ (value >> 16)) * 2246822519u;
                checksum += value;
            }
        }
        return checksum;
    }
};

int main(int argc, char **argv) {
    if (argc != 4) return 2;
    const std::string_view mode = argv[1];
    const auto seed = static_cast<std::uint32_t>(std::stoul(argv[2]));
    const auto rounds = std::stoi(argv[3]);
    if (rounds <= 0) return 2;

    if (mode != "chain" && mode != "scan") return 2;

    const StressBench bench;
    std::vector<std::uint32_t> samples;
    if (mode == "scan") {
        samples.reserve(sample_count);
        for (std::uint32_t index = 0; index < sample_count; ++index) {
            samples.push_back(seed + index * 2654435761u);
        }
    }
    const auto start = std::chrono::steady_clock::now();
    const auto checksum = mode == "scan" ? bench.scan(samples, rounds)
                                         : bench.chain(seed, rounds);
    const auto elapsed = std::chrono::steady_clock::now() - start;
    std::cout << checksum << ' '
              << std::chrono::duration_cast<std::chrono::nanoseconds>(elapsed).count() << '\n';
}
