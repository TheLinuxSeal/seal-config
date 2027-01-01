# Shared reader tests

Every reader, in every language, must pass these cases with the same messages.

- `invalid/NAME.slcfc` must be rejected with the message in `NAME.expected`.
- `valid/NAME.slcfc` must load, and each line of `NAME.get` must hold. A line has
  three parts separated by tabs: a type, a path and the expected result.

Results are written as in a compiled file, except that floats are the bits of the
value in hexadecimal. `error: ...` is an error message. The type `object` gives
the list of an object's keys, and `object[]` gives such a list for each item of a list
of objects. `kind` gives what a value is: `int`, `float`, `bool`, `string`, `list` or
`object`. `length` gives the number of items in a list, and `contains` gives whether
the path exists.
