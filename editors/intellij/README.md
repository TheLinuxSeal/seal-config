# Seal Config for JetBrains IDEs

For IntelliJ IDEA, PyCharm, CLion, RustRover and the other JetBrains IDEs, version
2026.3 or later. Android Studio does not support language servers.

- Shows mistakes in templates (`.slcft`) and configs (`.slcf`) while you type.
- Suggests names, describes them, and jumps to where they are declared.
- Colours, which also work for compiled files (`.slcfc`) and without `sealconf`.

## Install

Download `seal-config-jetbrains.zip` from the
[releases](https://github.com/TheLinuxSeal/seal-config/releases). Then choose
**Settings > Plugins > ⚙ > Install Plugin from Disk** and pick that file.

If the IDE cannot find `sealconf`, set its path in **Settings > Tools > Seal Config**.
The default template for configs without their own is set there too.

## Build

With Java 25, run `./gradlew buildPlugin` in this folder. The plugin is then in
`build/distributions`. This downloads an IDE to build with; to use an installed one
instead, add `-PlocalIde=/path/to/idea`.

## Test

Run `cargo build` in the repository, and then `./gradlew test` here.
