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

      # Adds `seal-config.src`, the Seal Config files with settings for the system.
      nixosModules.default = import ./nix/nixos.nix { inherit (self) packages; };

      # Adds `pkgs.sealconf`.
      overlays.default = final: _: { sealconf = final.callPackage ./package.nix { }; };

      checks = forEachSystem (system': {
        inherit (self.packages.${system'}) sealconf;
        example = self.packages.${system'}.sealconf.compile {
          template = ./tests/cases/check/ok/spec_example/template.slcft;
          config = ./tests/cases/check/ok/spec_example/config.slcf;
        };
        nixos =
          let
            # Declares an option, and adds a file that sets it.
            greeting =
              { lib, config, ... }:
              {
                imports = [ self.nixosModules.default ];
                options.my.greeting = lib.mkOption { type = lib.types.str; };
                config = {
                  seal-config.src = [ ./nix/example/greeting.slcf ];
                  environment.etc.greeting.text = config.my.greeting;
                };
              };
            # Declares users in the same way as Home Manager.
            homeManager =
              { lib, config, ... }:
              let
                user =
                  { config, ... }:
                  {
                    options.home.stateVersion = lib.mkOption { type = lib.types.str; };
                    options.home.note = lib.mkOption { type = lib.types.path; };
                    options.programs = lib.optionalAttrs (config.home.stateVersion != "") {
                      git.enable = lib.mkEnableOption "Git";
                    };
                  };
              in
              {
                options.home-manager = {
                  sharedModules = lib.mkOption {
                    type = lib.types.listOf lib.types.raw;
                    default = [ ];
                  };
                  users = lib.mkOption {
                    type = lib.types.attrsOf (
                      lib.types.submoduleWith { modules = [ user ] ++ config.home-manager.sharedModules; }
                    );
                    default = { };
                    visible = "shallow";
                  };
                };
              };
            system = nixpkgs.lib.nixosSystem {
              modules = [
                self.nixosModules.default
                greeting
                homeManager
                (
                  { pkgs, ... }:
                  {
                    seal-config.src = [
                      ./nix/example/system.slcf
                      ./nix/example/home.slcf
                    ];
                    seal-config.modules = [
                      greeting
                      homeManager
                    ];
                    environment.systemPackages = [ pkgs.hello ];
                    environment.etc."from.nix".text = "Nix";
                    nixpkgs.hostPlatform = "x86_64-linux";
                    boot.loader.grub.enable = false;
                    fileSystems."/" = {
                      device = "/dev/vda";
                      fsType = "ext4";
                    };
                  }
                )
              ];
            };
            inherit (system.config)
              environment
              home-manager
              networking
              users
              ;
          in
          assert import ./nix/test.nix { inherit (nixpkgs) lib; };
          assert networking.hostName == "laptop";
          assert
            networking.networkmanager.ensureProfiles.profiles.home == {
              connection = {
                id = "home";
                type = "ethernet";
                interface-name = "eth0";
              };
              ipv4.method = "auto";
            };
          assert system.config.boot.kernel.sysctl."net.ipv4.ip_forward";
          assert
            system.config.systemd.services.hello.serviceConfig.ExecStart == [
              "${system.pkgs.hello}/bin/hello --greeting=Hi"
            ];
          assert
            system.config.systemd.services.hello.serviceConfig.Environment
            == "TEMPLATE=${system.config.system.build.sealTemplate}";
          assert builtins.hasContext system.config.environment.etc."hello.info".source;
          assert system.config.services.openssh.settings.PermitRootLogin == "no";
          assert environment.etc.about.text == "laptop /home/sam Nix 26.11";
          # Paths are relative to the file that they are in, also in an imported one.
          assert environment.etc.note.text == "Note: Hello from Sam\n(${system.pkgs.hello})";
          assert
            map builtins.readFile system.config.systemd.services.hello.restartTriggers == [
              "Hello from the service\n"
              "Hello from Sam\n"
            ];
          assert nixpkgs.lib.all (
            path: builtins.hasContext path && nixpkgs.lib.hasPrefix builtins.storeDir path
          ) system.config.systemd.services.hello.restartTriggers;
          assert
            map (x: "${x.address}/${toString x.prefixLength}") networking.interfaces.eth0.ipv4.addresses == [
              "192.168.1.10/24"
              "10.0.0.5/8"
            ];
          assert users.users.sam.shell == system.pkgs.zsh;
          assert home-manager.users.sam.home.stateVersion == "26.11";
          assert home-manager.users.sam.programs.git.enable;
          assert builtins.readFile home-manager.users.sam.home.note == "Hello from Sam\n";
          assert environment.etc.greeting.text == "Hello from laptop";
          assert nixpkgs.lib.all (name: builtins.elem system.pkgs.${name} environment.systemPackages) [
            "hello"
            "git"
          ];
          # Evaluates the whole system, but does not build it.
          assert builtins.isString system.config.system.build.toplevel.drvPath;
          nixpkgs.legacyPackages.${system'}.emptyFile;
      });
    };
}
