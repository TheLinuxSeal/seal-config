# Seal Config for JetBrains IDEs

For IntelliJ IDEA, PyCharm, CLion, RustRover and the other JetBrains IDEs, version
2026.3 or later. Android Studio does not support language servers.

- Shows mistakes in templates (`.slcft`) and configs (`.slcf`) while you type.
- Suggests names, describes them, and jumps to where they are declared.
- Colours, which also work for compiled files (`.slcfc`) and without `sealconf`.

## Install

The plugin is not in the marketplace yet. With Java 25, run this in this folder:

```sh
./gradlew buildPlugin
```

This downloads an IDE to build with. To use an installed one instead, add
`-PlocalIde=/path/to/idea`.

Then choose **Settings > Plugins > ⚙ > Install Plugin from Disk** and pick the file in
`build/distributions`.

If the IDE cannot find `sealconf`, set its path in **Settings > Tools > Seal Config**.
The default template for configs without their own is set there too.

## Test

Run `cargo build` in the repository, and then `./gradlew test` here.
