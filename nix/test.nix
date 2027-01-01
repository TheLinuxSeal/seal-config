# Checks the template and the values for one option of each kind.
{ lib }:

let
  inherit (lib) mkOption types;
  tools = import ./options.nix { inherit lib; };
  option = type: mkOption { inherit type; };

  evaluated = lib.evalModules {
    modules = [
      {
        options = {
          bool = option types.bool;
          count = option types.ints.unsigned;
          nice = option (types.ints.between (-20) 19);
          port = option types.port;
          ports = option (types.listOf types.port);
          ratio = option types.number;
          mode = option (
            types.enum [
              "a"
              "b"
            ]
          );
          maybe = option (types.nullOr types.str);
          "with-hyphen"."in" = option types.str;
          one-or-more = option (types.either types.str (types.listOf types.str));
          file = option types.path;
          package = option types.package;
          packages = option (types.listOf types.package);
          # Text that is not the name of a package.
          package-or-text = option (types.either types.package types.str);
          words = option (types.attrsOf types.str);
          empty.unused = option types.str;
          users = option (
            types.attrsOf (
              types.submodule {
                options.shell = option types.package;
                options.nested.x = option types.int;
              }
            )
          );
          objects = option (
            types.listOf (
              types.submodule {
                options.x = option types.int;
                options.package = option types.package;
                options.empty.y = option types.int;
                options.inner = option (types.listOf (types.submodule { options.z = option types.int; }));
              }
            )
          );
          routes = option (types.attrsOf (types.listOf (types.submodule { options.to = option types.str; })));
          documented = mkOption {
            type = types.int;
            default = 1;
            defaultText = "one";
            description = "First line.\n\nLast line.";
          };

          # Left out of the template.
          mixed = option (types.either types.int types.str);
          sets = option (types.listOf (types.attrsOf types.int));
          anything = option types.anything;
          hidden = mkOption {
            type = types.int;
            visible = false;
          };
          internal = mkOption {
            type = types.int;
            internal = true;
          };
          fixed = mkOption {
            type = types.int;
            readOnly = true;
          };
          system = mkOption {
            type = types.submodule { options.x = throw "looked inside a shallow option"; };
            visible = "shallow";
          };
        };
      }
    ];
  };
  described = tools.describe evaluated.options;

  expected = {
    template = ''
      bool? "bool";
      i64? count in 0..9223372036854775807;
      i64? documented;
      obj empty {
        string? unused;
      }
      string? file;
      string? maybe;
      string? mode;
      i64? nice in -20..19;
      obj[]? objects {
        obj empty {
          i64? y;
        }
        obj[]? inner {
          i64? z;
        }
        string? package;
        i64? x;
      }
      string[]? "one-or-more";
      string? package;
      string? "package-or-text";
      string[]? packages;
      u16? port;
      u16[]? ports;
      f64? ratio;
      obj[]? routes.[*] {
        string? to;
      }
      obj users.[*] {
        obj nested {
          i64? x;
        }
        string? shell;
      }
      obj "with-hyphen" {
        string? "in";
      }
      string? words.[*];
    '';
    values = {
      bool = true;
      file = /config/here;
      package = "HELLO";
      packages = [
        "HELLO"
        "INNER"
        "/nix/store/x"
      ];
      package-or-text = "hello";
      objects = [
        {
          x = 1;
          package = "HELLO";
        }
        { package = /config/item; }
        { inner = [ { z = 2; } ]; }
      ];
      routes.a = [ { to = "b"; } ];
      routes.none = [ ];
      users.a.shell = "HELLO";
      users.b = { };
      # Relative to the file that it is in.
      users.c.shell = /config/other/shell;
    };
  };
  found = {
    template = tools.template described;
    values =
      tools.convert
        {
          pkgs = {
            hello = "HELLO";
            set.inner = "INNER";
          };
          files = [
            /config/main.slcf
            /config/other/part.slcf
          ];
        }
        described
        {
          bool = true;
          file = "./here";
          package = "hello";
          packages = [
            "hello"
            "set.inner"
            "/nix/store/x"
          ];
          package-or-text = "hello";
          objects = [
            {
              x = 1;
              package = "hello";
              empty = { };
            }
            {
              package = "../item";
              empty = { };
            }
            {
              inner = [ { z = 2; } ];
              empty = { };
            }
          ];
          routes.a = [ { to = "b"; } ];
          routes.none = [ ];
          empty = { };
          users.a = {
            shell = "hello";
            nested = { };
          };
          users.b.nested = { };
          users.c = {
            shell = "./shell";
            nested = { };
          };
          words = { };
        }
        {
          bool = 0;
          file = 0;
          package = 0;
          packages = 0;
          package-or-text = 0;
          objects = {
            file = 0;
            items = [
              {
                x = 0;
                package = 0;
                empty = { };
              }
              {
                package = 1;
                empty = { };
              }
              {
                inner = {
                  file = 0;
                  items = [ { z = 0; } ];
                };
                empty = { };
              }
            ];
          };
          routes.a = {
            file = 0;
            items = [ { to = 0; } ];
          };
          routes.none = {
            file = 0;
            items = [ ];
          };
          empty = { };
          users.a = {
            shell = 0;
            nested = { };
          };
          users.b.nested = { };
          users.c = {
            shell = 1;
            nested = { };
          };
          words = { };
        };
  };
  comment = ''
    // First line.
    //
    // Last line.
    //
    // Type: signed integer
    //
    // Default: one
    i64? documented;
  '';
in
assert lib.assertMsg (found.template == expected.template) "wrong template:\n${found.template}";
assert lib.assertMsg (found.values == expected.values)
  "wrong values: ${lib.generators.toPretty { } found.values}";
assert lib.assertMsg (lib.hasInfix comment (tools.documentedTemplate described)) "wrong comments";
true
