# Proposed: `nixOption`

Not implemented yet. Once it is, the README describes it and this file goes away.

`nixOption("NAME")` gives the final value of an option of the system, as text. Like
`nixPackagePath`, it belongs to the NixOS module, not to the language, and its result can
only be joined to other text:

```
systemd.services.backup.serviceConfig.EnvironmentFile =
    nixOption("sops.secrets.backup.path");
environment.etc.about.text = "This is " + nixOption("networking.hostName") + "\n";
```

## When to use it

A config can already read a field that it sets itself, or that an imported file sets:
`networking.hostName`, without a function. That is better where it works: the compiler
checks the name and the type, and the value can be a number.

`nixOption` is for everything that the compiler cannot see:

- values that a Nix module or another file in `seal-config.src` sets;
- defaults, including those that NixOS calculates, such as `users.users.sam.home`;
- options that only NixOS sets, such as the path of a secret.

It gives the value after NixOS has merged all definitions, including `mkForce`.

## Names

The name is the full path from the top of the system, also inside `home-manager.users`.
Parts are separated by dots. Only a part that contains a dot itself needs quotes:

```
nixOption("home-manager.users.sam.home.homeDirectory")
nixOption("environment.etc.\"my.conf\".text")
```

## Values

| The option has | Result |
|---|---|
| text | the text |
| a number | its digits |
| `true` or `false` | `true` or `false` |
| a package | its path, as with `nixPackagePath` |
| a file | the path of its copy in the Nix store |
| `null`, a list or a block | an error |

The result is always text. It cannot be used for a field with another type, such as a
list of ports, because the compiler checks types before NixOS calculates any value.

## Mistakes

All of these stop the build. Messages name the option that is being set.

- **An unknown name:** ``there is no option `networking.hostNam` ``. Only NixOS can check
  this, so editors do not.
- **No value:** NixOS says that the option was accessed but has no value defined.
- **A loop:** two options that need each other have no value. Nix notices this and stops
  with `infinite recursion encountered`. That alone does not help, so each step is added
  to the message:

  ```
  … while `environment.etc.x.text` reads `users.motd` with `nixOption`
  … while `users.motd` reads `environment.etc.x.text` with `nixOption`
  error: infinite recursion encountered
  ```

  Reading another field of the same block is usually not a loop. Some loops go
  through NixOS itself, and then only some of the steps are from a config.

## Secrets

The path of a secret is safe to use. The secret itself is not: a value that ends up in
the system is in the Nix store, which every user of the computer can read. So
`nixOption` should read `sops.secrets.NAME.path`, never an option with a password.

## Left out

- **Numbers, lists and blocks as results.** They would need support in the compiler.
- **A default for missing options**, as in `nixOption("a.b", "c")`. It would also hide
  typing mistakes.
