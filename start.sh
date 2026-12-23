#!/bin/sh
set -eu
cd "$(dirname "$0")"
if [ -x ./rustmc ]; then
    exec ./rustmc "$@"
fi
exec cargo run --release --locked -- "$@"
