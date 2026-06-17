#include "lib.hpp"

namespace utils {
    int compute(int x) {
        return x * 3;
    }
}

namespace deep {
namespace inner {
    int nested_fn(int x) {
        return x + 100;
    }
}
}
