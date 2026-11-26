// C++ exceptions (SEH-based unwinding in MinGW), destructors, STL containers, iostream.
#include <iostream>
#include <map>
#include <memory>
#include <stdexcept>
#include <string>
#include <vector>

struct Tracer {
    std::string name;
    explicit Tracer(std::string n) : name(std::move(n)) {}
    ~Tracer() { std::cout << "destroyed " << name << "\n"; }
};

static int depth(int n) {
    Tracer t("frame" + std::to_string(n));
    if (n == 0) throw std::runtime_error("thrown at depth 0");
    return depth(n - 1);
}

int main() {
    std::vector<int> v{3, 1, 2};
    std::map<std::string, int> m{{"seal", 1}, {"linux", 2}};
    std::cout << "vector size " << v.size() << ", map[linux]=" << m["linux"] << "\n";
    try {
        depth(2);
    } catch (const std::exception &e) {
        std::cout << "caught: " << e.what() << "\n";
    }
    try {
        throw 42;
    } catch (int x) {
        std::cout << "caught int " << x << "\n";
    }
    auto p = std::make_unique<Tracer>("unique");
    std::cout << "done\n";
    return 0;
}
