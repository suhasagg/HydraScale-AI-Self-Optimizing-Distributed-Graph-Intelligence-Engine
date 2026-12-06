#!/usr/bin/env bash
set -euo pipefail
export HYDRA_TOKEN=local-development-token-32-bytes
export GATEWAY_TOKEN=local-ci-gateway-token-32-bytes-minimum
export HYDRA_URL=http://127.0.0.1:8443
export HYDRA_NAMESPACE=default HYDRA_GRAPH=default HYDRA_CELL=cell-0
export ENABLE_PREFETCH=true AUTO_TUNE=true PREDICTIVE_PREFETCH=true
image="ghcr.io/hydra-db/hydradb:0.5.0"
dir="$(mktemp -d)"
gateway_pid=""
cleanup() {
  if [[ -n "$gateway_pid" ]]; then kill "$gateway_pid" 2>/dev/null || true; fi
  docker logs hydrascale-ci-db 2>&1 | tail -100 || true
  docker rm -f hydrascale-ci-db >/dev/null 2>&1 || true
  sudo rm -rf "$dir"
}
trap cleanup EXIT
chmod 755 "$dir"
mkdir "$dir/store"
printf '%s\n' "$HYDRA_TOKEN" > "$dir/token"
chmod 600 "$dir/token"
sudo chown -R 10001:10001 "$dir/store" "$dir/token"
docker run -d --name hydrascale-ci-db -p 127.0.0.1:7687:7687 -p 127.0.0.1:8443:8443 -p 127.0.0.1:9090:9090 \
  -v "$dir/store:/data" -v "$dir/token:/run/secrets/auth-token:ro" \
  -e CLOUD_PROVIDER=local -e LOCAL_PATH=/data \
  -e GRAPH_NAMESPACE=default -e GRAPH_ID=default -e GRAPH_CELL_ID=cell-0 -e GRAPH_CELLS=cell-0 \
  -e GRAPH_NODE_ID=node-0 -e GRAPH_ADVERTISED_BOLT_ADDR=127.0.0.1:7687 \
  -e GRAPH_BOLT_NODE_ADDRESSES=node-0=127.0.0.1:7687 \
  -e GRAPH_AUTH_TOKEN_FILE=/run/secrets/auth-token -e GRAPH_ALLOW_PLAINTEXT=true "$image"
for i in $(seq 1 90); do curl -fsS http://127.0.0.1:9090/readyz && break || sleep 2; done
curl -fsS http://127.0.0.1:9090/readyz
cargo build --release
target/release/hydrascale &
gateway_pid=$!
for i in $(seq 1 30); do curl -fsS http://127.0.0.1:8080/readyz && break || sleep 1; done
curl -fsS http://127.0.0.1:8080/readyz
python3 bench/seed.py --nodes 200 --degree 5 --confirm-dedicated-graph
python3 bench/smoke.py
python3 bench/run.py --nodes 200 --requests 100 --workers 4 --warmup 10
