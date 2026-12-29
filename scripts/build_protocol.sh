#!/usr/bin/env bash
set -euo pipefail

repo_root="$(cd "$(dirname "$0")/.." && pwd)"
# shellcheck source=scripts/stellar_cli.sh
source "$repo_root/scripts/stellar_cli.sh"
require_stellar_cli
export CARGO_TARGET_DIR="$repo_root/target/protocol"

# 배포 대상은 deploy_steps.sh에서 별도로 선택함
contracts=(
    nav_oracle price_feed_adapter market_registry protocol_config
    collateral_vault collateral_vault_factory lending_vault
    permission_adapter participant_registry fixed_price_adapter
    repo_router repo_market market_factory
    price_adapter  # 외부 가격 피드로 담보를 평가함. 기본 배포에는 포함하지 않고 통합 테스트에서 사용함
)
for contract in "${contracts[@]}"; do
    stellar contract build --manifest-path "$repo_root/contracts/$contract/Cargo.toml" --out-dir "$repo_root/artifacts"
done
