# Seal Config Specification

Status: draft, format version 1

## 1. Overview

There are three kinds of file:

| File | Extension | Written by | Contains |
|---|---|---|---|
| **Template** | `.slcft` | the developer | types, defaults, constraints, shared functions |
| **Config** | `.slcf` | the user | values, which may be calculated |
| **Compiled** | `.slcfc` | the compiler | every final value, with nothing left to compute |

```
template + config -> compiler -> compiled file -> application
```

The extensions are a convention; the compiler does not check them.

The compiler does all merging, evaluation and checking. The application reads
only the compiled file. The compiled file is a cache: the template and config
remain the source of truth.

### Example

Template:

```
local string profile_prefix = "Profile ";

u32 max_mem_mb;

obj profiles.[small, medium, max, *] = {
    string name = profile_prefix + $key;
    u8 render_distance;
    u8 graphics_level = 0 in 0..3;
}

profiles.small.name  = profile_prefix + "Small";
profiles.medium.name = profile_prefix + "Medium";
profiles.max.name    = profile_prefix + "Max";
profiles.[medium, max].graphics_level = 2;
```

Config:

```
max_mem_mb = 2048;
profiles.small = {
    render_distance = 16;
}
profiles.medium.render_distance = 32;
profiles.max = {
    render_distance = 64;
    name = "Largest Render Distance Ever";
}
profiles."My Profile".render_distance = 12;
```

Compiled (the body is a single line):

```
//sealconf 1 <hash>
max_mem_mb=2048;profiles{small{name="Profile Small";render_distance=16;graphics_level=0}medium{name="Profile Medium";render_distance=32;graphics_level=2}max{name="Largest Render Distance Ever";render_distance=64;graphics_level=2}"My Profile"{name="Profile My Profile";render_distance=12;graphics_level=0}}
```

## 2. Lexical rules

- Files are UTF-8. Whitespace separates tokens and is otherwise ignored.
- `//` starts a comment that runs to the end of the line. `/*` starts one that runs to
  the next `*/`, which can be on a later line. Comments do not nest, and can be anywhere
  between two tokens.
- **Identifiers** match `[A-Za-z_][A-Za-z0-9_]*` and are case-sensitive.
- **Reserved words:** `local`, `obj`, `in`, `return`, `true`, `false`, and the type names
  in section 3, except `any`. That is a type only where a name, `?` or `[` follows, and can
  be a name elsewhere.
- **Keys** are identifiers or quoted strings. Quotes are required if the key is
  a reserved word or not a valid identifier. `small` and `"small"` are the same
  key. Empty keys are not allowed.
- **Integers** are decimal (`42`) or hexadecimal (`0x2A`). Decimal numbers
  cannot have extra leading zeros: `007` is an error.
- **Floats** are decimal with a fraction, an exponent, or both: `1.5`, `2e10`.
  Digits are required on both sides of a `.`, so `0..3` is a range.
- **Strings** use double quotes and cannot contain a raw newline. Escapes are
  `\"`, `\\`, `\n`, `\r`, `\t` and `\u{HEX}`.

## 3. Types

| Type | Values |
|---|---|
| `u8` `u16` `u32` `u64` | unsigned integers |
| `i8` `i16` `i32` `i64` | signed integers |
| `f32` `f64` | finite floats; NaN and infinity are errors |
| `bool` | `true`, `false` |
| `string` | UTF-8 text |
| `T[]` | list of any type above, e.g. `u8[]`; lists cannot be nested |
| `obj` | object containing fields |
| `obj[]` | list of objects that all follow the same declaration (section 5.9) |
| `any` | any number, bool, string or list, but no object; only for fields (section 5.11) |

An integer is accepted where a float is expected. No other implicit conversion
exists. A value that does not fit its type is an error; it never wraps.

## 4. Statements

- `;` ends a statement. It is optional before `}`, after `}`, and at the end of
  the file.
- `=` is optional before `{`.
- There are no braces around the whole file.
- A dotted path is shorthand for nested blocks. These are equivalent:

```
a.b.c = 1;
a = { b = { c = 1; } }
```

Paths inside a block are relative to that block. Braces, brackets and
parentheses can be nested at most 128 deep in total. Objects can also be nested
at most 128 deep, counting dotted paths and the items of lists.

## 5. Templates

Statement order does not affect meaning. It only sets field order in the
compiled file.

### 5.1 Fields

