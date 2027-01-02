# Editor support

`sealconf lsp` is a language server: any editor that supports the
[Language Server Protocol](https://microsoft.github.io/language-server-protocol/)
can use it to show mistakes while you type, suggest names, describe them, and jump
to where the template declares them. [Install `sealconf`](../README.md#install)
first.

A config is checked against the template with the same name in the same folder:
`game.slcf` uses `game.slcft`. For configs without one, set the `template` option.
If there is no template at all, only the syntax is checked.

A config that another one imports is checked as part of that one, if it is in the folder
that is open in the editor. Suggestions then start from the place of the import.

## VS Code

See [vscode](vscode/README.md). It also adds syntax highlighting.

## IntelliJ IDEA and other JetBrains IDEs

See [intellij](intellij/README.md).

## Kate

1. Copy [kate/sealconf.xml](kate/sealconf.xml), which adds the highlighting, to
   `~/.local/share/org.kde.syntax-highlighting/syntax/`, and restart Kate.
2. Turn on **LSP Client** in **Settings > Configure Kate > Plugins**.
3. Put the contents of [kate/settings.json](kate/settings.json) in **Settings >
   Configure Kate > LSP Client > User Server Settings**. If there is something there
   already, only add the `sealconf` entry to its `servers`.

Newer versions of Kate ask before they start `sealconf` for the first time. To set a
default template, add this to the `sealconf` entry:
`"initializationOptions": { "template": "/path/to/game.slcft" }`.

### Kate on NixOS

With the [NixOS module](../README.md#configure-nixos) and its overlay, installing `sealconf`
also adds the highlighting to Plasma 6. With
[plasma-manager](https://github.com/nix-community/plasma-manager) for Home Manager, the
rest can be in Seal Config too:

```
environment.systemPackages = ["sealconf"];

"home-manager".users.sam.programs.kate = {
    enable = true;
    lsp.customServers.sealconf = {
        command = ["sealconf", "lsp"];
        highlightingModeRegex = "^Seal Config$";
        url = "https://github.com/TheLinuxSeal/seal-config";
        initializationOptions.template = nixosTemplate();
    }
}
```

Keep all of `customServers` in one place: plasma-manager does not merge it. The template
is for configs that have none of their own next to them.

## Neovim 0.11 or later

```lua
vim.filetype.add({ extension = { slcft = "sealconf", slcf = "sealconf" } })
vim.lsp.config("sealconf", {
    cmd = { "sealconf", "lsp" },
    filetypes = { "sealconf" },
    -- init_options = { template = "/path/to/game.slcft" },
})
vim.lsp.enable("sealconf")
```

## Helix

In `languages.toml`:

```toml
[language-server.sealconf]
command = "sealconf"
args = ["lsp"]
# config = { template = "/path/to/game.slcft" }

[[language]]
name = "sealconf"
scope = "source.sealconf"
file-types = ["slcft", "slcf"]
comment-token = "//"
language-servers = ["sealconf"]
```

## Other editors

Start `sealconf lsp` for `.slcft` and `.slcf` files; it uses standard input and
output. The `template` option goes in `initializationOptions`, or in the `sealconf`
section of the settings.
