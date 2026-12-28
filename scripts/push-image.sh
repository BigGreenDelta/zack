#!/bin/sh
# push-image.sh <registry/name> <folder> <tag>...
# Pushes the images in <folder>/*.tar.gz as one image for several platforms. Prints its digest.
set -eu
name=$1 folder=$2
shift 2
list=zack-image-$$
podman manifest create "$list" >&2
for file in "$folder"/*.tar.gz; do podman manifest add "$list" "docker-archive:$file" >&2; done
for tag in "$@"; do
  podman manifest push --all --digestfile "$folder/digest" ${INSECURE:+--tls-verify=false} "$list" "docker://$name:$tag" >&2
done
podman manifest rm "$list" >&2
cat "$folder/digest"