```
u32 max_mem_mb;                  // required: no default
string? nickname;                // optional: left out if nothing sets it
u8 graphics_level = 0;           // has a default
u8 graphics_level = 0 in 0..3;   // with a constraint
graphics_level = 1;              // sets the default of a declared field
```

- A field without a default must be set by the config, unless it is optional.
- A `?` after the type makes a field **optional**. If neither the config nor a
  default sets it, the result does not contain the field at all. Its declaration
  cannot include a default, but a later statement can still set one, for example
  for a single key of a collection.
- Objects always exist, even if all of their fields are left out. The types of
  locals, parameters and functions cannot be optional.
- An assignment without a type must refer to a field declared somewhere in the
  template.
- `in A..B` limits a numeric field to an inclusive range of number literals. It
  applies to the final value. A field may have at most one constraint.
- Objects on a path are created implicitly, so `u8 video.fps;` also declares the
  object `video`.

### 5.2 Locals

```
local string profile_prefix = "Profile ";
```

Locals are allowed only at the top level and must have a value. They can be used
in the template's expressions. The config cannot see or set them, and they are
not written to the compiled file. A template's local cannot share a name with a
top-level field.

### 5.3 Merging

Several statements may contribute to the same object. Their fields are merged,
never replaced. This is allowed but not encouraged: prefer declaring a shape in
one place.

- Redeclaring a field with the same type is allowed.
- Redeclaring it with a different type is an error.
- Setting its default twice at the same specificity (section 5.6) is an error.

### 5.4 Key sets

A **collection** is an object whose children all share one declaration. It is
declared by a typed statement whose path ends in brackets:

| Declaration | Keys that always exist | Config can add keys |
|---|---|---|
| `obj p.[a, b, c]` | a, b, c | no |
| `obj p.[*]` | none | yes |
| `obj p.[a, b, c, *]` | a, b, c | yes |

- Children can have any type: `u8 volume.[music, effects] = 50;`.
- An object is either a collection or has ordinary fields, never both.
- Repeating a declaration with the same key set is allowed. A different key set
  is an error.
- `*` and each key may appear only once in a list. A path cannot start with brackets;
  `T [*];` without a path has another meaning (section 5.11).

`*` permits keys but does not create them. An additional key exists only if the
config mentions it; an empty block is enough: `profiles.custom {}`. Required
fields are checked only for keys that exist.

### 5.5 Selectors

In every other position in a template, brackets **select** keys (for configs,
see section 6.1):

```
string profiles.[small, medium].description = "";   // adds a field to two keys
profiles.[*].graphics_level = 1;                     // applies to every key
```

- `[*]` matches every key, listed or added by the config.
- A selector is either `[*]` or a list of keys; it cannot mix the two.
- In a closed collection, naming an undeclared key is an error.
- In an open collection, a rule naming an unlisted key applies only if the
  config creates that key.

### 5.6 Specificity

When several defaults apply to one field, the most specific wins, regardless of
order:

1. an explicit key: `profiles.small`
2. a key list: `profiles.[small, medium]`
3. every key: `profiles.[*]`

The key-set declaration itself ranks as `[*]`, even if it lists keys.

With several collections in one path, ranks are compared at each level. A rule
wins if it is at least as specific at every level and more specific at one. If
neither rule wins, and no third rule beats both, it is an error. Two overlapping key lists that set the same
default are therefore an error.

### 5.7 Expressions

Expressions consist of literals, lists, references, function calls, `$key`,
parentheses, unary `-`, and the operators below. A list can end with a comma:
`[1, 2,]`.

| Operator | Operands |
|---|---|
| `+` | two numbers, or two strings |
| `-` `*` `/` | two numbers |

`*` and `/` bind tighter than `+` and `-`. Operators associate left.

- Integer arithmetic uses signed 128-bit values; overflow is an error. Integer
  division truncates toward zero. Division by zero is an error.
- If either operand is a float, the operation uses `f64`. A result that is not
  finite is an error.
- There are no loops, conditionals or string conversions.

**References.** The first name is looked up in this order:

1. the parameters and variables of the enclosing function;
2. the locals of the same file;
3. the object containing the field being set, then each parent object up to the
   root.

Collections are skipped, so a user-defined key can never capture a name. In a
template, a reference may pass through a collection only by a key that always
exists, such as `profiles.small.name`. A config may also use keys it has added. Only a
config can refer to undeclared fields and to fields of type `any` (section 5.11).

An optional field without a value cannot be used. In a template that includes every
optional field without a default, because a template must be valid for any config.

