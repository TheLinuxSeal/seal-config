# Seal Config for VS Code

[Seal Config](https://github.com/TheLinuxSeal/seal-config) is a config language with
typed templates.

- Shows mistakes in templates (`.slcft`) and configs (`.slcf`) while you type.
- Suggests fields, keys, variables and functions.
- Shows a field's type, default, range and comment when you point at it.
- Go to Definition jumps to where the template declares it.

These need the `sealconf` program. The rest works without it:

- Colours for templates, configs and compiled files (`.slcfc`).
- Comment toggling, and automatic closing of brackets and quotes.

## Install

1. [Install `sealconf`](https://github.com/TheLinuxSeal/seal-config#install).
2. Download `seal-config-vscode.vsix` from the
   [releases](https://github.com/TheLinuxSeal/seal-config/releases).
3. In VS Code, open the Extensions view and choose **Install from VSIX** in its `...`
   menu.

VS Code does not update the extension by itself. To update, install the newer file.

To build it instead, run this in this folder. It needs [Node.js](https://nodejs.org).

```sh
npm install
npx @vscode/vsce package
code --install-extension seal-config-*.vsix
```

## Settings

- `sealconf.path`: the `sealconf` program, if it is not in `PATH`.
- `sealconf.template`: the template for configs that have none of their own. A config
  normally uses the template with the same name in the same folder: `game.slcf` uses
  `game.slcft`.
