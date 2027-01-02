{
  lib,
  rustPlatform,
  runCommand,
}:

let
  cargo = lib.importTOML ./Cargo.toml;

  copyWithImports = import ./nix/imports.nix { inherit lib; };

  extensions = {
    compiled = "slcfc";
    json = "json";
    yaml = "yaml";
    toml = "toml";
    nix = "nix";
  };
in
rustPlatform.buildRustPackage (finalAttrs: {
  pname = "sealconf";
  inherit (cargo.package) version;

  src = lib.fileset.toSource {
    root = ./.;
    fileset = lib.fileset.unions [
      ./Cargo.toml
      ./Cargo.lock
      ./src
      ./tests
      ./readers/rust
      ./readers/tests
      ./editors/kate/sealconf.xml
    ];
  };
  cargoLock.lockFile = ./Cargo.lock;

  # Where Kate and other KDE programs look for highlighting.
  postInstall = ''
    install -Dm644 editors/kate/sealconf.xml \
      $out/share/org.kde.syntax-highlighting/syntax/sealconf.xml
  '';

  passthru = {
    # Compiles a config into a file in the Nix store. A mistake in the config stops
    # the build. `format` is compiled, json, yaml, toml or nix.
    compile =
      {
        template,
        config,
        format ? "compiled",
        name ? "config.${extensions.${format}}",
        # Whether to add which file sets each value; see `sealconf --help`.
        origins ? false,
        # Shown after the mistakes if a field is unknown.
        unknownFieldHint ? "",
      }:
      runCommand name { nativeBuildInputs = [ finalAttrs.finalPackage ]; } ''
        if ! sealconf build ${template} ${lib.escapeShellArg (copyWithImports config)} \
          -f ${format} ${lib.optionalString origins "--origins"} -o $out 2> errors; then
          cat errors >&2
          if grep -q 'unknown field' errors; then
            echo ${lib.escapeShellArg unknownFieldHint} >&2
          fi
          exit 1
        fi
        cat errors >&2
      '';

    # Reads a config as a Nix value. This builds the config while Nix evaluates,
    # which some setups turn off (`allow-import-from-derivation`).
    load =
      {
        template,
        config,
        origins ? false,
        unknownFieldHint ? "",
      }:
      import (
        finalAttrs.passthru.compile {
          inherit
            template
            config
            origins
            unknownFieldHint
            ;
          format = "nix";
        }
      );
  };

  meta = {
    description = "Compiler and language server for Seal Config";
    homepage = "https://github.com/TheLinuxSeal/seal-config";
    license = lib.licenses.mit;
    mainProgram = "sealconf";
  };
})
