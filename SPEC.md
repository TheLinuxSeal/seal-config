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
- `//` starts a comment that runs to the end of the line.
- **Identifiers** match `[A-Za-z_][A-Za-z0-9_]*` and are case-sensitive.
- **Reserved words:** `local`, `obj`, `in`, `return`, `true`, `false`, and the type names
  in section 3.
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
at most 128 deep, counting dotted paths.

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
- `*` and each key may appear only once in a list. A path cannot start with brackets.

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
parentheses, unary `-`, and:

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
exists, such as `profiles.small.name`. A config may also use keys it has added.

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
- Unknown fields and keys are errors.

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

## 7. Compilation

1. Parse both files.
2. Collect template declarations; check types, key sets and conflicts.
3. Expand key lists in the config, then apply it; reject unknown fields, duplicates and type mismatches.
4. Determine which keys exist: listed keys plus those the config mentions.
5. Expand template selectors and choose each field's default by specificity.
6. Check that every required field has a value, and leave out optional fields without one.
7. Evaluate the values of the config and the remaining defaults, detecting cycles.
8. Check the range and constraint of every value.
9. Write the compiled file.

A template can also be checked alone. References to fields then have a known type
but no known value, since a config may override them.

Because nested key lists multiply, a template or config that expands to more than
1,000,000 fields and objects is an error.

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

### 8.2 Body

The body uses config syntax in a canonical form, so equal inputs always produce
identical output:

- It contains every field of every existing object, except optional fields that are
  not set, and no locals.
- Key lists are expanded; brackets appear only as list values.
- Expressions are evaluated, and locals and functions are left out.
- There is no whitespace outside strings, no comment, and no trailing newline.
- Objects are written `key{...}`, without `=`.
- `;` appears only between a non-object value and the next field.
- Fields follow the order in which they first appear in the template. Collection
  keys appear in declared order, followed by added keys sorted by UTF-8 bytes.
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
| **YAML** | Block style with double-quoted strings. Keys that YAML 1.1 reads as another type, such as `no`, `on` and `y`, are quoted. Empty objects are `{}`. |
| **TOML** | Within each table, plain values are written before subtables, so the order of fields can change. An integer above the `i64` maximum is an error. |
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
           | t_path "=" expr END
           | t_path t_block ;
t_block    = [ "=" ] "{" { t_stmt } "}" [ ";" ] ;
t_path     = key { "." ( key | brackets ) } ;
brackets   = "[" item { "," item } "]" ;
item       = key | "*" ;

expr       = term { ( "+" | "-" ) term } ;
term       = unary { ( "*" | "/" ) unary } ;
unary      = [ "-" ] primary ;
primary    = NUMBER | STRING | "true" | "false" | "$key" | ref | call
           | "(" expr ")" | "[" [ expr { "," expr } ] "]" ;
ref        = IDENT { "." key } ;
call       = IDENT "(" [ expr { "," expr } ] ")" ;
range      = number ".." number ;

config     = { local | c_stmt } ;
c_stmt     = c_path "=" expr END
           | c_path [ "=" ] "{" { c_stmt } "}" [ ";" ] ;
c_path     = key { "." ( key | key_list ) } ;
key_list   = "[" key { "," key } "]" ;

vtype      = SCALAR_TYPE [ "[" "]" ] ;
number     = [ "-" ] NUMBER ;
key        = IDENT | STRING ;
```

## 11. Open questions

- **Outer keys.** With nested collections, `$key` reaches only the innermost
  key. Named captures could expose the others.
- **Shared shapes.** A shape used in two places must be written twice. Named
  types could solve this.
- **Schema export.** A template could also be exported as JSON Schema, giving
  other tools its types, required fields and ranges.
- **Binary format.** The compiled body could become binary without affecting
  templates or configs.

## 12. Proposal: lists of objects

**Not implemented.** Once accepted, this will move into the sections above.

### 12.1 Templates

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
- The items of a default must follow the block as well.
- `obj[]` can also be the type of a collection's children: `obj[] routes.[*] { ... }`.
- Several declarations of the same list merge, as for objects.

### 12.2 Configs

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
- Every list can end with a comma: `[1, 2,]`.

### 12.3 Paths and references

- Items have no names. Rules, selectors, references and config paths cannot point
  into a list, so `addresses.[*].label = "x";` is an error.
- Within an item, a reference looks in the item first, then in the objects around
  the list. One item cannot refer to another.
- A list of objects cannot be used in an expression.
- `$key` is the key of the innermost collection around the field, as before. An
  item has no key or number of its own.
- Errors and readers count items from 0: `addresses.1.prefix_length`.

### 12.4 Compiled files

```
addresses=[{address="192.168.1.10";prefix_length=24},{address="10.0.0.5";prefix_length=8}]
```

- Items keep the order in which they were written. Their fields follow section 8.2.
- There is no comma after the last item, and no `;` before a `}`.
- A list contains either objects or plain values, never both. `[]` is a valid
  empty list of either kind.
- The format stays at version 1, since no version has been released.
- Items count towards the limits on nesting and on the number of objects.

### 12.5 Readers

- In a path, a number selects an item: `get_string("addresses.0.address")`. It has
  no sign and no extra leading zeros. Whether a number is an item or a key depends
  on what it is applied to, so existing paths keep their meaning.
- Every reader gets a function for the number of items in any list. A missing
  item is an error that states the length of the list.
- An item can be opened as an object, so that code can loop over a list.

### 12.6 Exports

| Format | A list of objects becomes |
|---|---|
| **JSON** | an array of objects |
| **YAML** | a block sequence of mappings |
| **TOML** | an array of tables, `[[addresses]]`; an empty one is `addresses = []` |
| **Nix** | a list of attribute sets |

### 12.7 Grammar

```ebnf
t_stmt     = ... | "obj" "[" "]" [ "?" ] t_path t_block ;
t_stmt     = ... | t_path "=" objects END ;
c_stmt     = ... | c_path "=" objects END ;
objects    = "[" c_block { "," c_block } [ "," ] "]" ;
c_block    = "{" { c_stmt } "}" ;
primary    = ... | "[" [ expr { "," expr } [ "," ] ] "]" ;
```

An empty list is parsed as a plain list, and accepted for both kinds of field.

### 12.8 Alternatives considered

- **Collections instead of lists.** `addresses.home { ... }` already works, and suits
  data whose items have names. It cannot describe formats that need a list, such as
  NixOS options, and it does not keep the order of added keys.
- **Adding items in several places**, as in `addresses += { ... };`. The result would
  depend on statement order, which has no meaning elsewhere in the language.
