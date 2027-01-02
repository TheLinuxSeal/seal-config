# Describes NixOS options as a Seal Config template.
{ lib }:

let
  # What a template says about an option, or null if a template cannot describe it:
  #   { kind = "value"; type; list; range; allowed; reference; }
  #   { kind = "object"; fields; rest; whole; }
  #   { kind = "collection"; item; }
  #   { kind = "list"; fields; } for a list of objects
  # `range` and `allowed`, a list of the allowed values, limit a value or the items of a
  # list. One of them or both are null.
  # A `reference` is a string that names a package or a file; see `convert`.
  # `rest` describes the other fields that an object accepts, or is null. It is a value
  # that is also `deep` if they can be nested to any depth. An object is `whole` if NixOS
  # does not declare its fields, so that it is a single definition.
  value = type: {
    kind = "value";
    inherit type;
    list = false;
    range = null;
    allowed = null;
    reference = false;
  };
  string = value "string";
  reference = string // {
    reference = true;
  };

  # Types can contain themselves, so stop at some point.
  maxDepth = 16;

  isAbsolute = type: lib.hasPrefix "absolute path" type.description;

  isSet =
    type:
    lib.elem type.name [
      "attrs"
      "attrsOf"
      "lazyAttrsOf"
      "submodule"
    ];

  between =
    type:
    let
      found = builtins.match ".*between (-?[0-9]+) and (-?[0-9]+) \\(both inclusive\\)" type.description;
    in
    value "i64"
    // {
      range = if found == null then null else "${lib.elemAt found 0}..${lib.elemAt found 1}";
    };

  simple = {
    bool = _: value "bool";
    boolByOr = _: value "bool";

    int = _: value "i64";
    signedInt8 = _: value "i8";
    signedInt16 = _: value "i16";
    signedInt32 = _: value "i32";
    unsignedInt = _: value "i64" // { range = "0..9223372036854775807"; };
    unsignedInt8 = _: value "u8";
    unsignedInt16 = _: value "u16";
    unsignedInt32 = _: value "u32";
    positiveInt = _: value "i64" // { range = "1..9223372036854775807"; };
    intBetween = between;

    float = _: value "f64";
    numberBetween = _: value "f64";
    numberNonnegative = _: value "f64";
    numberPositive = _: value "f64";

    str = _: string;
    nonEmptyStr = _: string;
    singleLineStr = _: string;
    separatedString = _: string;
    kernelParam = _: string;
    ipAddress = _: string;
    "passwdEntry str" = _: string;
    "passwdEntry path" = _: reference;

    path = type: if isAbsolute type then reference else string;
    package = _: reference;

    enum =
      type:
      let
        inherit (type.functor.payload) values;
        allowed = lib.unique values;
      in
      if values == [ ] then
        null
      else if lib.all lib.isString values then
        string // { inherit allowed; }
      else if lib.all lib.isInt values then
        value "i64" // { inherit allowed; }
      else
        null;
  };

  anything = value "any";
  open = rest: {
    kind = "object";
    fields = { };
    inherit rest;
    whole = true;
  };

  # Whether a type accepts plain values, and how deep its blocks are: 0 for no blocks, 1
  # for blocks of plain values, 2 for any depth. Less precise than `describeType`, but it
  # knows more types. Types can contain themselves, so this only looks two levels deep.
  accepts =
    let
      nothing = {
        values = false;
        blocks = 0;
      };
      values = nothing // {
        values = true;
      };
      go =
        level: type:
        let
          inherit (type) name;
          nested = type.nestedTypes or { };
          left = go level nested.left;
          right = go level nested.right;
          final = go level nested.finalType;
          element = go (level + 1) nested.elemType;
        in
        if name == "enum" then
          if lib.any (x: lib.isAttrs x || lib.isList x) type.functor.payload.values then nothing else values
        else if
          simple ? ${name}
          || lib.hasPrefix "strMatching " name
          || lib.elem name [
            "sysctl option value"
            "sysfs value"
            "systemd option"
            "udevValue"
          ]
        then
          values
        else if name == "nullOr" || name == "unique" then
          go level nested.elemType
        else if name == "either" then
          {
            values = left.values || right.values;
            blocks = lib.max left.blocks right.blocks;
          }
        else if name == "coercedTo" then
          if final != nothing then final else go level nested.coercedType
        else if name == "listOf" then
          if level >= 2 || element != nothing then values else nothing
        else if name == "attrsOf" || name == "lazyAttrsOf" then
          if level >= 2 then
            nothing // { blocks = 2; }
          else if element == nothing then
            nothing
          else
            nothing // { blocks = if element.blocks == 0 then 1 else 2; }
        else if
          lib.elem name [
            "attrs"
            "anything"
            "unspecified"
            "submodule"
          ]
        then
          nothing // { blocks = 2; }
        else
          nothing;
    in
    go 0;

  # Describes a type without exact types for its fields.
  loosely =
    type:
    let
      found = accepts type;
    in
    if found.blocks > 0 then
      open (anything // { deep = found.blocks == 2; })
    else if found.values then
      anything
    else
      null;

  # What a submodule accepts besides its options.
  rest =
    depth: type:
    let
      inherit (type) name;
      element = type.nestedTypes.elemType;
      exact = describeType (depth + 1) element;
      inside = accepts element;
      whole = accepts type;
    in
    if name == "nullOr" || name == "unique" then
      rest depth element
    else if name == "attrsOf" || name == "lazyAttrsOf" then
      if inside.blocks > 0 then
        anything // { deep = true; }
      else if exact != null && exact.kind == "value" then
        exact // { deep = false; }
      else if inside.values then
        anything // { deep = false; }
      else
        null
    else if whole.blocks > 0 then
      anything
      // {
        deep = whole.blocks == 2;
        # This type does not understand definitions inside it.
        bare = name == "attrs";
      }
    else
      null;

  # The limits of a value that fits one of two descriptions.
  limits = a: b: {
    range = if a.range == b.range then a.range else null;
    allowed =
      if a.allowed == null || b.allowed == null then null else lib.unique (a.allowed ++ b.allowed);
  };

  # A type that accepts either of two others. A field has one type, so options that
  # mix, for example, text and numbers cannot be described.
  either =
    a: b:
    if a == null || b == null || a.kind != "value" || b.kind != "value" then
      null
    else if a.type == b.type then
      a
      // limits a b
      // {
        # A list can also hold a single value.
        list = a.list || b.list;
        # Plain text could look like the name of a package.
        reference = a.reference && b.reference;
      }
    else if
      !a.list
      && !b.list
      &&
        lib.all
          (
            x:
            lib.elem x.type [
              "i64"
              "f64"
            ]
          )
          [
            a
            b
          ]
    then
      value "f64"
    else
      null;

  describeType =
    depth: type:
    let
      exact = describeExactly depth type;
    in
    if depth > maxDepth then
      null
    else if exact != null then
      exact
    else
      loosely type;

  describeExactly =
    depth: type:
    let
      inherit (type) name;
      nested = type.nestedTypes or { };
      inside = describeType (depth + 1);
      element = inside nested.elemType;
      exactElement = describeExactly (depth + 1) nested.elemType;
    in
    if depth > maxDepth then
      null
    else if simple ? ${name} then
      simple.${name} type
    else if lib.hasPrefix "strMatching " name then
      string
    else if name == "nullOr" || name == "unique" then
      exactElement
    else if name == "listOf" then
      if exactElement != null && exactElement.kind == "value" && !exactElement.list then
        exactElement
        // {
          list = true;
        }
      else if exactElement != null && exactElement.kind == "object" then
        {
          kind = "list";
          inherit (exactElement) fields rest;
        }
      else
        null
    else if name == "attrsOf" || name == "lazyAttrsOf" then
      if element == null then
        null
      # A collection's items cannot be collections themselves.
      else if element.kind == "collection" then
        {
          kind = "collection";
          item = open (
            if element.item.kind == "value" then
              element.item // { deep = false; }
            else
              anything // { deep = true; }
          );
        }
      # Some keys can have values and others blocks.
      else if exactElement == null && (accepts nested.elemType).values && element.kind == "object" then
        open (anything // { deep = true; })
      else
        {
          kind = "collection";
          item = element;
        }
    else if name == "either" then
      # Looking inside sets here would be useless, and slow for types that contain
      # themselves in several places.
      if isSet nested.left || isSet nested.right then
        null
      else
        either (describeExactly (depth + 1) nested.left) (describeExactly (depth + 1) nested.right)
    else if name == "coercedTo" then
      let
        final = describeExactly (depth + 1) nested.finalType;
        coerced = describeExactly (depth + 1) nested.coercedType;
        isValue = found: found != null && found.kind == "value";
      in
      if final == null then
        coerced
      # Values that NixOS would convert to an allowed one are allowed too.
      else if isValue final && isValue coerced && final.type == coerced.type then
        final // limits final coerced
      else
        final
    else if name == "submodule" then
      describeFields (depth + 1) (
        if nested ? freeformType then rest depth nested.freeformType else null
      ) (removeAttrs (type.getSubOptions [ "<name>" ]) [ "_freeformOptions" ])
    else
      null;

  # Describes a set of options, or one option.
  # `group` is what other fields a set of options accepts.
  describe =
    depth: group: options:
    if lib.isOption options then
      let
        visible = options.visible or true;
        found = describeType depth options.type;
      in
      if
        visible == false
        || (options.internal or false)
        || (options.readOnly or false)
        # The options inside it are hidden, often because it contains a whole system.
        # Check this before looking inside. Home Manager only hides its users to keep
        # them out of the NixOS manual.
        || (
          visible == "shallow"
          && options.type.getSubModules or null != null
          &&
            options.loc != [
              "home-manager"
              "users"
            ]
        )
        || found == null
      then
        null
      else
        found // { option = options; }
    else
      describeFields depth group options;

  describeFields =
    depth: rest: options:
    let
      # Fields of a set of options inside a submodule count as fields of the submodule.
      group = if rest != null && rest.deep then rest else null;
      fields = lib.filterAttrs (_: field: field != null) (
        lib.mapAttrs (_: describe depth group) (removeAttrs options [ "_module" ])
      );
    in
    if fields == { } && rest == null then
      null
    else
      {
        kind = "object";
        inherit fields rest;
        whole = false;
      };

  reserved = [
    "local"
    "obj"
    "in"
    "return"
    "true"
    "false"
    "bool"
    "string"
    "u8"
    "u16"
    "u32"
    "u64"
    "i8"
    "i16"
    "i32"
    "i64"
    "f32"
    "f64"
  ];
  key =
    name:
    if builtins.match "[A-Za-z_][A-Za-z0-9_]*" name != null && !lib.elem name reserved then
      name
    else
      "\"${lib.escape [ "\"" "\\" ] name}\"";

  # A string or an integer.
  literal =
    x:
    if lib.isString x then
      "\"${lib.replaceStrings [ "\"" "\\" "\n" "\r" "\t" ] [ "\\\"" "\\\\" "\\n" "\\r" "\\t" ] x}\""
    else
      toString x;

  text = x: if lib.isAttrs x then x.text or null else x;

  # The comment above a field, which editors show.
  comment =
    indent: field:
    let
      inherit (field) option;
      default = text (option.defaultText or null);
      lines =
        lib.optional ((option.description or null) != null) (lib.trim (text option.description))
        ++ [ "Type: ${option.type.description}" ]
        ++ lib.optional (lib.isString default) "Default: ${lib.trim default}";
    in
    lib.optionalString (field ? option) (
      lib.concatMapStrings (line: if line == "" then "${indent}//\n" else "${indent}// ${line}\n") (
        lib.splitString "\n" (lib.concatStringsSep "\n\n" lines)
      )
    );

  render =
    documented: options:
    let
      field =
        indent: path: field:
        let
          start = lib.optionalString documented (comment indent field) + indent;
          list = lib.optionalString field.list "[]";
          each = lib.optionalString field.list "each ";
          limit =
            if field.allowed != null then
              " ${each}in [${lib.concatMapStringsSep ", " literal field.allowed}]"
            else
              lib.optionalString (field.range != null) " ${each}in ${field.range}";
        in
        if field.kind == "value" then
          "${start}${field.type}${list}? ${path}${limit};\n"
        else if field.kind == "object" then
          "${start}obj ${path} {\n${body indent field}${indent}}\n"
        else if field.kind == "list" then
          "${start}obj[]? ${path} {\n${body indent field}${indent}}\n"
        else
          item indent start "${path}.[*]" field.item;
      # The items of a collection. The comment belongs to the collection.
      item =
        indent: start: path: found:
        if found.kind == "object" then
          "${start}obj ${path} {\n${body indent found}${indent}}\n"
        else
          start + lib.removePrefix indent (field indent path (removeAttrs found [ "option" ]));
      body =
        indent:
        { fields, rest, ... }:
        block "${indent}  " fields
        + lib.optionalString (rest != null) (
          "${indent}  ${rest.type}${lib.optionalString rest.list "[]"} "
          + "${if rest.deep then "[**]" else "[*]"};\n"
        );
      block = indent: fields: lib.concatStrings (lib.mapAttrsToList (n: field indent (key n)) fields);
    in
    builtins.unsafeDiscardStringContext (functions documented + block "" options.fields);

  # Text that only Nix can work out. The compiler leaves these marks in the values, and
  # `convert` replaces them.
  mark = builtins.fromJSON ''"\u0001"'';
  functions =
    documented:
    lib.optionalString documented ''
      // The folder of a package, for a path to something in it:
      // `nixPackagePath("hello") + "/bin/hello"`.
    ''
    + ''
      string nixPackagePath(string name) { return "\u{1}package:" + name + "\u{1}"; }
    ''
    + lib.optionalString documented ''
      // The path of a template with the options of this system, for editors.
    ''
    + ''
      string nixTemplate() { return "\u{1}template\u{1}"; }
    ''
    + lib.optionalString documented ''
      // Copies a file or a folder to the Nix store, and gives the path of the copy:
      // `nixFilePath("./backup.sh")`. Starts with `./` or `../`, and is relative to this file.
      // Every user of the computer can read the copy, so do not use it for secrets.
    ''
    + ''
      string nixFilePath(string path) { return "\u{1}file:" + path + "\u{1}"; }
    ''
    + lib.optionalString documented ''
      // The text in a file: `readFile("./motd.txt")`. Starts with `./` or `../`, and is
      // relative to this file. The text ends up in the Nix store, which every user of the
      // computer can read, so do not use it for secrets.
    ''
    + ''
      string readFile(string path) { return "\u{1}text:" + path + "\u{1}"; }
    ''
    + lib.optionalString documented ''
      // The final value of an option of this system, as text:
      // `nixOption("networking.hostName")`. Write a part that contains a dot in quotes:
      // `nixOption("environment.etc.\"my.conf\".text")`. Two options that read each other
      // are an error. Do not use it for an option that contains a password, because every
      // user of the computer can read the result.
    ''
    + ''
      string nixOption(string name) { return "\u{1}option:" + name + "\u{1}"; }
    '';

  # Adds to the messages of the compiler, which does not know about NixOS or the marks.
  explain = ''
    errors=$(cat)
    tr -d '\001' <<< "$errors"
    if grep -q 'unknown field' <<< "$errors"; then
      echo ${lib.escapeShellArg ''
        An unknown field can also be an option that needs Nix code. Set those in a Nix
        module; see "Configure NixOS" in the README.''}
    fi
    if grep -q -e 'unknown name `pkgs`' -e 'before `pkgs`' <<< "$errors"; then
      echo ${lib.escapeShellArg ''
        Nix's `pkgs` does not exist here. Write a package as text, like "git", or use
        nixPackagePath("git") for the path of its folder.''}
    fi
    if grep -q $'\001.*is not one of' <<< "$errors"; then
      echo ${lib.escapeShellArg ''
        The results of `nixOption`, `readFile` and similar functions cannot be used for an
        option that only accepts some values, because Nix calculates them after this check.
        Set such an option in a Nix module.''}
    fi
  '';

  # Turns a config that was checked against the template into option definitions.
  # `origins` says which of the `files` sets each value, as `sealconf --origins` does.
  # Leaves out objects that the config does not mention, because `{ }` can mean
  # something else to an option than not setting it.
  convert =
    {
      pkgs,
      # The paths of the config and the files that it imports.
      files,
      # The final values of all options, for `nixOption`.
      system ? { },
      # What `nixTemplate()` stands for.
      editorTemplate ? throw "there is no template for editors",
      # Applied to the value of every option, after the file that sets it.
      define ? _: value: value,
    }:
    options: config: origins:
    let
      # Something that only NixOS checks can come from several files. Then this names one of
      # them.
      index =
        origin:
        if lib.isInt origin then
          origin
        else
          lib.findFirst lib.isInt null (
            map index (if lib.isList origin then origin else lib.attrValues origin)
          );
      file =
        origin:
        let
          found = index origin;
        in
        lib.elemAt files (if found == null then 0 else found);
      package =
        path: name: message:
        lib.attrByPath (lib.splitString "." name)
          (throw "`${lib.showOption path}`: there is no package `${name}`${message}")
          pkgs;
      # Finds a file for `nixFilePath` or `readFile`, relative to the file that sets the value.
      find =
        from: path: function: name:
        let
          found = dirOf from + "/${name}";
          fail = message: throw "`${lib.showOption path}`: `${function}(\"${name}\")`: ${message}";
        in
        if !(lib.hasPrefix "./" name || lib.hasPrefix "../" name) then
          fail "the path must start with `./` or `../`"
        else if !builtins.pathExists found then
          fail "there is no such file next to `${baseNameOf from}`; in a flake, Git has to know the file, so run `git add` on it"
        else
          found;
      # The value of another option as text, for `nixOption`.
      read =
        path: name:
        let
          fail = message: throw "`${lib.showOption path}`: ${message}";
          part = "\"[^\"]*\"|[^.\"]+";
          valid = builtins.match "(${part})(\\.(${part}))*" name != null;
          parts = map lib.head (lib.filter lib.isList (builtins.split "(${part})" name));
          keys = map (
            key: if lib.hasPrefix "\"" key then lib.removePrefix "\"" (lib.removeSuffix "\"" key) else key
          ) parts;
          found = lib.attrByPath keys (fail "there is no option `${name}`") system;
        in
        if !valid then
          fail "`${name}` is not the name of an option; separate its parts with dots, and write a part that contains a dot in quotes"
        else
          # Without this, the error for options that read each other would not name them.
          builtins.addErrorContext "while `${lib.showOption path}` reads `${name}` with `nixOption`" (
            if lib.isStringLike found then
              "${found}"
            else if lib.isBool found || lib.isInt found || lib.isFloat found then
              builtins.toJSON found
            else if found == null then
              fail "`${name}` is `null`, which cannot become text"
            else
              fail "`${name}` is a ${
                if lib.isList found then
                  "list"
                else if lib.isAttrs found then
                  "block"
                else
                  "function"
              }, which cannot become text"
          );
      # Replaces the marks in any text inside a value.
      fill =
        path: origin: value:
        let
          parts = lib.splitString mark value;
          replace =
            index: part:
            let
              argument = prefix: lib.removePrefix prefix part;
            in
            if lib.mod index 2 == 0 then
              part
            else if lib.mod (lib.length parts) 2 == 0 then
              changed
            else if part == "template" then
              "${editorTemplate}"
            else if lib.hasPrefix "package:" part then
              let
                name = argument "package:";
                found = package path name "";
              in
              if lib.isStringLike found && !lib.isString found then
                "${found}"
              else
                throw "`${lib.showOption path}`: `${name}` is not a package"
            else if lib.hasPrefix "file:" part then
              let
                found = find (file origin) path "nixFilePath" (argument "file:");
              in
              "${builtins.path {
                path = found;
                name = lib.strings.sanitizeDerivationName (baseNameOf found);
              }}"
            else if lib.hasPrefix "option:" part then
              read path (argument "option:")
            else if lib.hasPrefix "text:" part then
              let
                name = argument "text:";
                found = find (file origin) path "readFile" name;
              in
              if builtins.readFileType found == "directory" then
                throw "`${lib.showOption path}`: `readFile(\"${name}\")`: this is a folder"
              else
                builtins.readFile found
            else
              changed;
          changed = throw "`${lib.showOption path}`: the results of `nixPackagePath`, `nixTemplate`, `nixFilePath`, `readFile` and `nixOption` can only be joined to other text";
        in
        if lib.isString value then
          # Not for the text of a file, which can be a script.
          lib.warnIf (lib.hasInfix "\${pkgs." value)
            "seal-config: `${lib.showOption path}` contains `\${pkgs.`, which stays text; use `nixPackagePath(\"name\")` for the path of a package"
            (if lib.length parts > 1 then lib.concatStrings (lib.imap0 replace parts) else value)
        else if lib.isList value then
          lib.imap0 (i: fill path (if lib.isInt origin then origin else lib.elemAt origin.items i)) value
        else if lib.isAttrs value then
          lib.mapAttrs (n: fill (path ++ [ n ]) (if lib.isInt origin then origin else origin.${n})) value
        else
          value;
      resolve =
        origin: path: name:
        if lib.hasPrefix "/" name || lib.hasInfix mark name then
          fill path origin name
        else if lib.hasPrefix "./" name || lib.hasPrefix "../" name then
          dirOf (file origin) + "/${name}"
        else
          package path name (
            if lib.hasInfix "\${" name then
              "; `\${...}` is Nix code, which Seal Config cannot run, but `nixPackagePath(\"name\")` gives the path of a package"
            else
              "; a file's path must start with `/`, `./` or `../`"
          );
      plain = _: value: value;
      # One definition for each file that sets some of these fields. Marking each field
      # would confuse types that check all of them at once.
      together =
        define: found: origin: convert:
        let
          # The path of a file can be text that depends on the Nix store, which names cannot.
          name = n: builtins.unsafeDiscardStringContext (toString (file origin.${n}));
          names = lib.groupBy name (lib.attrNames found);
          definition =
            names:
            define (file origin.${lib.head names}) (lib.genAttrs names (n: convert n found.${n} origin.${n}));
          definitions = map definition (lib.attrValues names);
        in
        if found == { } then
          { }
        else if lib.length definitions == 1 then
          lib.head definitions
        else
          lib.mkMerge definitions;
      go =
        define: path: field: found: origin:
        if field.kind == "object" && field.whole then
          together define found origin (n: go plain (path ++ [ n ]) field.rest)
        else if field.kind == "object" then
          lib.filterAttrs (n: v: !(field.fields ? ${n}) || field.fields.${n}.kind == "value" || v != { }) (
            lib.mapAttrs (
              n: v:
              let
                known = field.fields ? ${n};
                bare = !known && field.rest.bare or false;
              in
              go (if bare then plain else define) (path ++ [ n ]) (
                if known then field.fields.${n} else field.rest
              ) v origin.${n}
            ) found
          )
        else if field.kind == "collection" && (field.item.kind == "value" || field.item.whole or false) then
          together define found origin (n: go plain (path ++ [ n ]) field.item)
        else if field.kind == "collection" then
          lib.mapAttrs (n: v: go define (path ++ [ n ]) field.item v origin.${n}) found
        else if field.kind == "list" then
          # The list is one definition, which covers everything in its items.
          define (file origin.file) (
            lib.imap0 (
              i: v:
              go plain (path ++ [ (toString i) ]) (
                field
                // {
                  kind = "object";
                  whole = false;
                }
              ) v (lib.elemAt origin.items i)
            ) found
          )
        else if !field.reference then
          define (file origin) (fill path origin found)
        else if field.list then
          define (file origin) (map (resolve origin path) found)
        else
          define (file origin) (resolve origin path found);
    in
    go define [ ] options config origins;
in
{
  inherit convert explain;
  describe = describe 0 null;
  template = render false;
  documentedTemplate = render true;
}
