#!/usr/bin/env bash
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"

BUILD_ENV="${BUILD_ENV:-mainnet}"
GAS_BUDGET="${GAS_BUDGET:-500000000}"

ACTIVE_ENV="$(sui client active-env 2>/dev/null || echo "")"
if [[ "${ACTIVE_ENV}" != "${BUILD_ENV}" ]]; then
  echo "error: sui client active-env is '${ACTIVE_ENV:-unknown}' but BUILD_ENV=${BUILD_ENV}." >&2
  echo "Run: sui client switch --env ${BUILD_ENV}" >&2
  exit 1
fi

if [[ ! -f Published.toml ]]; then
  echo "Published.toml not found. Run scripts/publish.sh first." >&2
  exit 1
fi

extract_hex() {
  # Prefer grep -oE; fall back to sed if needed.
  if command -v grep >/dev/null 2>&1; then
    grep -oE '0x[a-f0-9]{64}' | head -1 || true
  else
    sed -n 's/.*\(0x[a-f0-9]\{64\}\).*/\1/p' | head -1 || true
  fi
}

UPGRADE_CAP="${UPGRADE_CAP:-}"
if [[ -z "${UPGRADE_CAP}" ]]; then
  UPGRADE_CAP="$(grep -A1 'upgrade-capability' Published.toml | extract_hex || true)"
fi
if [[ -z "${UPGRADE_CAP}" ]]; then
  echo "Set UPGRADE_CAP=0x... or ensure Published.toml has upgrade-capability." >&2
  exit 1
fi

VAULT_ID="${SNIP_VAULT_OBJECT_ID:-}"
ADMIN_CAP="${ADMIN_CAP:-}"
# Set SKIP_DEPENDENCY_VERIFICATION=1 if Cetus/Bluefin pin different IntegerMate upgrades.
SKIP_DEP_VERIFY="${SKIP_DEPENDENCY_VERIFICATION:-0}"

echo "==> Building snip_vault (build-env=${BUILD_ENV})..."
sui move build --build-env "${BUILD_ENV}"

UPGRADE_ARGS=(--upgrade-capability "${UPGRADE_CAP}" --gas-budget "${GAS_BUDGET}")
if [[ "${SKIP_DEP_VERIFY}" == "1" || "${SKIP_DEP_VERIFY}" == "true" ]]; then
  UPGRADE_ARGS+=(--skip-dependency-verification)
  echo "==> Upgrading package (cap=${UPGRADE_CAP}, skip-dependency-verification)..."
else
  echo "==> Upgrading package (cap=${UPGRADE_CAP})..."
fi
UPGRADE_OUT="$(sui client upgrade "${UPGRADE_ARGS[@]}" 2>&1)"
echo "$UPGRADE_OUT"

PACKAGE_ID="$(echo "$UPGRADE_OUT" | extract_hex | head -1 || true)"
# Prefer an explicit PackageID line when present.
if echo "$UPGRADE_OUT" | grep -q 'PackageID:'; then
  PACKAGE_ID="$(echo "$UPGRADE_OUT" | grep -oE 'PackageID: 0x[a-f0-9]+' | head -1 | awk '{print $2}' || true)"
fi
echo ""
echo "SNIP_VAULT_PACKAGE=${PACKAGE_ID:-<check Published.toml>}"

if [[ -n "${VAULT_ID}" && -n "${ADMIN_CAP}" && -n "${PACKAGE_ID}" ]]; then
  echo "==> Syncing vault package_version (required — old package IDs abort after this)..."
  sui client ptb \
    --move-call "${PACKAGE_ID}::vault::sync_package_version" "@${ADMIN_CAP}" "@${VAULT_ID}" \
    --gas-budget 50000000
else
  cat <<EOF

Next steps (required after every upgrade):
1. Update SNIP_VAULT_PACKAGE in indexer .env to the new package ID
2. Call sync_package_version so old package moveCalls abort:

   sui client ptb \\
     --move-call "\$SNIP_VAULT_PACKAGE::vault::sync_package_version" "@\$ADMIN_CAP" "@\$SNIP_VAULT_OBJECT_ID" \\
     --gas-budget 50000000

Or re-run with SNIP_VAULT_OBJECT_ID and ADMIN_CAP set.

EOF
fi
