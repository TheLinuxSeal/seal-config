// Copyright (c) 2026 TheLinuxSeal
// SPDX-License-Identifier: MIT (the full text is in sealconf.h)

// Reads compiled Seal Config files (.slcfc). Needs C++11 and the C reader.
//
//     sealconfig::Config config = sealconfig::Config::load("game.slcfc");
//     std::string name = config.get<std::string>("profiles.small.name");
//
//     sealconfig::Config profiles = config.object("profiles");
//     for (const std::string &key : profiles.keys()) {
//         sealconfig::Config profile = profiles.object(sealconfig::quote_key(key));
//         std::cout << key << ": " << profile.get<int>("render_distance") << "\n";
//     }
//
// Paths separate keys with dots. A key that contains a dot or starts with a quote
// must be quoted, as in profiles."v1.0".name; quote_key does this. A number selects
// an item of a list, counted from 0, as in addresses.0.port.
//
// Everything here throws sealconfig::Error if it fails, except contains.
#ifndef SEALCONF_HPP
#define SEALCONF_HPP

#include "sealconf.h"

#include <cstddef>
#include <cstdint>
#include <cstdlib>
#include <memory>
#include <new>
#include <stdexcept>
#include <string>
#include <type_traits>
#include <utility>
#include <vector>

// Not `sealconf`, because that is the name of a type in the C reader.
namespace sealconfig {

// A compiled file is not valid, or a value is missing or does not fit.
class Error : public std::runtime_error {
  public:
    explicit Error(const std::string &message) : std::runtime_error(message) {
    }
};

// What a value is. An integer can also be read as a float.
enum class Kind {
    Int = SEALCONF_INT,
    Float = SEALCONF_FLOAT,
    Bool = SEALCONF_BOOL,
    String = SEALCONF_STRING,
    List = SEALCONF_LIST,
    Object = SEALCONF_OBJECT
};

namespace detail {

struct Free {
    void operator()(void *pointer) const {
        std::free(pointer);
    }
};

// The C functions for each type, as overloads.
#define SEALCONF_READERS(name, ctype)                                                              \
    inline bool read(const ::sealconf *config, const char *path, ctype *out,                       \
                     sealconf_error *error) {                                                      \
        return sealconf_get_##name(config, path, out, error);                                      \
    }                                                                                              \
    inline bool read_list(const ::sealconf *config, const char *path, ctype **out,                 \
                          std::size_t *count, sealconf_error *error) {                             \
        return sealconf_get_##name##_list(config, path, out, count, error);                        \
    }
SEALCONF_READERS(u8, std::uint8_t)
SEALCONF_READERS(u16, std::uint16_t)
SEALCONF_READERS(u32, std::uint32_t)
SEALCONF_READERS(u64, std::uint64_t)
SEALCONF_READERS(i8, std::int8_t)
SEALCONF_READERS(i16, std::int16_t)
SEALCONF_READERS(i32, std::int32_t)
SEALCONF_READERS(i64, std::int64_t)
SEALCONF_READERS(f32, float)
SEALCONF_READERS(f64, double)
SEALCONF_READERS(bool, bool)
SEALCONF_READERS(string, sealconf_string)
#undef SEALCONF_READERS

template <std::size_t Size, bool Signed> struct Integer;
template <> struct Integer<1, false> {
    using type = std::uint8_t;
};
template <> struct Integer<2, false> {
    using type = std::uint16_t;
};
template <> struct Integer<4, false> {
    using type = std::uint32_t;
};
template <> struct Integer<8, false> {
    using type = std::uint64_t;
};
template <> struct Integer<1, true> {
    using type = std::int8_t;
};
template <> struct Integer<2, true> {
    using type = std::int16_t;
};
template <> struct Integer<4, true> {
    using type = std::int32_t;
};
template <> struct Integer<8, true> {
    using type = std::int64_t;
};

template <class T> struct Unsupported : std::false_type {};

// Maps a C++ type to the type that the C reader uses for it. Integers go by size,
// so that `long` and `long long` both work wherever they are 64 bits.
template <class T, class = void> struct Item {
    static_assert(Unsupported<T>::value,
                  "get<T> needs an integer, float, double, bool or std::string, or a std::vector "
                  "of one of these");
};

template <class T>
struct Item<
    T, typename std::enable_if<std::is_integral<T>::value && !std::is_same<T, bool>::value
                               && !std::is_same<T, char>::value && !std::is_same<T, wchar_t>::value
                               && !std::is_same<T, char16_t>::value
                               && !std::is_same<T, char32_t>::value>::type> {
    using type = typename Integer<sizeof(T), std::is_signed<T>::value>::type;
    static T convert(type value) {
        return static_cast<T>(value);
    }
};

template <class T>
struct Item<T, typename std::enable_if<std::is_same<T, bool>::value || std::is_same<T, float>::value
                                       || std::is_same<T, double>::value>::type> {
    using type = T;
    static T convert(type value) {
        return value;
    }
};

template <> struct Item<std::string> {
    using type = sealconf_string;
    static std::string convert(type value) {
        return std::string(value.data, value.length);
    }
};

template <class T> struct Reader {
    static T get(const ::sealconf *config, const char *path) {
        typename Item<T>::type value;
        sealconf_error error;
        if (!read(config, path, &value, &error)) {
            throw Error(error.message);
        }
        return Item<T>::convert(value);
    }
};

template <class T> struct Reader<std::vector<T>> {
    static std::vector<T> get(const ::sealconf *config, const char *path) {
        using Raw = typename Item<T>::type;
        Raw *data = nullptr;
        std::size_t count = 0;
        sealconf_error error;
        if (!read_list(config, path, &data, &count, &error)) {
            throw Error(error.message);
        }
        std::unique_ptr<Raw, Free> owner(data);
        std::vector<T> items;
        items.reserve(count);
        for (std::size_t i = 0; i < count; i++) {
            items.push_back(Item<T>::convert(data[i]));
        }
        return items;
    }
};

// The C reader stops at a zero byte, which could make a wrong path look right.
inline bool has_zero_byte(const std::string &text) {
    return text.find('\0') != std::string::npos;
}

inline const char *checked_path(const std::string &path) {
    if (has_zero_byte(path)) {
        throw Error("invalid path: it contains a zero byte");
    }
    return path.c_str();
}

} // namespace detail

// A compiled config, or one of the objects inside it.
//
// Copies are cheap and share the same data, which is freed with the last of them.
// An object stays valid even after the config it came from is gone. The data never
// changes, so threads can share it.
class Config {
  public:
    static Config load(const std::string &file) {
        if (detail::has_zero_byte(file)) {
            throw Error("invalid file name: it contains a zero byte");
        }
        sealconf_error error;
        return own(sealconf_load(file.c_str(), &error), error);
    }