**`$key`** is the key of the entry being set, as a string. In
`string profiles.[*].name = "Profile " + $key;` it is `"small"` for `small`, and
so on. With nested collections it is the innermost key. It is an error outside a
collection, and in locals and functions; pass it as an argument instead.

**Overrides come first.** Expressions see final values: with `b = a + 1`,
overriding `a` changes `b`. A default that has been overridden is not evaluated.
A cycle among evaluated values is an error.

**Limits.** An expression may lead through at most 128 nested operations,
references and calls. A compiler must also limit the total work of evaluation,
since values and calls can double at every step.

### 5.8 Functions

```
string label(string name) { return "Profile " + name; }    // the config can call it too
local u32 double(u32 x) { return x * 2; }                  // private to the template

u32 area(u32 width, u32 height) {
    u32 padded = width + 2;
    return padded * height;
}

string title = label("Main");
```

- Functions are allowed only at the top level. The body is any number of
  variables, followed by one `return` statement.
- Variables in a function are always local to it, so they are written without
  `local`. They are evaluated in order, cannot be changed, and cannot be used
  before they are defined. They cannot share a name with a parameter or another
  variable of the function.
- Arguments are converted to the parameter types and the result to the return
  type, with the same checks as a field.
- A body can also use the locals, functions and fields of its own
  file, even when a config calls it. Fields are looked up from the root.
- Recursion is an error, whether direct or indirect.
- Function names are separate from other names and may be defined once per file.

### 5.9 Lists of objects

`obj[]` declares a list of objects. The block describes every item:

```
obj[] addresses {
    string address;
    u8 prefix_length = 24 in 0..32;
    string? label;
}
```

- An item can contain anything that an object can, including collections and
  other lists of objects.
- Like any field, the list must be set unless it is optional (`obj[]? addresses
  { ... }`) or has a default. A default is a separate statement:
  `addresses = [];`. An unset optional list is left out of the result, which is
  not the same as an empty list.
- The items of a default must follow the block as well. They are written as in a
  config (section 6.2).
- `obj[]` can also be the type of a collection's children: `obj[] routes.[*] { ... }`.
- Several declarations of the same list merge, as for objects.
- Items have no names. Rules, selectors, references and config paths cannot point
  into a list, so `addresses.[*].label = "x";` is an error.
- Within an item, a reference looks in the item first, then in the objects around
  the list. One item cannot refer to another.
- A list of objects cannot be used in an expression.
- `$key` is the key of the innermost collection around the field, as elsewhere. An
  item has no key or number of its own.

### 5.10 Built-in functions

Built-in functions are part of the language, so no file has to define them. Most give
a value, follow the rules of section 5.8 like the functions that files define, and can be
used in templates and configs:

| Function | Result |
|---|---|
| `string upper(string text)` | the text in upper case |
| `string lower(string text)` | the text in lower case |
| `string join(string[] items, string separator)` | the items, with the separator between them |
| `string text(value)` | an integer or a bool as a string: `"port " + text(80)` |
| `u64 length(value)` | the number of characters of a string, or of items of a list |
| `min(a, b)`, `max(a, b)` | the smaller or the larger of two numbers |

`upper` and `lower` use the full case mappings of Unicode, which do not depend on a
language. The result can have a different length: `upper("ß")` is `"SS"`.

Characters are Unicode code points, so some that look like one count as several.

Where the table gives no type for a parameter, it accepts all of the types that the
description names, and does not convert the value. As with operators, `min` and `max`
give an `f64` if either number is a float, and otherwise an integer. `text` does not
accept floats, because an `f32` of `0.1` would become `0.10000000149011612`.

`import` (section 6.3) is different: it gives a block, and only configs can use it.

- **A file's own functions come first.** A call looks for a function of the same file,
  then, in a config, for a shared function of the template, and only then for a
  built-in one. Adding a built-in function to the language therefore never changes
  what an existing file means.
- The exception is `import`: a file cannot define a function with that name, because
  `x = import("./x.slcf")` could then mean two things. It is not a reserved word, so
  fields and locals can have that name.
- The result may depend only on the arguments and, for `import`, on the imported
  files. There are no functions for the time, random numbers, environment variables or
  the network, so the same files always compile to the same result.

A compiler should keep the built-in functions in one table, with the name, parameters,
return type, description and implementation of each. Checking, evaluation, and the
editor's suggestions and descriptions should all use that table, so that adding a
function takes one new entry and its tests.

