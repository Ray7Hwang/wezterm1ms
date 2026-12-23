#!/usr/bin/env bash
# Tags the pushed HEAD as a release of wezterm1ms, for every installed version
# to see it as newer:
#
#   bash ci/tag-release.sh v20261223
#   git push origin refs/tags/v20261223     builds and publishes it
#
# WezTerm asks GitHub whether the tag of the latest release is ahead of the
# commit it was built from (wezterm-gui/src/update.rs). Following upstream
# rebases our commits, which puts them on another line than the releases before
# it, and versions up to v20261222.2 took that for "nothing new". So the tag
# goes on a commit of its own, with the files of HEAD, and HEAD and the
# releases that HEAD does not come from as its parents: it is ahead of them all.
# That commit is on no branch, custom stays a straight line that can be rebased.
set -euo pipefail
cd "$(dirname "${BASH_SOURCE[0]}")/.."

fail() {
  echo "$*" >&2
  exit 1
}

TAG=${1:-}
[[ $TAG =~ ^v20[0-9]{6}(\.[0-9]+)?$ ]] || fail "usage: bash ci/tag-release.sh v20261223 (or v20261223.2)"
[ -z "$(git status --porcelain)" ] || fail "there are changes that are not committed"

git fetch --quiet origin custom 'refs/tags/v20*:refs/tags/v20*'
! git rev-parse --quiet --verify "refs/tags/$TAG" >/dev/null || fail "$TAG exists already"
HEAD_ID=$(git rev-parse HEAD)
[ "$HEAD_ID" = "$(git rev-parse FETCH_HEAD)" ] || fail "HEAD is not what is pushed to custom"

# Of HEAD and all releases, the ones that no other of them comes from
RELEASES=$(git tag -l 'v20*')
PARENTS=(-p "$HEAD_ID")
for commit in $(git merge-base --independent "$HEAD_ID" $RELEASES); do
  [ "$commit" = "$HEAD_ID" ] || PARENTS+=(-p "$commit")
done

if [ ${#PARENTS[@]} -gt 2 ]; then
  COMMIT=$(git commit-tree "$HEAD_ID^{tree}" "${PARENTS[@]}" -m "Release $TAG

The files of $(git rev-parse --short=9 "$HEAD_ID") on custom. The other parents are earlier
releases, for their update check to find this one ahead (ci/tag-release.sh).")
else
  COMMIT=$HEAD_ID
fi

for release in $RELEASES; do
  git merge-base --is-ancestor "$release" "$COMMIT" || fail "$TAG would not be ahead of $release"
done
git tag "$TAG" "$COMMIT"

git log -1 --format='%h %cd %s%n  parents: %p' "$TAG"
echo "ahead of all $(wc -w <<<"$RELEASES" | tr -d ' ') releases. To build and publish it: git push origin refs/tags/$TAG"
