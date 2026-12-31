{
  description = "Seal Config, a typed configuration language";

  inputs.nixpkgs.url = "github:NixOS/nixpkgs/nixos-unstable";

  outputs =
    { self, nixpkgs }:
    let
      systems = [
        "x86_64-linux"
        "aarch64-linux"
        "aarch64-darwin"
      ];
      forEachSystem = nixpkgs.lib.genAttrs systems;
    in
    {
      packages = forEachSystem (system: rec {
        sealconf = nixpkgs.legacyPackages.${system}.callPackage ./package.nix { };
        default = sealconf;
      });

      # Adds `pkgs.sealconf`.
      overlays.default = final: _: { sealconf = final.callPackage ./package.nix { }; };

      checks = forEachSystem (system: {
        inherit (self.packages.${system}) sealconf;
        example = self.packages.${system}.sealconf.compile {
          template = ./tests/cases/check/ok/spec_example/template.slcft;
          config = ./tests/cases/check/ok/spec_example/config.slcf;
        };
      });
    };
}
