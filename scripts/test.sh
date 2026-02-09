#!/usr/bin/env bash
set -euo pipefail

PASS=0
FAIL=0

report() {
  local name="$1"
  local result="$2"
  if [[ "${result}" -eq 0 ]]; then
    echo "TEST: ${name}... PASS"
    PASS=$((PASS + 1))
  else
    echo "TEST: ${name}... FAIL"
    FAIL=$((FAIL + 1))
  fi
}

echo "=== Running E2E Tests ==="
echo ""

# Test 1: Client Tailscale status shows gateway peer
result=0
kubectl exec -n client-side client -c tailscale -- \
  tailscale status --json 2>/dev/null \
  | jq -e '.Peer | to_entries | map(.value) | any(.HostName == "gateway")' > /dev/null 2>&1 \
  || result=1
report "Client sees gateway peer" "${result}"

# Test 2: Gateway Tailscale status shows client peer
result=0
kubectl exec -n server-side gateway -c tailscale -- \
  tailscale status --json 2>/dev/null \
  | jq -e '.Peer | to_entries | map(.value) | any(.HostName == "client")' > /dev/null 2>&1 \
  || result=1
report "Gateway sees client peer" "${result}"

# Test 3: Tailscale ping from client to gateway
result=0
kubectl exec -n client-side client -c tailscale -- \
  tailscale ping -c 1 gateway > /dev/null 2>&1 \
  || result=1
report "Tailscale ping client -> gateway" "${result}"

# Test 4: Direct destination access (baseline, via K8s DNS from client pod)
result=0
HTTP_CODE=$(kubectl exec -n client-side client -c curl -- \
  curl -s -o /dev/null -w '%{http_code}' \
    http://destination.server-side.svc.cluster.local/ 2>/dev/null) || true
[[ "${HTTP_CODE}" == "200" ]] || result=1
report "Direct destination access (baseline)" "${result}"

# Test 5: E2E curl through tunnel returns HTTP 200
# Retry up to 3 times to allow WireGuard tunnel warm-up after cold start.
result=1
for attempt in 1 2 3; do
  HTTP_CODE=$(kubectl exec -n client-side client -c curl -- \
    curl -s -o /dev/null -w '%{http_code}' --connect-timeout 5 --max-time 10 \
      --proxy http://localhost:10000 --proxytunnel \
      http://destination.server-side.svc.cluster.local/ 2>/dev/null) || true
  if [[ "${HTTP_CODE}" == "200" ]]; then
    result=0
    break
  fi
  sleep 2
done
report "E2E tunnel returns HTTP 200" "${result}"

# Test 6: Client Envoy loaded admission controller dynamic module
result=0
kubectl logs -n client-side client -c envoy 2>/dev/null \
  | grep -q "admission controller network filter started" \
  || result=1
report "Client Envoy loaded admission controller module" "${result}"

# Test 7: Gateway Envoy loaded admission controller dynamic module
result=0
kubectl logs -n server-side gateway -c envoy 2>/dev/null \
  | grep -q "admission controller HTTP filter started" \
  || result=1
report "Gateway Envoy loaded admission controller module" "${result}"

# Test 8: E2E response body contains nginx welcome page
result=0
BODY=$(kubectl exec -n client-side client -c curl -- \
  curl -s --connect-timeout 5 --max-time 10 \
    --proxy http://localhost:10000 --proxytunnel \
    http://destination.server-side.svc.cluster.local/ 2>/dev/null) || true
echo "${BODY}" | grep -q "Welcome to nginx" || result=1
report "E2E response contains nginx welcome" "${result}"

echo ""
echo "=== Results: ${PASS} passed, ${FAIL} failed ==="

if [[ "${FAIL}" -gt 0 ]]; then
  exit 1
fi
