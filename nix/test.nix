# Checks the template and the values for one option of each kind.
{ lib }:

let
  inherit (lib) mkOption types;
  tools = import ./options.nix { inherit lib; };
  option = type: mkOption { inherit type; };
  mark = builtins.fromJSON ''"\u0001"'';
  marked = text: mark + text + mark;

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
          modes = option (
            types.listOf (
              types.enum [
                "a"
                "say \"hi\" \\"
              ]
            )
          );
          level = option (
            types.nullOr (
              types.enum [
                1
                2
              ]
            )
          );
          # Accepts more than one of them does.
          two-modes = option (types.either (types.enum [ "a" ]) (types.listOf (types.enum [ "b" ])));
          mode-or-text = option (types.either (types.enum [ "a" ]) types.str);
          converted = option (types.coercedTo types.str lib.toLower (types.enum [ "a" ]));
          from-bool = option (types.coercedTo types.bool lib.boolToString (types.enum [ "true" ]));
          mode-of = option (types.attrsOf (types.enum [ "a" ]));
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

          # NixOS checks these itself.
          mixed = option (types.either types.int types.str);
          sets = option (types.listOf (types.attrsOf types.int));
          anything = option types.anything;
          json = option types.json;
          ini = option (types.attrsOf (types.attrsOf types.int));
          atoms = option (types.attrsOf (types.nullOr (types.either types.int types.str)));
          small = option (types.listOf (types.ints.between 1 5));
          open = option (
            types.submodule {
              freeformType = types.attrsOf types.anything;
              options.level = option types.int;
              options.group.known = option types.package;
            }
          );
          open-text = option (
            types.submodule {
              freeformType = types.attrsOf types.path;
              options.group.known = option types.int;
            }
          );
          open-attrs = option (types.submodule { freeformType = types.attrs; });

          # Left out of the template.
          function = option (types.functionTo types.str);
          raw = option types.raw;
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
      string nixPackagePath(string name) { return "\u{1}package:" + name + "\u{1}"; }
      string nixTemplate() { return "\u{1}template\u{1}"; }
      string nixFilePath(string path) { return "\u{1}file:" + path + "\u{1}"; }
      string readFile(string path) { return "\u{1}text:" + path + "\u{1}"; }
      string nixOption(string name) { return "\u{1}option:" + name + "\u{1}"; }
      obj anything {
        any [**];
      }
      any? atoms.[*];
      bool? "bool";
      string? converted;
      i64? count in 0..9223372036854775807;
      i64? documented;
      obj empty {
        string? unused;
      }
      string? file;
      string? "from-bool" in ["true"];
      obj ini.[*] {
        i64 [*];
      }
      obj json {
        any [**];
      }
      i64? level in [1, 2];
      string? maybe;
      any? mixed;
      string? mode in ["a", "b"];
      string? "mode-of".[*] in ["a"];
      string? "mode-or-text";
      string[]? modes each in ["a", "say \"hi\" \\"];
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
      obj open {
        obj group {
          string? known;
          any [**];
        }
        i64? level;
        any [**];
      }
      obj "open-attrs" {
        any [**];
      }
      obj "open-text" {
        obj group {
          i64? known;
        }
        string [*];
      }
      string? package;
      string? "package-or-text";
      string[]? packages;
      u16? port;
      u16[]? ports;
      f64? ratio;
      obj[]? routes.[*] {
        string? to;
      }
      any? sets;
      i64[]? small each in 1..5;
      string[]? "two-modes" each in ["a", "b"];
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
      mixed = 5;
      json.a.b = [ { file = "hello"; } ];
      # The fields come from two files.
      atoms._type = "merge";
      atoms.contents = [
        { a = 1; }
        { b = "./b"; }
      ];
      ini.a.x = 1;
      ini.b = { };
      open = {
        group.known = "HELLO";
        group.other = "hello";
        command = [
          "/store/folder/bin/x"
          1
        ];
        text = "a /template b";
        read = "x 5 0.5 true /store/folder";
        more.x = "./x";
        none = { };
      };
      open-text.x = /config/other/x;
      open-text.y = "/store/folder/y";
      open-attrs.a = 1;
    };
  };
  found = {
    template = tools.template described;
    values =
      tools.convert
        {
          editorTemplate = "/template";
          system = {
            a."b.c".d-e = "x";
            int = 5;
            float = 0.5;
            bool = true;
            package.outPath = "/store/folder";
          };
          pkgs = {
            hello = "HELLO";
            folder.outPath = "/store/folder";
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
          mixed = 5;
          anything = { };
          json.a.b = [ { file = "hello"; } ];
          atoms = {
            a = 1;
            b = "./b";
          };
          ini.a.x = 1;
          ini.b = { };
          open = {
            group.known = "hello";
            group.other = "hello";
            # What the functions in the template return.
            command = [
              "${marked "package:folder"}/bin/x"
              1
            ];
            text = "a ${marked "template"} b";
            read = lib.concatMapStringsSep " " (name: marked "option:${name}") [
              "a.\"b.c\".d-e"
              "int"
              "float"
              "bool"
              "package"
            ];
            more.x = "./x";
            none = { };
          };
          open-text.x = "./x";
          open-text.y = "${marked "package:folder"}/y";
          open-text.group = { };
          open-attrs.a = 1;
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
          mixed = 0;
          anything = { };
          json.a.b = {
            file = 1;
            items = [ { file = 1; } ];
          };
          atoms = {
            a = 0;
            b = 1;
          };
          ini.a.x = 0;
          ini.b = { };
          open = {
            group.known = 0;
            group.other = 1;
            command = 0;
            text = 0;
            read = 0;
            more.x = 0;
            none = { };
          };
          open-text.x = 1;
          open-text.y = 0;
          open-text.group = { };
          open-attrs.a = 0;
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
