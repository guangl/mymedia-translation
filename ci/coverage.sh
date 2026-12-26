#!/usr/bin/env bash
set -euo pipefail

# Keep the coverage compiler and tooling separate from the stable image build.
toolchain=nightly-2026-12-20
if ! rustc_path=$(rustup which --toolchain "$toolchain" rustc); then
  echo "缺少覆盖率工具链。请执行 rustup toolchain install $toolchain --profile minimal --component llvm-tools-preview" >&2
  exit 1
fi
export RUSTC="$rustc_path"
export RUSTDOC="$(rustup which --toolchain "$toolchain" rustdoc)"
export PATH="$(dirname "$RUSTC"):$PATH"

mkdir -p coverage
rm -f coverage/llvm.json coverage/tests.log
# cargo-llvm-cov cleans its own previous profiles before running these tests.
cargo llvm-cov --branch --locked --json --output-path coverage/llvm.json \
  --ignore-filename-regex '(/tests/|/tests\.rs$)' \
  -- --show-output --test-threads=1 2>&1 | tee coverage/tests.log
python3 ci/check_coverage.py