    static Config parse(const std::string &text) {
        sealconf_error error;
        return own(sealconf_parse(text.data(), text.size(), &error), error);
    }

    // Reads a value, checking that it fits. T can be an integer, float, double,
    // bool or std::string, or a std::vector of one of these.
    template <class T> T get(const std::string &path) const {
        return detail::Reader<T>::get(object_.get(), detail::checked_path(path));
    }

    // Finds an object inside this one.
    Config object(const std::string &path) const {
        sealconf_error error;
        const ::sealconf *found =
            sealconf_get_object(object_.get(), detail::checked_path(path), &error);
        if (!found) {
            throw Error(error.message);
        }
        // Points at the object, but keeps the whole config alive.
        return Config(std::shared_ptr<const ::sealconf>(object_, found));
    }

    // Finds every object in a list of objects.
    std::vector<Config> objects(const std::string &path) const {
        const ::sealconf **found = nullptr;
        std::size_t count = 0;
        sealconf_error error;
        if (!sealconf_get_object_list(object_.get(), detail::checked_path(path), &found, &count,
                                      &error)) {
            throw Error(error.message);
        }
        std::unique_ptr<const ::sealconf *, detail::Free> owner(found);
        std::vector<Config> items;
        items.reserve(count);
        for (std::size_t i = 0; i < count; i++) {
            items.push_back(Config(std::shared_ptr<const ::sealconf>(object_, found[i])));
        }
        return items;
    }

    // The number of items in a list of any kind.
    std::size_t length(const std::string &path) const {
        std::size_t count = 0;
        sealconf_error error;
        if (!sealconf_get_length(object_.get(), detail::checked_path(path), &count, &error)) {
            throw Error(error.message);
        }
        return count;
    }

    // What is at a path, for fields whose type the application does not know.
    Kind kind(const std::string &path) const {
        sealconf_kind found;
        sealconf_error error;
        if (!sealconf_get_kind(object_.get(), detail::checked_path(path), &found, &error)) {
            throw Error(error.message);
        }
        return static_cast<Kind>(found);
    }

    // Whether there is a value or an object at a path.
    bool contains(const std::string &path) const {
        return !detail::has_zero_byte(path) && sealconf_contains(object_.get(), path.c_str());
    }

    // The names directly inside this object, in the order of the file.
    std::vector<std::string> keys() const {
        std::vector<std::string> names;
        std::size_t count = sealconf_key_count(object_.get());
        names.reserve(count);
        for (std::size_t i = 0; i < count; i++) {
            sealconf_string key = sealconf_key(object_.get(), i);
            names.emplace_back(key.data, key.length);
        }
        return names;
    }

  private:
    explicit Config(std::shared_ptr<const ::sealconf> object) : object_(std::move(object)) {
    }

    static Config own(::sealconf *root, const sealconf_error &error) {
        if (!root) {
            throw Error(error.message);
        }
        // If this fails to allocate, it frees the root before throwing.
        std::shared_ptr<::sealconf> owner(root, sealconf_free);
        return Config(owner);
    }

    // Never null: without a move constructor, moving from a Config copies it.
    std::shared_ptr<const ::sealconf> object_;

  public:
    Config(const Config &) = default;
    Config &operator=(const Config &) = default;
};

// Writes a key so that it can be used in a path. The key cannot contain zero bytes.
inline std::string quote_key(const std::string &key) {
    if (detail::has_zero_byte(key)) {
        throw Error("invalid key: it contains a zero byte");
    }
    std::unique_ptr<char, detail::Free> quoted(sealconf_quote_key(key.c_str()));
    if (!quoted) {
        throw std::bad_alloc();
    }
    return quoted.get();
}

// Returns the source hash in a compiled file's header without reading the rest:
// SHA-256(SHA-256(template) || SHA-256(config)), in hexadecimal.
inline std::string source_hash(const std::string &text) {
    char hash[65];
    sealconf_error error;
    if (!sealconf_source_hash(text.data(), text.size(), hash, &error)) {
        throw Error(error.message);
    }
    return hash;
}

} // namespace sealconfig

#endif
