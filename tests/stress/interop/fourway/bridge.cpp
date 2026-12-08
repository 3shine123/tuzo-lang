#include "bridge.h"
#include <array>
#include <cstddef>
#include <optional>
#include <stdexcept>
#include <tuple>
#include <type_traits>
#include <variant>

namespace fourway {
namespace {
template<class T> class Adjustment {
public:
    explicit Adjustment(T delta) : delta_(delta) {}

    T add(T value) const { return value + delta_; }

    FourwayValue apply(FourwayValue value) const {
        struct Raise {};
        struct Lower {};
        const auto rule = value.tag < 0 ? std::variant<Raise, Lower>{Lower{}}
                                        : std::variant<Raise, Lower>{Raise{}};
        return std::visit([value, delta = delta_](auto mode) mutable {
            if constexpr (std::is_same_v<decltype(mode), Raise>) {
                value.count += delta;
                value.tag -= delta;
            } else {
                value.count -= delta;
                value.tag += delta;
            }
            return value;
        }, rule);
    }

private:
    T delta_;
};
}
}

extern "C" int cpp_step(int x) {
    return rust_step(fourway::Adjustment{3}.add(x)) + 9;
}

static_assert(sizeof(FourwayValue) == 16 && alignof(FourwayValue) == 8);
static_assert(offsetof(FourwayValue, count) == 0 && offsetof(FourwayValue, tag) == 4 &&
              offsetof(FourwayValue, scale) == 8);

extern "C" FourwayValue cpp_transform(FourwayValue value) {
    return rust_transform(fourway::Adjustment{3}.apply(value));
}

namespace fourway {
namespace {
class ScopeCount final {
public:
    explicit ScopeCount(int& count) : count_(count) {}
    ~ScopeCount() { ++count_; }
    ScopeCount(const ScopeCount&) = delete;
    ScopeCount& operator=(const ScopeCount&) = delete;

private:
    int& count_;
};

template<class... Ts> constexpr int sum(Ts... values) {
    return (0 + ... + values);
}

static_assert(sum(1, 2, 3) == 6);

std::optional<int> score(int value) {
    if (value < 0 || value > 100) return std::nullopt;
    const auto [first, last] = std::array{value, value + 1};
    return std::apply([](auto... parts) { return sum(parts...); }, std::tuple{first, last});
}
}
}

extern "C" int cpp_advanced(int value) {
    int destroyed = 0;
    int result;
    try {
        const fourway::ScopeCount scope{destroyed};
        const auto score = fourway::score(value);
        if (!score) throw std::invalid_argument{"value outside fixture range"};
        result = rust_advanced(*score);
    } catch (const std::invalid_argument&) {
        result = -10;
    }
    return result * 10 + destroyed;
}
