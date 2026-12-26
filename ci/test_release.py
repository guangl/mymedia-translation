"""Run the actual publisher in an isolated PATH with fake Git, Docker and GitHub commands."""

import hashlib
import shutil
import subprocess
import tempfile
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
GUIDE = "https://guangl.github.io/mymedia-translation/#release"
MOCK = """#!/bin/bash
set -eu
case "${0##*/} $*" in
  "cargo metadata "*) echo '{"packages":[{"name":"mymedia-translation","version":"0.1.0-rc.1"}]}' ;;
  "git rev-parse HEAD") echo "$GITHUB_SHA" ;;
  "git rev-parse refs/tags/"*) echo "${TAG_COMMIT:-$GITHUB_SHA}" ;;
  "docker load -i "*linux-amd64.tar.gz) echo amd64 >arch ;;
  "docker load -i "*linux-arm64.tar.gz) echo arm64 >arch ;;
  "docker image inspect "*)
    printf '[{"Os":"linux","Architecture":"%s","Config":{"Labels":{"org.opencontainers.image.revision":"%s","org.opencontainers.image.version":"0.1.0-rc.1"}}}]' "$(cat arch)" "${IMAGE_COMMIT:-$GITHUB_SHA}" ;;
  "docker login "*) read -r token || test "$token" = fixture; test -z "${LOGIN_FAILED:-}" ;;
  "docker push "*) test -z "${PUSH_FAILED:-}" ;;
  "docker buildx imagetools inspect "*) echo '{"manifests":[{"platform":{"os":"linux","architecture":"arm64"}},{"platform":{"os":"linux","architecture":"amd64"}}]}' ;;
  "docker tag "*|"docker buildx imagetools create "*|"gh release "*) ;;
  *) exit 2 ;;
esac
echo "${0##*/} $*" >>"$HOME/actions"
"""


class Release(unittest.TestCase):
    def setUp(self):
        folder = tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        self.root = Path(folder.name)
        (self.root / "dist").mkdir()
        (self.root / "ci").symlink_to(ROOT / "ci")
        for name in ("bash", "jq", "tr", "cat", "sha256sum"):
            (self.root / name).symlink_to(shutil.which(name))
        for name in ("cargo", "docker", "gh", "git"):
            cmd = self.root / name
            cmd.write_text(MOCK)
            cmd.chmod(0o700)
        for arch in ("amd64", "arm64"):
            self.asset = self.root / "dist" / f"mymedia-translation-0.1.0-rc.1-linux-{arch}.tar.gz"
            self.asset.write_bytes(arch.encode())
            digest = hashlib.sha256(self.asset.read_bytes()).hexdigest()
            Path(str(self.asset) + ".sha256").write_text(f"{digest}  {self.asset.name}\n")

    def publish(self, *, ok=False, **overrides):
        env = dict(HOME=str(self.root), PATH=str(self.root), GITHUB_EVENT_NAME="push",
                   GITHUB_REF="refs/tags/v0.1.0-rc.1", GITHUB_SHA="a" * 64,
                   GITHUB_REPOSITORY="Owner/Project", GITHUB_ACTOR="fixture", GH_TOKEN="fixture")
        env.update(overrides)
        log = self.root / "actions"
        log.write_text("")
        run = subprocess.run(["bash", "ci/publish.sh"], cwd=self.root, env=env,
                             capture_output=True, text=True, timeout=10)
        self.assertEqual(run.returncode == 0, ok, run.stderr)
        if not ok:
            self.assertNotIn("gh release edit", log.read_text())
            self.assertIn(GUIDE, run.stderr)
        return log.read_text()

    def test_rejects_wrong_events_tags_commits_and_archives_before_publication(self):
        for override in [
            {"GITHUB_EVENT_NAME": "pull_request"},
            {"GITHUB_EVENT_NAME": "workflow_dispatch"},
            {"GITHUB_REF": "refs/heads/main"},
            {"GITHUB_REF": "refs/tags/v0.1.0"},
            {"TAG_COMMIT": "b" * 64},
            {"IMAGE_COMMIT": "b" * 64},
        ]:
            with self.subTest(override):
                self.assertNotIn("gh release", self.publish(**override))
        self.asset.write_bytes(b"corrupt")
        self.assertNotIn("gh release", self.publish())

    def test_registry_failure_leaves_draft(self):
        for failure in ("LOGIN_FAILED", "PUSH_FAILED"):
            with self.subTest(failure):
                self.assertIn("gh release create", self.publish(**{failure: "1"}))

    def test_checks_both_images_before_creating_draft_and_publishes_last(self):
        log = self.publish(ok=True)
        before, after = log.split("gh release create")
        self.assertEqual(before.count("docker image inspect"), 2)
        self.assertIn("--prerelease --latest=false", after)
        self.assertIn(GUIDE, after)
        self.assertEqual(after.count("docker push ghcr.io/owner/project:v0.1.0-rc.1-"), 2)
        self.assertIn("docker buildx imagetools inspect", after)
        self.assertTrue(after.rstrip().endswith("gh release edit v0.1.0-rc.1 --draft=false"))


if __name__ == "__main__":
    unittest.main()
