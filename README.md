# Seal Config

[![Test](https://github.com/TheLinuxSeal/seal-config/actions/workflows/test.yml/badge.svg)](https://github.com/TheLinuxSeal/seal-config/actions/workflows/test.yml)

A typed configuration language. The developer writes a **template** with the types,
defaults and limits. The user writes a short **config** with only what they want to
change. The `sealconf` tool checks one against the other and writes a **compiled**
file with every final value, so the application has nothing left to work out.

Seal Config is a draft: the language and the compiled format can still change.

## Example

The template, `game.slcft`:

```
u32 max_mem_mb = 1024;

obj profiles.[small, large, *] = {
    string name = "Profile " + $key;
    u8 render_distance;
    u8 graphics_level = 0 in 0..3;
}
profiles.large.graphics_level = 2;
```

`[small, large, *]` means that `small` and `large` always exist, and that users can
add profiles of their own.

The config, `game.slcf`:

```
max_mem_mb = 2048;
profiles.small.render_distance = 16;
profiles.large.render_distance = profiles.small.render_distance * 4;
profiles."My Profile" = {
    render_distance = 12;
    name = "Laptop";
}
```

Compile it:

```sh
sealconf build game.slcft game.slcf -o game.slcfc
```

Then read it from your program, here in Python:

```python
from sealconf_reader import Config

config = Config.load("game.slcfc")
config.get_u8("profiles.large.render_distance")     # 64
config.get_string('profiles."My Profile".name')     # "Laptop"
```

Mistakes are found before the application starts, and reported together:

```
game.slcf:2:34: `profiles.small.render_distance`: 300 does not fit in `u8` (0 to 255)
game.slcf:6:22: `profiles."My Profile".graphics_level`: 7 is outside the range 0..3
```

## Install

Download `sealconf` for Linux, Windows or macOS from the
[releases](https://github.com/TheLinuxSeal/seal-config/releases), unpack it, and put the
program in a folder that is in your `PATH`. The programs are not signed, so Windows and
macOS may warn about them.

Or build it with a recent stable [Rust](https://rustup.rs), in a copy of this
repository:

```sh
cargo install --path . --locked
```

[Nix](#nix) users can use the flake.

## Use

```sh
sealconf check game.slcft game.slcf           # only look for mistakes
sealconf build game.slcft game.slcf           # print the compiled file
sealconf build game.slcft game.slcf -f yaml   # or json, toml, nix
```

Run `sealconf --help` for the rest.

## Readers

There are readers for **Rust, Java, Python, C and C++**, none with dependencies.
See the [reader guide](readers/README.md). For any other language, export to a
format that it can already read.

## Editor support

There are extensions for [VS Code](editors/vscode/README.md) and
[JetBrains IDEs](editors/intellij/README.md), and settings for
[Kate, Neovim and Helix](editors/README.md). They show mistakes, suggestions and
descriptions while you type. Other editors can too, through the language server in `sealconf lsp`.

## Nix

Add this repository to the inputs of your `flake.nix`:

```nix
inputs.seal-config.url = "github:TheLinuxSeal/seal-config";
```

`seal-config.packages.${system}.default` is the `sealconf` program. It also has two
functions:

```nix
let
  sealconf = seal-config.packages.${system}.default;
  files = { template = ./game.slcft; config = ./game.slcf; };
in {
  # Reads a config as a Nix value.
  memory = (sealconf.load files).max_mem_mb;

  # Compiles a config into a file. `format` can also be json, yaml, toml or nix.
  file = sealconf.compile (files // { format = "compiled"; });
}
```

A mistake in the config stops the build. `load` builds the config while Nix evaluates,
which needs `allow-import-from-derivation`; that is on by default. There is also
`overlays.default`, which adds `pkgs.sealconf`.

## More

- The [specification](SPEC.md) describes the whole language, including local
  variables, functions and the compiled format.
- `cargo test --workspace` tests the compiler and the Rust reader. The reader guide
  shows how to test the others.

## License

[MIT](LICENSE). You can use the readers in any program, including closed-source ones,
if you keep the copyright and license notice.
