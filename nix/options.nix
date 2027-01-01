# Describes NixOS options as a Seal Config template.
{ lib }:

let
  # What a template says about an option, or null if a template cannot describe it:
  #   { kind = "value"; type; list; range; reference; note; }
  #   { kind = "object"; fields; }
  #   { kind = "collection"; item; }
  #   { kind = "list"; fields; } for a list of objects
  # A `reference` is a string that names a package or a file; see `convert`.
  value = type: {
    kind = "value";
    inherit type;
    list = false;
    range = null;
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
      in
      if values == [ ] then
        null
      else if lib.all lib.isString values then
        string
      else if lib.all lib.isInt values then
        value "i64"
      else
        null;
  };

  # A type that accepts either of two others. A field has one type, so options that
  # mix, for example, text and numbers cannot be described.
  either =
    a: b:
    if a == null || b == null || a.kind != "value" || b.kind != "value" then
      null
    else if a.type == b.type then
      a
      // {
        # A list can also hold a single value.
        list = a.list || b.list;
        range = if a.range == b.range then a.range else null;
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
      inherit (type) name;
      nested = type.nestedTypes or { };
      inside = describeType (depth + 1);
      element = inside nested.elemType;
    in
    if depth > maxDepth then
      null
    else if simple ? ${name} then
      simple.${name} type
    else if lib.hasPrefix "strMatching " name then
      string
    else if name == "nullOr" || name == "unique" then
      element
    else if name == "listOf" then
      if element != null && element.kind == "value" && !element.list && element.range == null then
        element // { list = true; }
      else if element != null && element.kind == "object" then
        {
          kind = "list";
          inherit (element) fields;
        }
      else
        null
    else if name == "attrsOf" || name == "lazyAttrsOf" then
      # A collection's items cannot be collections themselves.
      if element == null || element.kind == "collection" then
        null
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
        either (inside nested.left) (inside nested.right)
    else if name == "coercedTo" then
      let
        final = inside nested.finalType;
      in
      if final != null then final else inside nested.coercedType
    else if name == "submodule" then
      describe (depth + 1) (removeAttrs (type.getSubOptions [ "<name>" ]) [ "_freeformOptions" ])
    else
      null;

  # Describes a set of options, or one option.
  describe =
    depth: options:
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
      let
        fields = lib.filterAttrs (_: field: field != null) (
          lib.mapAttrs (_: describe depth) (removeAttrs options [ "_module" ])
        );
      in
      if fields == { } then
        null
      else
        {
          kind = "object";
          inherit fields;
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
          range = lib.optionalString (field.range != null) " in ${field.range}";
        in
        if field.kind == "value" then
          "${start}${field.type}${list}? ${path}${range};\n"
        else if field.kind == "object" then
          "${start}obj ${path} {\n${block "${indent}  " field.fields}${indent}}\n"
        else if field.kind == "list" then
          "${start}obj[]? ${path} {\n${block "${indent}  " field.fields}${indent}}\n"
        else
          item indent start "${path}.[*]" field.item;
      # The items of a collection. The comment belongs to the collection.
      item =
        indent: start: path: found:
        if found.kind == "object" then
          "${start}obj ${path} {\n${block "${indent}  " found.fields}${indent}}\n"
        else
          start + lib.removePrefix indent (field indent path (removeAttrs found [ "option" ]));
      block = indent: fields: lib.concatStrings (lib.mapAttrsToList (n: field indent (key n)) fields);
    in
    builtins.unsafeDiscardStringContext (block "" options.fields);

  # Turns a config that was checked against the template into option definitions.
  # `origins` says which of the `files` sets each value, as `sealconf --origins` does.
  # Leaves out objects that the config does not mention, because `{ }` can mean
  # something else to an option than not setting it.
  convert =
    {
      pkgs,
      # The paths of the config and the files that it imports.
      files,
      # Applied to the value of every option, after the file that sets it.
      define ? _: value: value,
    }:
    options: config: origins:
    let
      file = lib.elemAt files;
      resolve =
        file: path: name:
        if lib.hasPrefix "/" name then
          name
        else if lib.hasPrefix "./" name || lib.hasPrefix "../" name then
          dirOf file + "/${name}"
        else
          lib.attrByPath (lib.splitString "." name)
            (throw "`${lib.showOption path}`: there is no package `${name}`; a file's path must start with `/`, `./` or `../`")
            pkgs;
      go =
        define: path: field: found: origin:
        if field.kind == "object" then
          lib.filterAttrs (n: v: field.fields.${n}.kind == "value" || v != { }) (
            lib.mapAttrs (n: v: go define (path ++ [ n ]) field.fields.${n} v origin.${n}) found
          )
        else if field.kind == "collection" then
          lib.mapAttrs (n: v: go define (path ++ [ n ]) field.item v origin.${n}) found
        else if field.kind == "list" then
          # The list is one definition, which covers everything in its items.
          define (file origin.file) (
            lib.imap0 (
              i: v:
              go (_: value: value) (path ++ [ (toString i) ]) (field // { kind = "object"; }) v (
                lib.elemAt origin.items i
              )
            ) found
          )
        else if !field.reference then
          define (file origin) found
        else if field.list then
          define (file origin) (map (resolve (file origin) path) found)
        else
          define (file origin) (resolve (file origin) path found);
    in
    go define [ ] options config origins;
in
{
  inherit convert;
  describe = describe 0;
  template = render false;
  documentedTemplate = render true;
}
