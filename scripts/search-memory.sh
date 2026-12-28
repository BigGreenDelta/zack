#!/usr/bin/env bash
# What the search model costs a server, and that it never costs the server itself.
# Needs the stack of docker-compose.yml running with a built image. Used by CI.
set -euo pipefail
image=$(docker compose images -q zack)
network=$(docker inspect -f '{{range $k, $v := .NetworkSettings.Networks}}{{$k}}{{end}}' "$(docker compose ps -q zack)")
url=$(docker compose exec -T zack printenv DATABASE_URL)

# server <name> <docker options...>: healthy, or the script fails with its log.
server() {
  local name=search-$1; shift
  docker rm -f "$name" >/dev/null 2>&1 || true
  docker run -d --name "$name" --network "$network" -e DATABASE_URL="$url" -e ZACK_DEV_MODE=1 "$@" "$image" >/dev/null
  for _ in $(seq 100); do
    if docker exec "$name" curl -fsS http://127.0.0.1:3000/api/health >/dev/null 2>&1; then return; fi
    sleep 0.2
  done
  docker logs "$name"; echo "$name is not healthy"; exit 1
}
said() { # said <name> <text>: waits until the log has it
  for _ in $(seq 100); do
    if docker logs "search-$1" 2>&1 | grep -F "$2"; then return; fi
    sleep 0.2
  done
  docker logs "search-$1"; echo "$1 never said: $2"; exit 1
}
memory() { docker exec "search-$1" awk -v n="$1" '/^(VmRSS|VmHWM)/{v[$1]=$2/1024} END{printf "%s: %d MB now, %d MB at most\n",n,v["VmRSS:"],v["VmHWM:"]}' /proc/1/status; }

docker image inspect -f 'image: {{.Size}} bytes' "$image"
server words -e ZACK_SEARCH_MODEL_DIR=off & server model & server missing -e ZACK_SEARCH_MODEL_DIR=/nowhere &
server small --memory 256m --memory-swap 256m & server half --memory 512m --memory-swap 512m &
for job in $(jobs -p); do wait "$job"; done
said words "switched off"; said model "search model ready"; said missing "is not there"
said small "of memory are free"; said half "search model ready"
memory words; memory model; memory small; memory half
for name in words model missing small half; do
  docker exec "search-$name" curl -fsS http://127.0.0.1:3000/api/health | grep -o '"search_model":[^,}]*'
  test "$(docker inspect -f '{{.State.OOMKilled}} {{.RestartCount}}' "search-$name")" = "false 0"
  docker rm -f "search-$name" >/dev/null
done
