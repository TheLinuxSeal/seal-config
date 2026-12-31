#!/bin/sh
# Builds the Java reader for Java 11 and runs the shared tests.
# Extra arguments are compiled files that must also load.
set -e
here=$(cd "$(dirname "$0")" && pwd)
out=$(mktemp -d)
trap 'rm -rf "$out"' EXIT
javac --release 11 -Xlint:all -Werror -d "$out" "$here"/sealconf/*.java "$here"/test/*.java
java -cp "$out" SharedTest "$here/../tests" "$@"
