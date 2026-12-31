#!/bin/sh
# Builds the C++ reader with strict warnings and memory checks, and runs the
# shared tests. Extra arguments are compiled files that must also load.
# Set CC and CXX to choose the compilers, and STD for another C++ version.
set -e
here=$(cd "$(dirname "$0")" && pwd)
out=$(mktemp -d)
trap 'rm -rf "$out"' EXIT
checks="-g -O1 -fsanitize=address,undefined -fno-sanitize-recover=all"
${CC:-cc} -std=c99 $checks -c -o "$out/sealconf.o" "$here/../c/sealconf.c"
${CXX:-c++} -std="${STD:-c++11}" -Wall -Wextra -Wpedantic -Wconversion -Wshadow -Werror $checks \
    -I"$here/../c" -o "$out/test" "$here/test_shared.cpp" "$out/sealconf.o"
"$out/test" invalid "$here"/../tests/invalid/*.slcfc valid "$here"/../tests/valid/*.slcfc load "$@"