### 5.11 Undeclared fields

Some applications accept settings that they do not know, for example to pass them on to
another program. A template can describe such places. The type says what the values can
be, and the brackets say how deep the names can go:

```
any? default_value;           // one field with a value of any type
any settings.[**];            // fields at any depth

obj connections.[*] {
    obj general {
        string? id;
        any [*];              // other fields, one layer
    }
    any [**];                 // other fields at any depth
}
string labels.[**];           // any depth, but every value is a string
```

**`any`** is a type for a number, a bool, a string or a list, but not for a block.

- The items of a list can be plain values of different types. They can also all be blocks,
  which then accept any field at any depth.
- A field of this type cannot have a default or a range. Locals, parameters and functions
  cannot have this type.
- An expression in a template cannot refer to such a field, because its type is not known.

**`T [*];`** in a block allows fields that the template does not declare. Their values have
the type `T`, which can be any type except `obj`.

**`T [**];`** also allows blocks of such fields, nested to any depth. The path
`T settings.[**];` is short for `obj settings { T [**]; }`. There is no such short form for
one layer, because `T settings.[*];` declares a collection.

- Declared fields come first: they keep their types and rules, and a field that is
  declared as a value cannot become a block.
- Neither statement creates anything. Such fields exist only if the config sets them, so
  the type cannot have a `?`. They cannot have a default or a range.
- An object can have one of these statements. Repeating the same one is allowed. A
  collection cannot have one, but the objects in it can.
- `**` stands alone in its brackets, and only in a declaration.

A typo in the name of an undeclared field cannot be found. If a declared field is optional,
a typo in its name also becomes an undeclared field. Templates should therefore use this
only where the application really accepts other fields.

## 6. Configs

A config contains assignments, blocks, and its own locals and functions. It
cannot declare fields or use `[*]`. Values are expressions, as in section 5.7:

```
local u8 base = 16;
local u8 scaled(u8 factor) { return base * factor; }

profiles.small.render_distance  = base;
profiles.medium.render_distance = scaled(2);
profiles.max.render_distance    = profiles.medium.render_distance * 2;
profiles.small.name             = label("Tiny");    // shared by the template
```

- A config's locals and functions must be marked `local`. They are never matched
  against the template, and the template cannot see them.
- A config can call the template's shared functions, but cannot see its locals
  or local functions.
- If a config defines a name that the template also uses, the config's own
  definition wins within the config. A template can therefore add fields and
  functions without changing what existing configs mean.
- Config values always override template defaults.
- Blocks merge and never replace. Fields not mentioned keep their defaults.
- A list is a single value: setting it replaces the whole list.
- An object may be opened several times, but setting the same field twice is an
  error.
- Unknown fields and keys are errors, unless the template accepts undeclared fields there
  (section 6.4).

### 6.1 Key lists

A config may use a key list to set several collection keys at once:

```
profiles.[small, medium].name = "A Profile";
profiles.[small, medium] = { render_distance = 16; }
```

This is pure shorthand for writing the statement once per key, so:

- Specificity does not apply. Setting a field through a list and again through
  an explicit key or another list is an error, like any other duplicate.
- Listing a new key in an open collection creates it. In a closed collection it
  is an error.
- Brackets select collection keys only, not ordinary fields. Repeating a key
  within one list is an error.

`[*]` is template-only: a config must name every key it changes.

### 6.2 Lists of objects

```
addresses = [
    { address = "192.168.1.10"; },
    { address = "10.0.0.5"; prefix_length = 8; },
];
```

- An item is a block, with the same rules as any other block in a config. Fields
  that it does not set get their defaults. `{}` is an item with only defaults.
- As with other lists, setting the list replaces all of it. Items are never
  merged with those of a default.
- `{ ... }` is allowed only as an item in the value of an `obj[]` field. It is not
  an expression, so locals, parameters, functions and operators cannot use it.
- Errors count items from 0: `addresses.1.prefix_length`.

### 6.3 Imports

`import("PATH")` gives the contents of another config as a block. It can be used
wherever a config can have a block in braces, and also as a statement of its own, which
adds the contents to the block around it:

```
// main.slcf
import("./network.slcf");                    // adds to the top level

"home-manager".users.bob = import("./home-manager/bob.slcf");

"home-manager".users.[sam, kim] = {
    import("./home-manager/shared.slcf");    // adds to both users
    programs.zsh.enable = true;
}

addresses = [import("./home.slcf"), { address = "10.0.0.5"; }];
```

