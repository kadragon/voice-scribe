#!/bin/bash
set -euo pipefail
export MACOSX_DEPLOYMENT_TARGET=15.0
export CFLAGS="-ffile-prefix-map=$HOME=. -ffile-prefix-map=$PWD=."
export CXXFLAGS="$CFLAGS"
export RUSTFLAGS="--remap-path-prefix=$HOME=. --remap-path-prefix=$PWD=."
exec cargo "$@"
