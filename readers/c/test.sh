#!/bin/sh
# Builds the C reader with strict warnings and memory checks, and runs the shared
# tests. Extra arguments are compiled files that must also load.
# Set CC to choose the compiler.
set -e
here=$(cd "$(dirname "$0")" && pwd)
out=$(mktemp -d)
trap 'rm -rf "$out"' EXIT
${CC:-cc} -std=c99 -Wall -Wextra -Wpedantic -Wconversion -Wshadow -Werror -g -O1 \
    -fsanitize=address,undefined -fno-sanitize-recover=all \
    -o "$out/test" "$here/sealconf.c" "$here/test_shared.c"
"$out/test" invalid "$here"/../tests/invalid/*.slcfc valid "$here"/../tests/valid/*.slcfc load "$@"