```
// home-manager/bob.slcf
home.stateVersion = "26.11";
programs.git.enable = true;
```

**Where.** Imported files can import others. Templates cannot use `import`. Like a block
in braces, an import is not an expression, so locals, parameters, functions and operators
cannot use it. A block in braces cannot be a statement of its own.

**The path** is a string literal, not an expression, so that other tools can find the
files without evaluating anything.

- It starts with `./` or `../`, and is relative to the folder of the file that contains
  the import. If that file was reached through a symbolic link, this is the folder that
  it is really in. Absolute paths are an error.
- It uses `/` on every system; `\` is an error.
- It must lead to a regular file, which is read as a config.

**Merging.** The statements of the imported file act as if they were written in a block
in place of the import. The usual rules follow from that:

- Setting a field that is also set elsewhere is an error, which names both files. An
  import never overrides anything, and the order of imports does not matter.
- Objects merge. Lists do not: a list can be set in only one file.
- Required fields are checked after all files are merged.
- In a key list, the file is imported once for every key.

**Names.** An import is not a copy of the text. Each file keeps its own names:

- An imported file can have locals and functions, at its top level as usual. Other
  files cannot see them, and it cannot see theirs. It can call the template's shared
  functions.
- A reference to a field looks in the object that contains the field being set, and
  then in each parent up to the root of the whole config. It can therefore reach
  fields that other files set.
- Where a file's locals and functions would look up fields from the root, those of an
  imported file start at the block that it is imported into, and then continue in each
  parent.
- `$key` works in the fields of an imported file as if they were written in place of
  the import.
- A file that is imported in several places is evaluated separately for each.

**Repeated imports.** Importing a file again into the same object has no effect, so two
files can both import a third. A file that imports itself, directly or through others,
is an error that lists the files involved. Paths that lead to the same file count as
the same, including through symbolic links. Imports can be nested at most 128 deep.

**Errors** name the file that contains the mistake. If that file is imported, a note
says where:

```
home-manager/bob.slcf:2:23: `"home-manager".users.bob.programs.git.enable`: expected `bool`, found a number
  note: main.slcf:4:30: imported here
```

**Relative paths in values.** The compiler does not change strings, so `"./note.txt"`
stays as it is. The NixOS module, which gives such strings a meaning, resolves them from
the folder of the file that sets the option.

**The compiled file** contains the merged result and does not mention the files. Only the
hash in its header (section 8.1) covers them.

**Programs that use the compiler as a library** decide how files are read. If a program
does not allow it, every import is an error. This matters for programs that compile
configs from people they do not trust.

### 6.4 Undeclared fields

Where the template accepts undeclared fields (section 5.11), a config sets them like any
others:

```
connections.home = {
    general = {
        id = "home";
        "interface-name" = "eth0";
        "autoconnect-priority" = 5 * 2;
    }
    ipv4 = { method = "manual"; address1 = "192.168.1.10/24"; }
}
settings.rules = [{ allow = true; }, { path = "/"; }];
```

- In an `any` field, the value decides the type: an integer from the `i64` minimum to the
  `u64` maximum, an `f64`, a bool, a string or a list. Lists still cannot be nested.
- Other rules stay the same. Blocks merge, setting a field twice is an error, and key
  lists, imports and references such as `settings.server.port` work.
- The first name of a reference can also be an undeclared field, as in
  `server = { host = "a"; url = "http://" + host; }`. In a template it never is, because
  setting a field could then change what a default means.
- An empty block is kept.

## 7. Compilation

1. Parse both files, and every file that the config imports.
2. Collect template declarations; check types, key sets and conflicts.
3. Expand key lists and imports in the config, then apply it; add the undeclared fields that the template accepts; reject unknown fields, duplicates and type mismatches.
4. Determine which keys exist: listed keys plus those the config mentions.
5. Expand template selectors and choose each field's default by specificity.
6. Check that every required field has a value, and leave out optional fields without one.
7. Evaluate the values of the config and the remaining defaults, detecting cycles.
8. Check the range and constraint of every value.
9. Write the compiled file.

A template can also be checked alone. References to fields then have a known type
but no known value, since a config may override them.

Because nested key lists multiply, a template or config that expands to more than
1,000,000 fields and objects is an error. Items of lists of objects count as well.

Any error means no output is written. The compiler reports every mistake it finds
in the config, but may stop at the first one in the template. Errors should give the file, line, column
and full field path. When a missing field belongs to a key added by the config,
the message should say that the key is new, since it may be a typo:

```
config:4:10: new key "smal" in `profiles` is missing required field `render_distance`
```

When a config's values break a template default, the error is in the template,
but it should also list the values set by the config that the default depends on:

```
template:2:8: `b`: 400 does not fit in `u8` (0 to 255)
  note: config:1:5: `a` is set to 200 here
