#!/bin/sh
# The steps of .github/workflows/server-image.yml. server-image.test.sh tries them against a registry on this computer.
#   pack <folder with *.tar.gz> <layout>      one image for all platforms, as files. Prints its digest
#   push <layout> <digest> <name> <version>   puts exactly these files into a registry. A version never changes
#   tag <name> <digest> <tag>                 gives an image that is there another tag
#   digest <name>:<tag>                       prints the digest, or nothing when there is no such image
#   public <name> <digest>                    fails when only we can download it
#   newest < releases.json                    the newest finished release, from: gh release list --json tagName,isDraft,isPrerelease
set -eu
stop() { echo "$1" >&2; exit 1; }
SKOPEO=quay.io/skopeo/stable@sha256:ad6aa2b49df5d4307fbb1e414cae61b6e4cd11a50ff9dc3e1d30c6461e7b02ca
skopeo() {
  if [ -f "$HOME/.docker/config.json" ]; then
    docker run --rm --network host -v "$PWD:/work" -w /work \
      -v "$HOME/.docker/config.json:/auth.json:ro" -e REGISTRY_AUTH_FILE=/auth.json "$SKOPEO" "$@"
  else
    docker run --rm --network host -v "$PWD:/work" -w /work "$SKOPEO" "$@"
  fi
}
# Only a registry on this computer may do without TLS.
plain() { case $1 in localhost:*) echo "--$2tls-verify=false" ;; *) echo "--$2tls-verify=true" ;; esac; }
sum() { echo "sha256:$(sha256sum "$1" | cut -d ' ' -f 1)"; }
digest() {
  answer=$(mktemp)
  if skopeo inspect --raw "$(plain "$1" "")" "docker://$1" > "$answer" 2> "$answer.error"; then
    sum "$answer"
  elif ! grep -qiE 'manifest unknown|name unknown|denied|not found' "$answer.error"; then
    cat "$answer.error" >&2
    rm -f "$answer" "$answer.error"
    return 1
  fi
  rm -f "$answer" "$answer.error"
}

case ${1:-} in
pack)
  list=zack-$$
  podman manifest create "$list" >&2
  for file in "$2"/*.tar.gz; do podman manifest add "$list" "docker-archive:$file" >&2; done
  podman manifest push --all "$list" "dir:$3" >&2
  podman manifest rm "$list" >&2
  sum "$3/manifest.json"
  ;;
push)
  [ "$(sum "$2/manifest.json")" = "$3" ] || stop "These files are not the ones that were tested."
  there=$(digest "$4:$5")
  [ -z "$there" ] || [ "$there" = "$3" ] || stop "$5 is published already, as $there. A version never changes."
  skopeo copy --all --preserve-digests --retry-times 3 "$(plain "$4" dest-)" "dir:$2" "docker://$4:$5" >&2
  [ "$(digest "$4:$5")" = "$3" ] || stop "The registry has something else than what was sent."
  ;;
tag)
  skopeo copy --all --preserve-digests --retry-times 3 "$(plain "$2" src-)" "$(plain "$2" dest-)" "docker://$2@$3" "docker://$2:$4" >&2
  [ "$(digest "$2:$4")" = "$3" ] || stop "$4 did not move."
  ;;
digest) digest "$2" ;;
public) skopeo inspect --raw --no-creds "$(plain "$2" "")" "docker://$2@$3" > /dev/null ;;
newest)
  jq -r '[.[] | select(.isDraft or .isPrerelease | not) | .tagName | select(test("^v2-desktop-[0-9]+[.][0-9]+[.][0-9]+$"))]
    | max_by(ltrimstr("v2-desktop-") | split(".") | map(tonumber)) // empty'
  ;;
*) stop "usage: see the top of $0" ;;
esac
