#!/usr/bin/env bash
set -euo pipefail

fail() {
  echo "$1" >&2
  exit 1
}

arch=${1:-}
stage=${2:-all}
case "$arch" in
  amd64|arm64) ;;
  *) fail '请在对应架构的 Linux Docker 环境中传入 amd64 或 arm64。' ;;
esac
case "$stage" in
  build|inspect|smoke|archive|all) ;;
  *) fail '未知镜像阶段。请使用 build、inspect、smoke、archive 或省略阶段运行全套检查。' ;;
esac

# The plan job validates the version once. Local runs derive it from Cargo.
version=${IMAGE_VERSION:-}
if [[ -z "$version" ]]; then
  version=$(bash ci/version.sh)
fi
[[ "$version" != *[!A-Za-z0-9.-]* ]] || fail 'IMAGE_VERSION 格式无效。请使用版本检查输出，不要包含路径或构建信息。'
image="mymedia-translation:v$version"

build_image() {
  docker build --build-arg "VERSION=$version" --build-arg "REVISION=$revision" -t "$image" . ||
    fail '镜像构建失败。请核对基础镜像、Cargo.lock 和上方构建日志。'
}

inspect_image() {
  local metadata platform actual_version actual_revision binary_version
  metadata=$(docker image inspect -f '{{.Os}}/{{.Architecture}}|{{index .Config.Labels "org.opencontainers.image.version"}}|{{index .Config.Labels "org.opencontainers.image.revision"}}' "$image") ||
    fail "无法读取 $image。请先在同一运行器执行 build，并核对 Docker 状态。"
  IFS='|' read -r platform actual_version actual_revision <<< "$metadata"
  [[ "$platform" == "linux/$arch" ]] ||
    fail "镜像架构不匹配。请在 linux/$arch 运行器上构建。"
  [[ "$actual_version" == "$version" && "$actual_revision" == "$revision" ]] ||
    fail '镜像版本或提交与当前代码不符。请核对 VERSION、REVISION 构建参数并重新构建。'

  docker run --rm --pull=never --read-only --network none --entrypoint cat "$image" \
    /usr/share/doc/mymedia-translation/NOTICE | cmp - docs/NOTICE ||
    fail '镜像内的署名声明与文档不一致。请检查 Dockerfile 的复制路径和构建上下文。'
  binary_version=$(docker run --rm --pull=never --read-only --network none "$image" --version) ||
    fail '无法启动镜像读取版本。请检查入口程序及运行器架构。'
  [[ "$binary_version" == "mymedia-translation $version" ]] ||
    fail '可执行文件版本与 Cargo.toml 不符。请重新构建镜像并核对 --version 输出。'
}

smoke_image() (
  reply=$(mktemp) || fail '无法保存鉴权响应。请检查临时目录写权限与空间。'
  trap 'rm -f "$reply"' EXIT
  id=$(docker run -d --pull=never --read-only --cap-drop ALL -p 127.0.0.1::8788 \
    -e MYMEDIA_TRANSLATION_TOKEN=fixture-only-translation-token -e MYMEDIA_DEEPSEEK_API_KEY=fixture-only-model-key "$image") ||
    fail '无法启动只读容器。请先在本机构建镜像，并核对 Docker 状态和镜像入口。'
  trap 'rm -f "$reply"; docker rm -f "$id" >/dev/null' EXIT
  address=$(docker port "$id" 8788/tcp) || fail '无法获取容器端口。请检查容器状态及 8788/tcp 映射。'
  url="http://$address"
  if ! code=$(curl -sS --max-time 5 --retry 5 --retry-connrefused -o /dev/null -w '%{http_code}' "$url/health") ||
    [[ "$code" != 204 ]]; then
    docker logs "$id" || true
    fail '健康检查未返回 204。请核对监听地址、容器端口和启动配置。'
  fi
  if ! code=$(curl -sS --max-time 5 -o "$reply" -w '%{http_code}' -H 'Content-Type: application/json' \
    -d '{"target_language":"zh","texts":["Hello"]}' "$url/translate") || [[ "$code" != 401 ]] ||
    ! jq -e '.error.code == "unauthorized" and .error.retryable == false and
      (.error.action | type == "string" and length > 0)' "$reply" >/dev/null; then
    fail '鉴权检查失败。请确认缺少令牌的请求返回 401、unauthorized 和非空处理建议。'
  fi
)

archive_image() {
  [[ "${GITHUB_REF:-}" == refs/tags/v* ]] || return 0
  [[ "$GITHUB_REF" == "refs/tags/v$version" ]] ||
    fail "标签与镜像版本不符。请核对发布提交并使用 v$version 标签。"
  local archive="mymedia-translation-$version-linux-$arch.tar.gz"
  mkdir -p dist || fail '无法创建 dist 目录。请检查工作区权限。'
  docker save "$image" | gzip > "dist/$archive" ||
    fail '镜像导出失败。请检查本机镜像标签和可用磁盘空间，再重新归档。'
  (cd dist && sha256sum "$archive" > "$archive.sha256") ||
    fail '无法生成校验和。请确认已安装 sha256sum，检查目录权限并重新归档。'
}

if [[ "$stage" == all || "$stage" == build || "$stage" == inspect ]]; then
  revision=$(git rev-parse HEAD) || fail '无法读取当前提交。请在翻译服务仓库根目录执行镜像检查。'
fi
case "$stage" in
  all) build_image; inspect_image; smoke_image; archive_image ;;
  *) "${stage}_image" ;;
esac