```

## 8. Compiled files

### 8.1 Header

The first line is `//sealconf VERSION HASH`, followed by one `\n`.

- `VERSION` is the format version, currently `1`.
- `HASH` is `SHA-256(SHA-256(template) || SHA-256(config))`, computed over the
  raw file bytes and the raw inner digests, in lowercase hexadecimal.
- If the config imports files, `|| SHA-256(file)` follows for each of them, once per
  file, in the order in which they are first reached by following every import as soon
  as it appears.

### 8.2 Body

The body uses config syntax in a canonical form, so equal inputs always produce
identical output:

- It contains every field of every existing object, except optional fields that are
  not set, and no locals.
- Key lists are expanded; brackets appear only as list values.
- Expressions are evaluated, and locals and functions are left out.
- There is no whitespace outside strings, no comment, and no trailing newline.
- Objects are written `key{...}`, without `=`.
- A list of objects is written `key=[{...},{...}]`. Its items keep the order in which
  they were written. A list contains either objects or plain values, never both, and
  has no comma after the last item. `[]` is an empty list of either kind.
- `;` appears only between a non-object value and the next field.
- Fields follow the order in which they first appear in the template, followed by
  undeclared fields sorted by UTF-8 bytes. Collection keys appear in declared order,
  followed by added keys sorted in the same way.
- Keys are quoted only when necessary.
- Integers are decimal. Floats use the shortest form that round-trips, and
  always contain a `.` or an exponent.
- Strings escape only `"`, `\`, newline, carriage return and tab.

Compiling a body as the config for the same template must reproduce that body.

### 8.3 Reading

A reader needs no template, but the text does not record types. The application
must request a type (`get_u8("profiles.small.render_distance")`) or use code
generated from the template.

A reader accepts only the form in section 8.2, not the whole config language. It
must reject, with a line and column:

- a missing or malformed header, or an unknown format version;
- any whitespace, comment, expression, key list or hexadecimal number;
- duplicate fields, and objects nested more than 128 deep;
- integers outside the range of `i64` and `u64` together, and infinite floats.

When the application asks for a value, the reader must check that it exists and
fits the requested type. An optional field may be missing, so the application should
check whether it exists first. As in the language, an integer can be read as a float.
Floats must be read directly from their text: rounding to `f64` and then to `f32`
can give a different number.

Paths separate keys with dots. A key that contains a dot or starts with `"` must
be quoted, using the same escapes as a string.

In a path, a number selects an item of a list, counted from 0:
`get_string("addresses.0.address")`. It has no sign and no extra leading zeros.
Whether a number is an item or a key depends on what it is applied to. Every reader
can also return the number of items in a list, and open an item as an object. A
missing item is an error that states the length of the list.

For fields whose type the application does not know, every reader can return what a value
is: an integer, a float, a bool, a string, a list or an object. An empty list does not show
what its items would be. The items of a list of mixed types are read one at a time, as in
`get_string("names.0")`.

Readers for several languages are in `readers`. They share the test cases in
`readers/tests`, which define their behaviour and error messages exactly.

If the source files are available, the application should compare the hash and
recompile on a mismatch. Settings changed at runtime, including new collection
keys, must be written to the config and recompiled, never written to the
compiled file.

## 9. Exports

The compiler can also write the resolved values as JSON, YAML, TOML or Nix. An
export contains the same fields and values as the compiled file. It is output
only: Seal Config does not read these formats.

All exporters work from the resolved tree produced by step 8 of section 7, so
adding a format never affects the language.

### 9.1 Common rules

- Fields keep the compiled file's order unless the format requires another.
- Output is deterministic and indented for reading.
- Strings are always quoted and escaped by the target format's rules. Keys are
  quoted whenever the format could reject or reinterpret them.
- Floats always contain a `.`, and exponents always have a sign: `1.0e+16`.
- Formats with comments start with one saying that the file is generated.
- A value the format cannot represent exactly is an error naming the field. It
  is never rounded, truncated or turned into a string.

### 9.2 Format rules

