# A NixOS module that reads settings from Seal Config files.
{ packages }:

let
  module =
    {
      lib,
      config,
      options,
      pkgs,
      modulesPath,
      ...
    }:
    let
      cfg = config.seal-config;
      tools = import ./options.nix { inherit lib; };

      # The template cannot come from this system's own options: some of them need `pkgs`,
      # which depends on settings that the files could contain. So it comes from another
      # system with the same options, but without the files.
      base = import (modulesPath + "/../lib/eval-config.nix") {
        inherit lib;
        system = null;
        modules = cfg.modules ++ [
          this
          {
            # The modules may add files of their own.
            seal-config.src = lib.mkForce [ ];
            nixpkgs.hostPlatform = lib.mkOverride 1400 cfg.system;
            system.stateVersion = lib.mkOverride 1400 lib.trivial.release;
          }
          # Home Manager needs this to describe the options of its users. It does not end
          # up in the real system.
          (
            { options, ... }:
            {
              config = lib.optionalAttrs (options ? home-manager.sharedModules) {
                home-manager.sharedModules = [ { home.stateVersion = lib.mkOverride 1400 "25.05"; } ];
              };
            }
          )
        ];
      };
      described = tools.describe (removeAttrs base.options [ "seal-config" ]);
      template = builtins.toFile "nixos.slcft" (tools.template described);

      # The template with descriptions.
      editorTemplate = base.pkgs.writeText "nixos.slcft" (tools.documentedTemplate described);

      load =
        file:
        let
          loaded = packages.${cfg.system}.sealconf.load {
            inherit template;
            config = file;
            origins = true;
            unknownFieldHint = ''
              An unknown field can also be an option that needs Nix code. Set those in a Nix
              module; see "Configure NixOS" in the README.'';
          };
        in
        tools.convert {
          inherit pkgs editorTemplate;
          system = config;
          # The first is the config itself. The others are relative to it.
          files = [ file ] ++ map (name: dirOf file + "/${name}") (lib.tail loaded.files);
          # Lets error messages name the file.
          define =
            file: value:
            lib.mkDefinition {
              file = toString file;
              inherit value;
            };
        } described loaded.config loaded.origins;
      files = map load cfg.src;

      # NixOS has to know which groups of options this module sets before it can find out
      # which files there are, so this names all of them.
      groups = lib.attrNames (
        removeAttrs options [
          "_module"
          "seal-config"
        ]
      );
    in
    {
      options.seal-config = {
        src = lib.mkOption {
          type = lib.types.listOf lib.types.path;
          default = [ ];
          example = lib.literalExpression "[ ./system.slcf ]";
          description = "Seal Config files with settings for this system.";
        };
        modules = lib.mkOption {
          type = lib.types.listOf lib.types.raw;
          default = [ ];
          example = lib.literalExpression "[ ./my-desktop.nix ]";
          description = ''
            Modules that declare options which the files set. Options of NixOS itself do
            not need this. The modules must also be imported as usual.
          '';
        };
        system = lib.mkOption {
          type = lib.types.enum (lib.filter (lib.hasSuffix "-linux") (lib.attrNames packages));
          default = "x86_64-linux";
          example = "aarch64-linux";
          description = "The kind of computer that builds this system.";
        };
      };

      config = lib.mkMerge [
        (lib.genAttrs groups (
          group: lib.mkMerge (map (file: lib.mkIf (file ? ${group}) (file.${group} or { })) files)
        ))
        {
          system.build.sealTemplate = editorTemplate;
        }
      ];
    };

  this = {
    # Allows importing it more than once.
    key = "seal-config";
    imports = [ module ];
  };
in
this
