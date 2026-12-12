#!/bin/bash
set -euo pipefail
mkdir -p .build
cd .build
if [[ ! -d whisper.cpp ]]; then
  git clone --depth 1 --branch v1.9.6 https://github.com/ggml-org/whisper.cpp
fi
test "$(git -C whisper.cpp rev-parse HEAD)" = 96ec4d9823e9d0211944172da35f9f29134af990
cmake -DCMAKE_C_FLAGS="-ffile-prefix-map=$PWD=." -DCMAKE_CXX_FLAGS="-ffile-prefix-map=$PWD=." -S whisper.cpp -B engine -DCMAKE_BUILD_TYPE=Release -DBUILD_SHARED_LIBS=OFF \
    -DGGML_METAL_EMBED_LIBRARY=ON -DGGML_NATIVE=OFF -DWHISPER_BUILD_TESTS=OFF \
    -DCMAKE_OSX_DEPLOYMENT_TARGET=14.0 -DCMAKE_OSX_ARCHITECTURES=arm64
cmake --build engine --target whisper-cli -j 6
otool -L engine/bin/whisper-cli
