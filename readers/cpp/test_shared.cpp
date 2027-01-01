// Runs the cases that all readers share. See readers/tests/README.md.
//
// Arguments: "invalid" files..., "valid" files..., "load" files...
#include "sealconf.hpp"

#include <cstdio>
#include <cstring>
#include <fstream>
#include <functional>
#include <iostream>
#include <map>
#include <sstream>

using sealconfig::Config;

static int checks = 0;
static int failures = 0;

static void check(const std::string &name, const std::string &actual, const std::string &expected) {
    checks++;
    if (actual != expected) {
        failures++;
        std::cout << "FAILED " << name << "\n  expected: " << expected << "\n  actual:   " << actual
                  << "\n";
    }
}

static std::string read_file(const std::string &name) {
    std::ifstream file(name, std::ios::binary);
    if (!file) {
        throw std::runtime_error("cannot read " + name);
    }
    std::ostringstream text;
    text << file.rdbuf();
    return text.str();
}

static std::string sibling(const std::string &file, const std::string &extension) {
    return read_file(file.substr(0, file.size() - std::strlen(".slcfc")) + extension);
}

static std::string error_of(const std::function<void()> &action) {
    try {
        action();
    } catch (const sealconfig::Error &error) {
        return error.what();
    }
    return "no error";
}

template <class T> std::string show(T value) {
    return std::to_string(value);
}

static std::string show(bool value) {
    return value ? "true" : "false";
}

static std::string show(float value) {
    std::uint32_t bits;
    char text[16];
    std::memcpy(&bits, &value, sizeof(bits));
    std::snprintf(text, sizeof(text), "%08lx", static_cast<unsigned long>(bits));
    return text;
}

static std::string show(double value) {
    std::uint64_t bits;
    char text[32];
    std::memcpy(&bits, &value, sizeof(bits));
    std::snprintf(text, sizeof(text), "%016llx", static_cast<unsigned long long>(bits));
    return text;
}

static std::string show(const std::string &value) {
    // A key that is not an identifier is always quoted.
    return "\"" + sealconfig::quote_key(" " + value).substr(2);
}

template <class T> std::string show(const std::vector<T> &values) {
    std::string text = "[";
    for (std::size_t i = 0; i < values.size(); i++) {
        // The cast turns the elements of a vector<bool> into real bools.
        text += (i ? "," : "") + show(static_cast<const T &>(values[i]));
    }
    return text + "]";
}

using Run = std::function<std::string(const Config &, const std::string &)>;

template <class T> void add_type(std::map<std::string, Run> &types, const std::string &name) {
    types[name] = [](const Config &config, const std::string &path) {
        return show(config.get<T>(path));
    };
    types[name + "[]"] = [](const Config &config, const std::string &path) {
        return show(config.get<std::vector<T>>(path));
    };
}

static std::map<std::string, Run> all_types() {
    std::map<std::string, Run> types;
    add_type<std::uint8_t>(types, "u8");
    add_type<std::uint16_t>(types, "u16");
    add_type<std::uint32_t>(types, "u32");
    add_type<std::uint64_t>(types, "u64");
    add_type<std::int8_t>(types, "i8");
    add_type<std::int16_t>(types, "i16");
    add_type<std::int32_t>(types, "i32");
    add_type<std::int64_t>(types, "i64");
    add_type<float>(types, "f32");
    add_type<double>(types, "f64");
    add_type<bool>(types, "bool");
    add_type<std::string>(types, "string");
    types["contains"] = [](const Config &config, const std::string &path) {
        return show(config.contains(path));
    };
    types["object"] = [](const Config &config, const std::string &path) {
        return show(config.object(path).keys());
    };
    types["object[]"] = [](const Config &config, const std::string &path) {
        std::string text;
        for (const Config &object : config.objects(path)) {
            text += (text.empty() ? "" : ",") + show(object.keys());
        }
        return "[" + text + "]";
    };
    types["kind"] = [](const Config &config, const std::string &path) -> std::string {
        switch (config.kind(path)) {
            case sealconfig::Kind::Int: return "int";
            case sealconfig::Kind::Float: return "float";
            case sealconfig::Kind::Bool: return "bool";
            case sealconfig::Kind::String: return "string";
            case sealconfig::Kind::List: return "list";
            case sealconfig::Kind::Object: return "object";
        }
        return "unknown";
    };
    types["length"] = [](const Config &config, const std::string &path) {
        return show(config.length(path));
    };
    return types;
}

