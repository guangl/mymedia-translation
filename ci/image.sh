#!/usr/bin/env bash
set -euo pipefail
arch=${1:-}
case "$arch" in
  amd64|arm64) ;;
  *) echo '请在对应架构的 Linux Docker 环境中传入 amd64 或 arm64。' >&2; exit 1 ;;
esac

version=$(bash ci/version.sh)
revision=$(git rev-parse HEAD)
image="mymedia-translation:v$version"
docker build --build-arg "VERSION=$version" --build-arg "REVISION=$revision" -t "$image" . || {
  echo '镜像构建失败。请核对基础镜像、Cargo.lock 和上方构建日志。' >&2
  exit 1
}
if [[ "$(docker image inspect -f '{{.Os}}/{{.Architecture}}' "$image")" != "linux/$arch" ]]; then
  echo "镜像架构不匹配。请在 linux/$arch 运行器上构建。" >&2
  exit 1
fi

if ! docker run --rm --read-only --network none --entrypoint cat "$image" \
    /usr/share/doc/mymedia-translation/NOTICE | cmp - docs/NOTICE; then
  echo '镜像内的署名声明与文档不一致。请检查 Dockerfile 的复制路径和构建上下文。' >&2
  exit 1
fi

if [[ "$(docker run --rm --read-only --network none "$image" --version)" != "mymedia-translation $version" ]]; then
  echo '可执行文件版本与 Cargo.toml 不符。请重新构建镜像并核对 --version 输出。' >&2
  exit 1
fi

id=$(docker run -d --read-only --cap-drop ALL -p 127.0.0.1::8788 \
  -e MYMEDIA_TRANSLATION_TOKEN=fixture-only-translation-token -e MYMEDIA_DEEPSEEK_API_KEY=fixture-only-model-key "$image") || {
    echo '无法启动只读容器。请核对 Docker 状态、镜像入口和运行目录权限。' >&2
    exit 1
  }
trap 'docker rm -f "$id" >/dev/null' EXIT
url="http://$(docker port "$id" 8788/tcp)"
if [[ "$(curl -sS --max-time 5 --retry 5 --retry-connrefused -o /dev/null -w '%{http_code}' "$url/health")" != 204 ]]; then
  echo '健康检查未返回 204。请核对监听地址、容器端口和启动配置。' >&2
  docker logs "$id"
  exit 1
fi
reply=$(mktemp)
trap 'rm -f "$reply"; docker rm -f "$id" >/dev/null' EXIT
if [[ "$(curl -sS --max-time 5 -o "$reply" -w '%{http_code}' -H 'Content-Type: application/json' \
  -d '{"target_language":"zh","texts":["Hello"]}' "$url/translate")" != 401 ]] ||
  ! jq -e '.error.code == "unauthorized" and .error.retryable == false and
    (.error.action | type == "string" and length > 0)' "$reply" >/dev/null; then
  echo '鉴权检查失败。请确认缺少令牌的请求返回 401、unauthorized 和非空处理建议。' >&2
  exit 1
fi
if [[ "${GITHUB_REF:-}" == refs/tags/v* ]]; then
  mkdir -p dist
  archive="mymedia-translation-$version-linux-$arch.tar.gz"
  docker save "$image" | gzip > "dist/$archive"
  (cd dist && sha256sum "$archive" > "$archive.sha256")
fi
