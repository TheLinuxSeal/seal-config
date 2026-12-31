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

## Checking for changes

A compiled file's header holds a hash of the template and config it was made
from. `source_hash` (Rust) and `Config.sourceHash` (Java) return it.
