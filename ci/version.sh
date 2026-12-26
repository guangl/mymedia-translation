#!/usr/bin/env bash
set -euo pipefail

# Cargo validates SemVer. Restrict release names to tags that Docker can also use.
version=$(cargo metadata --locked --format-version 1 --no-deps |
  jq -er '.packages[] | select(.name == "mymedia-translation") | .version') || {
    echo '无法读取版本。请在翻译仓库根目录核对 Cargo.toml 和 Cargo.lock。' >&2
    exit 1
  }
if [[ ! "$version" =~ ^[0-9]+\.[0-9]+\.[0-9]+(-[A-Za-z0-9.-]+)?$ || ${#version} -gt 121 ]]; then
  echo '版本无法用作镜像标签。请使用不带 +构建信息、长度不超过 121 的 SemVer 版本。' >&2
  exit 1
fi
if [[ "${GITHUB_REF:-}" == refs/tags/* && "$GITHUB_REF" != "refs/tags/v$version" ]]; then
  echo "标签与 Cargo.toml 不一致。请核对发版提交，并使用 v$version 标记该版本。" >&2
  exit 1
fi
echo "$version"
