#!/bin/sh
# Compiles the MinGW-w64 test programs in this directory and runs them through peloader,
# comparing stdout+stderr and the exit code with <name>.expected.
#
# Usage: sh tests/mingw/run-tests.sh <path/to/peloader> [extra peloader options...]
#   e.g. sh tests/mingw/run-tests.sh peloader/target/release/peloader
#        sh tests/mingw/run-tests.sh peloader/target/release/peloader --dll-dir /path/to/dlls
#
# Set PELOADER_UPDATE_EXPECTED=1 to rewrite the .expected files from the current output.
set -u

P="${1:?usage: run-tests.sh <path/to/peloader> [peloader options...]}"
shift
# The programs run from a temporary folder, so a relative peloader path must be made absolute.
case "$P" in
    */*) P="$(cd "$(dirname "$P")" && pwd)/$(basename "$P")" ;;
    *) P="$(command -v "$P" || echo "$P")" ;;
esac
[ -x "$P" ] || { echo "error: peloader not found or not executable: $P" >&2; exit 2; }
DIR="$(cd "$(dirname "$0")" && pwd)"
OUT="$(mktemp -d)"
trap 'rm -rf "$OUT"' EXIT INT TERM
CC=x86_64-w64-mingw32-gcc
CXX=x86_64-w64-mingw32-g++

if ! command -v "$CC" >/dev/null 2>&1; then
    echo "mingw-w64 (x86_64-w64-mingw32-gcc) not installed; skipping MinGW tests"
    exit 0
fi

PASS=0
FAIL=0

run_one() {
    name="$1"
    expected="$DIR/$2.expected"
    shift 2
    actual="$OUT/$name.out"
    # shellcheck disable=SC2086 # ARGS holds several arguments
    (cd "$OUT" && timeout 60 "$P" "$@" "$name.exe" $ARGS > "$actual.raw" 2>&1)
    code=$?
    tr -d '\r' < "$actual.raw" > "$actual"
    echo "exit=$code" >> "$actual"
    if [ "${PELOADER_UPDATE_EXPECTED:-0}" = "1" ]; then
        cp "$actual" "$expected"
    fi
    if cmp -s "$actual" "$expected"; then
        echo "PASS  $name"
        PASS=$((PASS + 1))
    else
        echo "FAIL  $name"
        diff -u "$expected" "$actual" | sed 's/^/      /' | head -40
        FAIL=$((FAIL + 1))
    fi
}

for src in "$DIR"/*.c "$DIR"/*.cpp; do
    [ -f "$src" ] || continue
    base="$(basename "$src")"
    name="${base%.*}"
    case "$src" in
        *.cpp) "$CXX" -O2 -static -o "$OUT/$name.exe" "$src" ;;
        *) "$CC" -O2 -o "$OUT/$name.exe" "$src" ;;
    esac || { echo "FAIL  $name (compile)"; FAIL=$((FAIL + 1)); continue; }
    ARGS=""
    [ "$name" = "hello" ] && ARGS="one two"
    run_one "$name" "$name" "$@"
done

# The same program built against the Universal CRT (ucrtbase / api-ms-win-crt-*).
if "$CC" -O2 -mcrtdll=ucrt -o "$OUT/hello_ucrt.exe" "$DIR/hello.c" 2>/dev/null; then
    ARGS="one two"
    run_one "hello_ucrt" "hello" "$@"
fi

echo "----- MinGW tests: $PASS passed, $FAIL failed"
[ "$FAIL" -eq 0 ]
