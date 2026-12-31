{
  lib,
  rustPlatform,
  runCommand,
}:

let
  cargo = lib.importTOML ./Cargo.toml;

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
    ];
  };
  cargoLock.lockFile = ./Cargo.lock;

  passthru = {
    # Compiles a config into a file in the Nix store. A mistake in the config stops
    # the build. `format` is compiled, json, yaml, toml or nix.
    compile =
      {
        template,
        config,
        format ? "compiled",
        name ? "config.${extensions.${format}}",
      }:
      runCommand name { nativeBuildInputs = [ finalAttrs.finalPackage ]; } ''
        sealconf build ${template} ${config} -f ${format} -o $out
      '';

    # Reads a config as a Nix value. This builds the config while Nix evaluates,
    # which some setups turn off (`allow-import-from-derivation`).
    load =
      { template, config }:
      import (
        finalAttrs.passthru.compile {
          inherit template config;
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
