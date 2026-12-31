# Seal Config for VS Code

- Shows mistakes in templates (`.slcft`) and configs (`.slcf`) while you type.
- Suggests fields, keys, variables and functions.
- Shows a field's type, default, range and comment when you point at it.
- Go to Definition jumps to where the template declares it.

These need the `sealconf` program. The rest works without it:

- Colours for templates, configs and compiled files (`.slcfc`).
- Comment toggling, and automatic closing of brackets and quotes.

## Install

Download `seal-config-vscode.vsix` from the
[releases](https://github.com/TheLinuxSeal/seal-config/releases). In VS Code, open the
Extensions view and choose **Install from VSIX** in its `...` menu.

To build it instead, run this in this folder. It needs [Node.js](https://nodejs.org).

```sh
npm install
npx @vscode/vsce package
code --install-extension seal-config-0.1.0.vsix
```

## Settings

- `sealconf.path`: the `sealconf` program, if it is not in `PATH`.
- `sealconf.template`: the template for configs that have none of their own. A config
  normally uses the template with the same name in the same folder: `game.slcf` uses
  `game.slcft`.
