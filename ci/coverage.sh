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
variables=$(cargo llvm-cov show-env --branch --sh)
eval "$variables"

build_tests() {
  rm -f coverage/{llvm.json,tests.log,targets.jsonl}
  cargo llvm-cov clean --workspace
  cargo test --locked --no-run --message-format=json-render-diagnostics > coverage/targets.jsonl
}

run_tests() {
  # Cargo builds the unit and HTTP executables once. They can then run concurrently
  # on this runner, including HTTP child processes with their own LLVM profiles.
  local exe i failed=0
  local -a pids=() logs=()
  while IFS= read -r exe; do
    i=${#pids[@]}
    logs[$i]="coverage/suite-$i.log"
    "$exe" --show-output > "${logs[$i]}" 2>&1 &
    pids[$i]=$!
  done < <(jq -rs '[.[] | select(.reason=="compiler-artifact" and .profile.test and .executable) | .executable] | unique[]' coverage/targets.jsonl)
  if [[ ${#pids[@]} -eq 0 ]]; then
    echo '没有发现编译后的测试程序。请先运行 bash ci/coverage.sh build。' >&2
    return 1
  fi
  for i in "${!pids[@]}"; do
    wait "${pids[$i]}" || failed=1
  done
  cat "${logs[@]}" | tee coverage/tests.log
  return "$failed"
}

report() {
  cargo llvm-cov report -p mymedia-translation -p translation-core --json --output-path coverage/llvm.json \
    --ignore-filename-regex '/tests/'
}

case "${1:-all}" in
  build) build_tests ;;
  run) run_tests ;;
  report) report ;;
  all) build_tests; run_tests; report; python3 ci/check_coverage.py ;;
  *) echo '请选择 build、run、report，或不传参数执行全部检查。' >&2; exit 1 ;;
esac
