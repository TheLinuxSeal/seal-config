# Readers

Small libraries that load compiled Seal Config files (`.slcfc`). None of them has
dependencies, and all of them pass the same [shared tests](tests/README.md).

## Rust

Add `sealconf-reader = { path = "readers/rust" }` to your dependencies.

```rust
use sealconf_reader::{Config, quote_key};

let config = Config::load("game.slcfc")?;
let memory: u32 = config.get("max_mem_mb")?;
let name: &str = config.get("profiles.small.name")?;

let profiles = config.object("profiles")?;
for key in profiles.keys() {
    let distance: u8 = profiles.object(&quote_key(key))?.get("render_distance")?;
    println!("{key}: {distance}");
}
```

Test it with `cargo test -p sealconf-reader`.

## Java

Copy the `java/sealconf` folder into your sources. It needs Java 11 or later.

```java
import sealconf.Config;

Config config = Config.load(Path.of("game.slcfc"));
long memory = config.getU32("max_mem_mb");
String name = config.getString("profiles.small.name");

Config profiles = config.getObject("profiles");
for (String key : profiles.keys()) {
    int distance = profiles.getObject(Config.quoteKey(key)).getU8("render_distance");
    System.out.println(key + ": " + distance);
}
```

Java has no unsigned types, so `getU8` and `getU16` return `int`, `getU32` returns
`long`, and `getU64` returns `BigInteger`.

Test it with `readers/java/test.sh`.

## Python

Copy `python/sealconf_reader.py` into your project, or run
`pip install ./readers/python`. It needs Python 3.9 or later.

```python
from sealconf_reader import Config, quote_key

config = Config.load("game.slcfc")
memory = config.get_u32("max_mem_mb")
name = config.get_string("profiles.small.name")

profiles = config.get_object("profiles")
for key in profiles.keys():
    distance = profiles.get_object(quote_key(key)).get_u8("render_distance")
    print(f"{key}: {distance}")
```

Test it with `python3 readers/python/test_shared.py`.

## C

Copy `c/sealconf.h` and `c/sealconf.c` into your project. They need C99 and
nothing else, and the header also works from C++.

```c
#include "sealconf.h"

sealconf_error error;
sealconf *config = sealconf_load("game.slcfc", &error);
uint32_t memory;
if (!config || !sealconf_get_u32(config, "max_mem_mb", &memory, &error)) {
    fprintf(stderr, "%s\n", error.message);
    exit(1);
}

const sealconf *profiles = sealconf_get_object(config, "profiles", &error);
for (size_t i = 0; profiles && i < sealconf_key_count(profiles); i++) {
    char *key = sealconf_quote_key(sealconf_key(profiles, i).data);
    const sealconf *profile = key ? sealconf_get_object(profiles, key, &error) : NULL;
    uint8_t distance;
    if (profile && sealconf_get_u8(profile, "render_distance", &distance, &error)) {
        printf("%s: %d\n", key, distance);
    }
    free(key);
}
sealconf_free(config);
```

`sealconf_free` releases the config with all its objects and strings. Lists and
quoted keys are separate: release those with `free`. Error messages are cut at
511 bytes, and paths cannot contain zero bytes.

Test it with `readers/c/test.sh`.

## C++

Copy `cpp/sealconf.hpp`, `c/sealconf.h` and `c/sealconf.c` into your project. The
C++ part needs C++11; compile `sealconf.c` as C.

```cpp
#include "sealconf.hpp"

using sealconfig::Config;

Config config = Config::load("game.slcfc");
auto memory = config.get<std::uint32_t>("max_mem_mb");
auto name = config.get<std::string>("profiles.small.name");

Config profiles = config.object("profiles");
for (const std::string &key : profiles.keys()) {
    Config profile = profiles.object(sealconfig::quote_key(key));
    std::cout << key << ": " << profile.get<int>("render_distance") << "\n";
}
```

`get` also reads lists, as in `get<std::vector<float>>("sizes")`. Failures throw
`sealconfig::Error`. Memory is freed automatically, and an object stays valid even
after the config it came from is gone.

Test it with `readers/cpp/test.sh`.

## Optional fields

A template can declare a field as optional, as in `string? nickname;`. If nothing sets
it, the compiled file does not contain it, and reading it is an error. Check first
with `contains`, which every reader has (`sealconf_contains` in C).

## Lists

A number in a path selects an item of a list, counted from 0. To go through a list of
objects, such as `obj[] addresses { string address; }`, get all of its items at once:

```rust
// Rust
let first: &str = config.get("addresses.0.address")?;
for item in config.objects("addresses")? {
    println!("{}", item.get::<&str>("address")?);
}
```

```java
// Java
String first = config.getString("addresses.0.address");
for (Config item : config.getObjectList("addresses")) {
    System.out.println(item.getString("address"));
}
```

```python
# Python
first = config.get_string("addresses.0.address")
for item in config.get_object_list("addresses"):
    print(item.get_string("address"))
```

```c
/* C */
const sealconf **items;
size_t count;
if (sealconf_get_object_list(config, "addresses", &items, &count, &error)) {
    for (size_t i = 0; i < count; i++) {
        sealconf_string address;
        if (sealconf_get_string(items[i], "address", &address, &error)) {
            printf("%s\n", address.data);
        }
    }
    free(items);
}
```

```cpp
// C++
auto first = config.get<std::string>("addresses.0.address");
for (const Config &item : config.objects("addresses")) {
    std::cout << item.get<std::string>("address") << "\n";
}
```

`length` returns the number of items in a list of any kind (`sealconf_get_length` in C).

## Fields of unknown types

A template can accept fields that it does not declare, as in `any settings.[**];`. To look
through them, get the names with `keys` and ask for the kind of each value: an integer,
float, bool, string, list or object.

```python
# Python
from sealconf_reader import Kind, quote_key

settings = config.get_object("settings")
for key in settings.keys():
    path = quote_key(key)
    if settings.kind(path) is Kind.INT:
        print(key, settings.get_i64(path))
    elif settings.kind(path) is Kind.STRING:
        print(key, settings.get_string(path))
```

| Language | Function | Result |
|---|---|---|
| Rust | `config.kind(path)?` | `Kind::Int`, `Kind::Float`, ... |
| Java | `config.kind(path)` | `Config.Kind.INT`, `Config.Kind.FLOAT`, ... |
| Python | `config.kind(path)` | `Kind.INT`, `Kind.FLOAT`, ... |
| C | `sealconf_get_kind(config, path, &kind, &error)` | `SEALCONF_INT`, `SEALCONF_FLOAT`, ... |
| C++ | `config.kind(path)` | `sealconfig::Kind::Int`, `sealconfig::Kind::Float`, ... |

An integer can be larger than an `i64`, up to the `u64` maximum. A list can mix types. Use
`length`, then ask for the kind of each item, as in `names.0`.

## Checking for changes

A compiled file's header holds a hash of the template and config it was made
from. `source_hash` (Rust, Python and C++), `Config.sourceHash` (Java) and
`sealconf_source_hash` (C) return it.
