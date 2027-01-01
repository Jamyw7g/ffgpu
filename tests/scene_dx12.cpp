// Compare the native DXIL example with CPU reference frames.
#include "../examples/native/d3d12.hpp"

static void run(const std::string &dir, bool warp, bool generic) {
    auto file = [&](const std::string &name) { return readBytes(dir + "/" + name); };
    auto frame = drawScene(dir, warp, generic);
    auto &actual = frame.color;
    auto &z = frame.depth;
    auto w = frame.width, h = frame.height;
    auto expected = file("expected.rgba"), expectedZ = file("expected.depth");
    if (expected.size() != actual.size() || expectedZ.size() != z.size())
        throw std::runtime_error("Bad CPU reference");
    unsigned bad = 0, badZ = 0;
    double sum = 0.;
    for (size_t n = 0; n < w * h; ++n) {
        int maxError = 0;
        for (size_t k = 4 * n; k < 4 * n + 4; ++k) {
            int delta = std::abs(actual[k] - expected[k]);
            maxError = std::max(maxError, delta);
            sum += delta;
        }
        bad += maxError > 3;
        float a, b;
        memcpy(&a, &z[n * 4], 4);
        memcpy(&b, &expectedZ[n * 4], 4);
        if (!std::isfinite(a) || a < 0 || a > 1)
            throw std::runtime_error("Invalid depth");
        badZ += std::abs(a - b) > 2e-5f;
    }
    double mean = sum / actual.size();
    std::cout << "D3D12 " << dir << " color=" << bad << " depth=" << badZ << " mean=" << mean << std::endl;
    if (bad > w * h / 200 || badZ > w * h / 200 || mean > 1.)
        throw std::runtime_error("CPU mismatch");
}

int main(int argc, char **argv) {
    bool warp = false, generic = false;
    int tested = 0;
    try {
        for (int i = 1; i < argc; ++i) {
            std::string arg = argv[i];
            if (arg == "--warp")
                warp = true;
            else if (arg == "--generic")
                generic = true;
            else {
                run(arg, warp, generic);
                tested++;
            }
        }
    } catch (const std::exception &e) {
        std::cerr << e.what() << std::endl;
        return 1;
    }
    return tested ? 0 : 2;
}
