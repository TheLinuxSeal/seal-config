# Editor support

`sealconf lsp` is a language server: any editor that supports the
[Language Server Protocol](https://microsoft.github.io/language-server-protocol/)
can use it to show mistakes while you type, suggest names, and describe the field
under the cursor. [Install `sealconf`](../README.md#install)
first.

A config is checked against the template with the same name in the same folder:
`game.slcf` uses `game.slcft`. For configs without one, set the `template` option.
If there is no template at all, only the syntax is checked.

## VS Code

See [vscode](vscode/README.md). It also adds syntax highlighting.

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
