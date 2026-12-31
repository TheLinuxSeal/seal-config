# Seal Config for VS Code

- Shows mistakes in templates (`.slcft`) and configs (`.slcf`) while you type.
- Colours for both, and for compiled files (`.slcfc`).
- Comment toggling, and automatic closing of brackets and quotes.

Finding mistakes needs the `sealconf` program. Everything else works without it.

## Install

The extension is not in the marketplace yet. With [Node.js](https://nodejs.org), run
this in this folder:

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