| Format | Rules |
|---|---|
| **JSON** | Numbers are written exactly. An integer beyond +/-(2^53 - 1) produces a warning, since many readers lose precision. |
| **YAML** | Block style with double-quoted strings. Keys that YAML 1.1 reads as another type, such as `no`, `on` and `y`, are quoted. Empty objects are `{}`. A list of objects is a block sequence of mappings. |
| **TOML** | Within each table, plain values are written before subtables, so the order of fields can change. A list of objects is an array of tables, `[[addresses]]`; an empty one is `addresses = []`. An integer above the `i64` maximum is an error. |
| **Nix** | One attribute set. `${` is escaped in strings. Negative numbers in lists are parenthesised. The `i64` minimum and `-0.0` have no literal, so they are written as small calculations. An integer above the `i64` maximum, a NUL character, or a float too close to zero for Nix to read is an error. |

Range constraints and exact integer types are not carried into exports.

## 10. Grammar

`END` is `;`, or nothing when the next token is `}` or the end of the file.

```ebnf
template   = { local | function | t_stmt } ;
local      = "local" ( vtype IDENT "=" expr END | function ) ;
function   = vtype IDENT "(" [ param { "," param } ] ")"
             "{" { vtype IDENT "=" expr END } "return" expr END "}" [ ";" ] ;
param      = vtype IDENT ;
t_stmt     = "obj" t_path END
           | "obj" t_path t_block
           | vtype t_path [ "=" expr ] [ "in" range ] END
           | vtype "?" t_path [ "in" range ] END
           | "any" [ "?" ] t_path END
           | ftype "[" ( "*" | "**" ) "]" END
           | ftype t_path "." "[" "**" "]" END
           | "obj" "[" "]" [ "?" ] t_path t_block
           | t_path "=" ( expr | objects ) END
           | t_path t_block ;
t_block    = [ "=" ] "{" { t_stmt } "}" [ ";" ] ;
t_path     = key { "." ( key | brackets ) } ;
brackets   = "[" item { "," item } "]" ;
item       = key | "*" ;
objects    = "[" c_item { "," c_item } [ "," ] "]" ;
c_item     = c_block | import ;
import     = "import" "(" STRING ")" ;

expr       = term { ( "+" | "-" ) term } ;
term       = unary { ( "*" | "/" ) unary } ;
unary      = [ "-" ] primary ;
primary    = NUMBER | STRING | "true" | "false" | "$key" | ref | call
           | "(" expr ")" | "[" [ expr { "," expr } [ "," ] ] "]" ;
ref        = IDENT { "." key } ;
call       = IDENT "(" [ expr { "," expr } ] ")" ;
range      = number ".." number ;

config     = { local | c_stmt } ;
c_stmt     = c_path "=" ( expr | objects | import ) END
           | c_path [ "=" ] c_block [ ";" ]
           | import END ;
c_block    = "{" { c_stmt } "}" ;
c_path     = key { "." ( key | key_list ) } ;
key_list   = "[" key { "," key } "]" ;

vtype      = SCALAR_TYPE [ "[" "]" ] ;
ftype      = vtype | "any" ;
number     = [ "-" ] NUMBER ;
key        = IDENT | STRING ;
```

`[]` is parsed as an `expr`, and accepted for a list of any kind. In a template, an
`import` is an error.

## 11. Editors

An imported file is only part of a config, so it cannot be checked alone. A language
server picks the first of these that applies:

1. If there is a template with the same name next to it, the file is a config of its
   own.
2. If configs in the opened folder import it, directly or through others, it is checked
   as part of each of them, in every place. A mistake that does not occur in all of these
   configs names those in which it does. A file outside of the opened folder is looked up
   in the folders around it instead.
3. Otherwise, the `template` setting applies, or only the syntax is checked.

Suggestions and descriptions use the first place that imports the file. Go to
Definition on the path of an import opens the file, and a change to an imported file
checks the configs that import it again. In the other direction, a mistake in an imported
file is also shown at the import.

## 12. Open questions

- **Outer keys.** With nested collections, `$key` reaches only the innermost
  key. Named captures could expose the others.
- **Shared shapes.** A shape used in two places must be written twice. Named
  types could solve this.
- **Schema export.** A template could also be exported as JSON Schema, giving
  other tools its types, required fields and ranges.
- **Binary format.** The compiled body could become binary without affecting
  templates or configs.
- **Header options.** A later format version could allow named options in the header, such
  as `compression=zstd`. Readers would reject any that they do not know, so that new ones
  do not need another version.