static void test_valid(const std::string &file) {
    static const std::map<std::string, Run> types = all_types();
    Config config = Config::load(file);
    std::istringstream lines(sibling(file, ".get"));
    std::string line;
    while (std::getline(lines, line)) {
        std::size_t first = line.find('\t');
        std::size_t second = line.find('\t', first + 1);
        std::string type = line.substr(0, first);
        std::string path = line.substr(first + 1, second - first - 1);
        std::string actual;
        try {
            actual = types.at(type)(config, path);
        } catch (const sealconfig::Error &error) {
            actual = std::string("error: ") + error.what();
        }
        check(file + ": " + type + " " + path, actual, line.substr(second + 1));
    }
}

static void test_other() {
    const std::string header = "//sealconf 1 " + std::string(64, '0') + "\n";

    // An object must keep working after everything else is gone.
    Config inner = Config::parse(header + "a{b{c=1;long=\"" + std::string(100, 'x') + "\"}}")
                       .object("a")
                       .object("b");
    check("kept alive", inner.get<std::string>("long"), std::string(100, 'x'));
    check("nested path", error_of([&] { inner.get<bool>("c"); }),
          "`a.b.c` should be bool, but is a number");

    std::vector<Config> items = Config::parse(header + "l=[{x=1},{x=2}]").objects("l");
    check("items kept alive", show(items.at(1).get<int>("x")), "2");
    check("path of an item", error_of([&] { items.at(1).get<bool>("x"); }),
          "`l.1.x` should be bool, but is a number");

    // Moving must not leave a config that crashes when used.
    Config moved = std::move(inner);
    check("moved to", show(moved.get<int>("c")), "1");
    check("moved from", show(inner.get<int>("c")), "1");
    const Config &same = moved;
    moved = same;
    check("assigned to itself", show(moved.contains("c")), "true");

    check("long", show(moved.get<long>("c")), "1");
    check("long long", show(moved.get<long long>("c")), "1");
    check("unsigned long long", show(moved.get<unsigned long long>("c")), "1");

    const std::string zero("a\0b", 3);
    Config config = Config::parse(header + "a=1;t=\"" + zero + "\";\"" + zero + "\"=2");
    check("zero byte in a value", show(config.get<std::string>("t") == zero), "true");
    check("zero byte in a key", show(config.keys().at(2) == zero), "true");
    check("zero byte in a path", error_of([&] { config.get<int>(zero); }),
          "invalid path: it contains a zero byte");
    check("zero byte in contains", show(config.contains(zero)), "false");
    check("zero byte in quote_key", error_of([&] { sealconfig::quote_key(zero); }),
          "invalid key: it contains a zero byte");
    check("quote_key", sealconfig::quote_key("a.b") + sealconfig::quote_key("ab"), "\"a.b\"ab");

    check("missing file", error_of([] { Config::load("no/such/file.slcfc"); }).substr(0, 20),
          "no/such/file.slcfc: ");
    check("bad hash", error_of([] { sealconfig::source_hash("x"); }),
          "1:1: not a compiled Seal Config file");
}

int main(int argc, char **argv) {
    std::string mode;
    for (int i = 1; i < argc; i++) {
        const std::string arg = argv[i];
        if (arg == "invalid" || arg == "valid" || arg == "load") {
            mode = arg;
        } else if (mode == "invalid") {
            const std::string text = read_file(arg);
            const std::string expected = sibling(arg, ".expected");
            check(arg, error_of([&] { Config::parse(text); }),
                  expected.substr(0, expected.size() - 1));
        } else if (mode == "valid") {
            test_valid(arg);
        } else {
            const std::string text = read_file(arg);
            check(arg, error_of([&] { Config::parse(text); }), "no error");
            check(arg, sealconfig::source_hash(text), text.substr(text.find('\n') - 64, 64));
        }
    }
    test_other();
    std::cout << checks << " checks, " << failures << " failures\n";
    return failures ? 1 : 0;
}
