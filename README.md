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
add profiles of their own. `in 0..3` limits a number. A field can also have a list of
allowed values, and `each in` checks every item of a list:

```
string quality = "medium" in ["low", "medium", "high"];
string[] outputs = ["screen"] each in ["screen", "file"];
```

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

## Several files

A config can import others, to split it up or to share parts of it:

```
// game.slcf
import("./graphics.slcf");                       // adds to the top level
profiles.small = import("./profiles/small.slcf");
profiles.[large, "My Profile"] = {
    import("./profiles/shared.slcf");            // adds to both profiles
    render_distance = 32;
}
```

Paths start with `./` or `../`, and are relative to the file that contains the import.
An import never overrides anything: setting the same field in two files is an error that
names both.

## Fields that the template does not know

A name that the template does not declare is normally a mistake. If your application
accepts other settings, for example to pass them on to another program, the template can
say so:

```
obj server {
    u16 port = 8080;
    any [*];              // other fields, one layer
}
any plugins.[**];         // fields at any depth
```

```
server = { port = 80; motd = "Hello"; }
plugins.chat.colors = { admin = "red"; levels = [1, 2, 3]; }
```

`port` is still checked. Write a type such as `string` instead of `any` to accept only that
type.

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

Both also read the files that the config imports. A mistake in the config stops the
build. `load` builds the config while Nix evaluates,
which needs `allow-import-from-derivation`; that is on by default. There is also
`overlays.default`, which adds `pkgs.sealconf`.

### Configure NixOS

Import the module, and list your Seal Config files in `seal-config.src`:

```nix
{
  inputs = {
    nixpkgs.url = "github:NixOS/nixpkgs/nixos-unstable";
    seal-config.url = "github:TheLinuxSeal/seal-config";
    seal-config.inputs.nixpkgs.follows = "nixpkgs";
  };

  outputs = { nixpkgs, seal-config, ... }: {
    nixosConfigurations.laptop = nixpkgs.lib.nixosSystem {
      modules = [
        seal-config.nixosModules.default
        ./hardware-configuration.nix
        { seal-config.src = [ ./system.slcf ]; }
      ];
    };
  };
}
```

```
networking.hostName = "laptop";
networking.interfaces.eth0.ipv4.addresses = [
    { address = "192.168.1.10"; prefixLength = 24; },
];
services.openssh.enable = true;
environment.systemPackages = ["git", "python3Packages.requests"];
programs.zsh.enable = true;
users.users.sam = {
    isNormalUser = true;
    extraGroups = ["wheel"];
    shell = "zsh";
}
system.stateVersion = "26.11";
```

You do not write a template. It is made from the options of your NixOS version, so it
always matches them. NixOS merges the files with each other and with your Nix modules
in the usual way, and any module can add files to `seal-config.src`.

- **Packages** are written as text, such as `"git"`. So are files: a path that starts
  with `./` or `../` is relative to the file it is written in, and what it leads to is
  copied to the Nix store.
- **Imports** work as in any config. In a flake, Git has to know the imported files too,
  so `git add` new ones.
- **Names** that contain a hyphen need quotes: `services."acme-dns".enable = true;`.
- **Lists** that are set in several files of `seal-config.src` or in Nix modules are
  joined, as NixOS always does. A file and everything that it imports count as one
  config, where a list can be set only once.
- **Settings that NixOS does not declare** work too, such as most `settings` and the
  profiles of NetworkManager. Only NixOS checks their values, and a typo in a name can go
  unnoticed. Text in them stays text: it does not become a package or a file.
- **Options with fixed choices**, such as `"yes"` or `"no"`, only accept those, and your
  editor suggests them. The functions below cannot be used for such an option, because Nix
  calculates their results after this check. Set it in a Nix module instead.
- **Paths inside a package** use a function: `nixPackagePath("git") + "/bin/git"`. It works
  in any text. Nix code such as `"${pkgs.git}/bin/git"` does not.
- **Your own files** have two functions, which also work in any text: `nixFilePath("./run.sh")`
  copies a file or a folder to the Nix store and gives the path of the copy, and
  `readFile("./motd.txt")` gives the text in a file. Paths are relative to the file that
  sets the option, and Git has to know these files too. Do not use them for passwords:
  every user of the computer can read the Nix store.
- **Values of other options** are text with `nixOption("users.users.sam.home")`. It gives
  the final value, also if a Nix module or NixOS itself sets it, such as the path of a
  secret: `nixOption("sops.secrets.wifi.path")`. Do not read an option that contains a
  password. Write a part with a dot in quotes: `nixOption("environment.etc.\"a.conf\".text")`.
  A field that your files set themselves needs no function: `networking.hostName`. That is
  better, because the compiler checks it, and it can also be a number.
- **Some options cannot be set** from Seal Config, because they need Nix code, such as
  `boot.kernelPackages`. Set those in a Nix module. Options also cannot be set to `null`,
  and one that accepts both a plain value and a block only accepts the block.
- **Options from other modules**, your own or another flake's, work after you also list
  the modules that declare them: `seal-config.modules = [ ./my-desktop.nix ];`.
- **Home Manager** is such a module, see [below](#home-manager).
- **On ARM**, set `seal-config.system = "aarch64-linux";`.
- The config is built while Nix evaluates, like `load` above.

The module does not install the `sealconf` command, which editors need. To install it, add
the overlay in a Nix module:

```nix
{ nixpkgs.overlays = [ seal-config.overlays.default ]; }
```

Then it is a package like any other, also in your Seal Config files:

```
environment.systemPackages = ["sealconf", "git"];
```

For suggestions, descriptions and error checking in your editor, put the template next
to the config, with the same name. Run this again after updating NixOS:

```sh
nix build .#nixosConfigurations.laptop.config.system.build.sealTemplate -o system.slcft
```

This file is only for the editor, so add it to `.gitignore`. If the settings of your editor
are in Seal Config too, `nixTemplate()` gives the path of a template that is always up to
date; see [Kate on NixOS](editors/README.md#kate-on-nixos).

#### Home Manager

With [Home Manager](https://github.com/nix-community/home-manager) in the inputs of your
flake, list its module twice, once for NixOS and once for the template:

```nix
modules = [
  seal-config.nixosModules.default
  home-manager.nixosModules.home-manager
  ./hardware-configuration.nix
  {
    seal-config.src = [ ./system.slcf ];
    seal-config.modules = [ home-manager.nixosModules.home-manager ];
  }
];
```

Then set its options in the same files. The name needs quotes because of the hyphen:

```
"home-manager".useGlobalPkgs = true;
"home-manager".users.sam = {
    home.stateVersion = "26.11";
    programs.git.enable = true;
}
```

The users must also exist in NixOS, like `users.users.sam` above. Each user can have a
file of their own:

```
"home-manager".users.sam = import("./people/sam.slcf");
```

Nix modules can configure the same user:

```nix
{ home-manager.users.sam.programs.git.settings.user.name = "Sam"; }
```

## More

- The [specification](SPEC.md) describes the whole language, including local
  variables, functions and the compiled format.
- `cargo test --workspace` tests the compiler and the Rust reader. The reader guide
  shows how to test the others.

## License

[MIT](LICENSE). You can use the readers in any program, including closed-source ones,
if you keep the copyright and license notice.