- **Compression.** The compiled body could be compressed, and the header would name the
  method. Compiled files are usually only a few kilobytes, while every reader would need a
  decoder and a limit on the unpacked size. Until then, an application can unpack a file
  itself and parse the text.
- **Adding to a list.** A list can only be set as a whole. Adding items in several
  places, as in `addresses += { ... };`, would make the result depend on statement
  order, which has no meaning elsewhere in the language.
- **Imports in templates**, for sharing declarations.
- **Blocks as values**, which locals could hold and functions could return. That needs
  types for blocks, and rules for combining them.
- **Optional imports**, for files that may be missing.

## 13. Proposed: lists of allowed values

Not implemented yet. Once it is, this moves into the sections above.

### 13.1 Declaring them

After `in`, a field can have a list of allowed values instead of a range:

```
string quality = "medium" in ["low", "medium", "high"];
u32 sample_rate = 48000 in [44100, 48000, 96000];
string? theme in ["light", "dark"];
```

For a list, `each in` checks every item. It also works with ranges:

```
string[] outputs = ["screen"] each in ["screen", "file", "network"];
u8[] levels = [1, 2] each in 0..3;
```

- `in` always checks the whole value, and `each in` the items of a list. Using one where
  the other is needed is an error that suggests it.
- Allowed values work for strings and integers, and for lists of them. The items of a list
  can repeat and have any order, and the list can be empty.
- `each` is not a reserved word. It has this meaning only after the name or the default of
  a field, where no other name can be.
- Floats cannot have one, because calculated floats are rarely exactly equal. Bools do not
  need one.
- The allowed values are literals, not expressions, so that editors and other tools can
  show them without evaluating anything. Each must fit the field's type. At least one is
  needed, the same one twice is an error, and the list can end with a comma.
- Strings must match exactly, including upper and lower case.
- A field has at most one constraint: a range or a list of allowed values.
- As with ranges, undeclared fields and fields of type `any` cannot have one.

There is no new type and no new keyword. The values are normal strings and integers, so
`"Quality: " + quality` works, and a config still writes quotes: `quality = "high";`. A
name without quotes is a reference to another field or a local.

### 13.2 Checking

The final value is checked, in the same step as ranges (section 7, step 8). It does not
matter whether it was written directly or calculated:

```
game.slcf:1:11: `quality`: "hihg" is not one of "low", "medium", "high"
```

- If one allowed value is very similar, the message suggests it. This also finds mistakes
  in upper and lower case.
- A long list is cut off in the message, which then says how many more there are.
- For a list, the message names the value that is wrong, not the whole list.

### 13.3 Compiled files and exports

Nothing changes: the format stays at version 1, and readers need no update. Like ranges,
allowed values are not part of a compiled file or an export. A compiler older than this
feature reports a syntax error in such a template.

### 13.4 Editors

- Inside the quotes of such a field, editors suggest the allowed values, with the default
  marked. Where a value is expected, the suggestions include the quotes.
- The description of the field shows them, like it shows a range today.

### 13.5 NixOS

- An option that accepts one of several strings or integers, or a list of them, gets its
  allowed values in the template. A typo is then found by the editor and the compiler,
  before NixOS evaluates the system.
- An option that also accepts other values, such as any number or one of three words,
  stays as it is.
- `nixOption` and `readFile` cannot be used for these fields, because Nix calculates their
  results only after this check. Today that works, so this takes something away. Such a
  field can still be set in a Nix module.
- Some options have hundreds of allowed values. If they make the template of a system
  noticeably slower to read, options with very long lists keep the type `string`.

### 13.6 Grammar

```ebnf
t_stmt     = ...
           | vtype t_path [ "=" expr ] [ constraint ] END
           | vtype "?" t_path [ constraint ] END ;
constraint = [ "each" ] "in" allowed ;
allowed    = range | "[" literal { "," literal } [ "," ] "]" ;
literal    = number | STRING ;
```

### 13.7 Left out

- **Named lists**, such as `enum Quality { low, medium, high }`, for using the same values
  in several fields. They belong with named types (see "Shared shapes" in section 12), and
  could be added later without changing anything here.
- **Lists of complete lists**, as in `in [["screen"], ["screen", "file"]]`, which would
  allow only these two. This could be added later with the same meaning of `in`.
- **Mixing values and ranges**, as in `in [0, 5..9]`.
- **Different fields for different values**, such as a `path` that is only required if
  `kind` is `"file"`.
