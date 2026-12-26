#!/usr/bin/env bash
set -euo pipefail

guide="https://guangl.github.io/mymedia-translation/#release"
fail() {
  echo "$1 发布指南见 $guide" >&2
  exit 1
}

[[ "${GITHUB_EVENT_NAME:-}" == push && "${GITHUB_REF:-}" == refs/tags/v* ]] ||
  fail '只允许通过推送版本标签发版。请先完成主分支验证，再推送 v<版本> 标签。'
version=${VERIFIED_VERSION:-}
if [[ -z "$version" ]]; then
  version=$(bash ci/version.sh) || fail '版本校验失败。请按上方提示修正后再发版。'
fi
tag="v$version"
[[ "$GITHUB_REF" == "refs/tags/$tag" ]] || fail '标签与已验证版本不一致。请检查本次验证的输出。'
[[ "$(git rev-parse HEAD)" == "$GITHUB_SHA" &&
   "$(git rev-parse "refs/tags/$tag^{commit}")" == "$GITHUB_SHA" ]] ||
  fail '标签已变更或检出提交不匹配。请核对发布提交并重新运行完整验证。'
repository=$(printf '%s' "$GITHUB_REPOSITORY" | tr '[:upper:]' '[:lower:]')
image="ghcr.io/$repository:$tag"
local_image="mymedia-translation:$tag"

# Each archive has the same local tag. Retag each loaded image before loading the next.
cd dist || fail '缺少发布目录。请检查两个架构的镜像产物是否都已下载到 dist。'
assets=()
for arch in amd64 arm64; do
  archive="mymedia-translation-$version-linux-$arch.tar.gz"
  [[ -s "$archive" ]] ||
    fail "$arch 镜像包缺失或为空。请核对归档上传和下载步骤，并重新运行该标签的构建。"
  docker load -i "$archive" || fail "无法加载 $archive。请检查 Docker 磁盘空间并重新下载附件。"
  docker image inspect "$local_image" | jq -e --arg arch "$arch" --arg rev "$GITHUB_SHA" --arg ver "$version" '
    .[0] | .Os == "linux" and .Architecture == $arch and
    .Config.Labels["org.opencontainers.image.revision"] == $rev and
    .Config.Labels["org.opencontainers.image.version"] == $ver' >/dev/null ||
    fail "$arch 镜像与待发布提交或版本不一致。请重新构建该标签下的镜像。"
  docker tag "$local_image" "$image-$arch" ||
    fail "标记 $arch 镜像失败。请检查本地镜像标签和仓库名称。"
  assets+=("$archive")
done

# Only advance the stable channel along its existing history. A maintenance
# release from an older branch keeps its own versioned image and Release.
promote=true
flags=(--draft --verify-tag --title "MyMedia Translation $tag")
if [[ "$version" == *-* ]]; then
  promote=false
  flags+=(--prerelease --latest=false)
elif git show-ref --verify --quiet refs/remotes/origin/latest &&
  ! git merge-base --is-ancestor refs/remotes/origin/latest HEAD; then
  promote=false
  flags+=(--latest=false)
fi
notes="多架构镜像 $image。离线部署请下载对应架构的 .tar.gz，核对 GitHub 提供的摘要后执行 docker load -i 文件名。本地镜像为 $local_image。发布指南见 $guide"
gh release create "$tag" "${flags[@]}" --notes "$notes" "${assets[@]}" ||
  fail '创建草稿失败。请检查 contents 写入权限、远端标签、同名 Release 和残留草稿。'

printf '%s' "$GH_TOKEN" | docker login ghcr.io -u "$GITHUB_ACTOR" --password-stdin ||
  fail 'GHCR 登录失败。请核对 Actions 令牌的 packages 写入权限，保留草稿供排查。'
for arch in amd64 arm64; do
  docker push "$image-$arch" ||
    fail "上传 $arch 镜像失败。请检查 GHCR 仓库授权和网络，保留草稿供排查。"
done
docker buildx imagetools create -t "$image" "$image-amd64" "$image-arm64" ||
  fail '合并镜像失败。请确认两个架构均已上传，核对 Buildx 版本并处理草稿。'
manifest=$(docker buildx imagetools inspect --raw "$image") ||
  fail '无法读取版本镜像清单。请检查 GHCR 访问权限和网络，保留草稿供排查。'
jq -e '
  [.manifests[].platform | select(.os == "linux") | .architecture] | sort == ["amd64","arm64"]' <<< "$manifest" >/dev/null ||
  fail '多架构清单不完整。请检查两个架构标签及 GHCR 清单，保留草稿供排查。'
if [[ "$promote" == true ]]; then
  latest="ghcr.io/$repository:latest"
  docker buildx imagetools create -t "$latest" "$image" ||
    fail '无法更新 latest 镜像。请核对 GHCR 写入权限和版本镜像清单，保留草稿供排查。'
  actual=$(docker buildx imagetools inspect --raw "$latest") && [[ "$actual" == "$manifest" ]] ||
    fail 'latest 与版本清单不一致。请检查是否有并发发布，并从正确的版本镜像重新标记 latest。'
fi
gh release edit "$tag" --draft=false ||
  fail '镜像已上传，Release 仍是草稿。请检查附件和 contents 写入权限后再发布。'
if [[ "$promote" == true ]]; then
  # Use the job token without persisting credentials or forcing a branch move.
  git -c credential.helper= -c 'credential.helper=!gh auth git-credential' push origin HEAD:refs/heads/latest ||
    fail '版本和镜像已发布，Git latest 分支更新失败。请核对分支权限和发布顺序，仅从已发布标签快进该分支。'
fi
