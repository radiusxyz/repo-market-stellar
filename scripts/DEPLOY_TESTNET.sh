#!/usr/bin/env bash
# Stellar Testnet에 계약을 배포함. repo-market-sandbox-stellar의 stellar-testnet 프로필들이 호출함.
#   DEPLOY_TESTNET.sh --check      도구와 빌드 결과, 외부 자산 모드의 SAC 주소를 확인함
#   DEPLOY_TESTNET.sh              배포하거나 중단된 배포를 이어서 진행함
#   DEPLOY_TESTNET.sh --fund G...  계정에 모의 자산을 보내고 담보 사용을 승인함
# STELLAR_TESTNET_ASSETS로 자산을 고름.
#   mock        배포자가 USDC, USDM1, WTGXX를 발행함 (기본값)
#   wisdomtree  Sandbox 외부 자산 주소록에서 USDC·USDM1·WTGXX 발행자와 SAC를 읽음
set -euo pipefail
umask 077
export LC_ALL=C

root=$(cd "$(dirname "$0")/.." && pwd)
cd "$root"
# shellcheck source=scripts/deploy_steps.sh
source scripts/deploy_steps.sh

assets_kind=${STELLAR_TESTNET_ASSETS:-mock}
case "$assets_kind" in
    mock | wisdomtree) ;;
    *) fail "STELLAR_TESTNET_ASSETS must be mock or wisdomtree" ;;
esac
if [[ $assets_kind == wisdomtree && ${1:-} == --fund ]]; then
    fail "Only Circle and WisdomTree can issue these assets; --fund works with mock assets"
fi

# 검사용 하위 프로세스에는 배포자 키를 전달하지 않음
issuer_key=${STELLAR_DEPLOYER_KEY:-}
unset STELLAR_DEPLOYER_KEY
if [[ ${1:-} != --fund ]]; then check_tools; fi
# 외부 자산은 서명이나 네트워크 연결 전에 Testnet SAC 주소를 대조함.
unset STELLAR_NETWORK STELLAR_ACCOUNT STELLAR_SIGN_WITH_KEY STELLAR_RPC_HEADERS
export STELLAR_NETWORK_PASSPHRASE='Test SDF Network ; September 2015'
export STELLAR_NO_CACHE=true
export STELLAR_RPC_URL=${STELLAR_TESTNET_RPC_URL:-https://soroban-testnet.stellar.org}
if [[ $assets_kind == wisdomtree ]]; then
    # Sandbox CLI는 모드만 전달함. 프로필의 공개 주소록에서 한 번에 읽어 같은 배포본을 검사함.
    asset_book=${RADIUS_ASSET_BOOK:-"$root/../repo-market-sandbox-stellar/deployments/stellar-testnet-wisdomtree.json"}
    external_assets=$(jq -ce --arg network "$(digest "$STELLAR_NETWORK_PASSPHRASE")" '
        select(.network == "testnet" and .networkId == $network)
        | select(.issuers.cash != .issuers.collateral)
        | {issuers, contracts}
    ' "$asset_book") || fail "Expected a Stellar Testnet external asset book: $asset_book"
    check_sac() {
        local issuer expected address
        issuer=$(jq -er --arg name "$1" '.issuers[$name] | strings' <<<"$external_assets") || return 1
        expected=$(jq -er --arg name "$1" '.contracts[$name] | strings' <<<"$external_assets") || return 1
        address=$(stellar contract id asset --asset "$2:$issuer") || return 1
        [[ $address == "$expected" ]] || fail "$2 issuer and Testnet SAC do not match"
        printf '%s' "$issuer"
    }
    cash_issuer=$(check_sac cash USDC)
    usdm1_issuer=$(check_sac usdm1 USDM1)
    collateral_issuer=$(check_sac collateral WTGXX)
else
    unset cash_issuer usdm1_issuer collateral_issuer
fi
if [[ ${1:-} == --check ]]; then
    stellar --version
    exit 0
fi

state=${STELLAR_DEPLOYMENT_STATE_PATH:?Set STELLAR_DEPLOYMENT_STATE_PATH}
[[ $state == /*/state.json ]] || fail "Expected an absolute path to state.json"
dir=${state%/*}
[[ -n $issuer_key ]] || fail "Set STELLAR_DEPLOYER_KEY"
horizon=${STELLAR_TESTNET_HORIZON_URL:-https://horizon-testnet.stellar.org}
# 공용 네트워크가 붐빌 때를 위한 거래당 최대 우선 수수료(stroop). 실제로는 필요한 만큼만 냄.
export STELLAR_INCLUSION_FEE=1000000
rpc_options=(--retry 4 --retry-delay 2)
confirm_attempts=90

network=$(rpc getNetwork) || fail "Stellar Testnet RPC unavailable at $STELLAR_RPC_URL"
[[ $(jq -r .passphrase <<<"$network") == "$STELLAR_NETWORK_PASSPHRASE" ]] || fail "Refusing an RPC that is not Testnet"

mkdir -p "$dir"
keys=$(mktemp -d "$dir/keys.XXXXXX")
trap 'rm -rf "$keys"' EXIT
STELLAR_SECRET_KEY=$issuer_key stellar keys add deployer --secret-key --config-dir "$keys" --quiet </dev/null >/dev/null 2>&1 ||
    fail "STELLAR_DEPLOYER_KEY is not a secret key"
issuer=$(stellar keys public-key deployer --config-dir "$keys")
rm -rf "$keys"

account_status() {
    curl -sS --max-time 15 ${rpc_options[@]+"${rpc_options[@]}"} -o /dev/null -w '%{http_code}' "$horizon/accounts/$1"
}
create_account() {
    curl -fsS --max-time 60 ${rpc_options[@]+"${rpc_options[@]}"} "$(jq -er .friendbotUrl <<<"$network")?addr=$1" >/dev/null ||
        fail "Friendbot could not fund $1"
}

if [[ ${1:-} == --fund ]]; then
    user=${2:?Give the account to fund}
    [[ -f $state ]] || fail "No deployment to fund from"
    [[ $(jq -r .issuers.collateral "$state") == "$issuer" ]] || fail "Another key made this deployment"
    [[ $user != "$issuer" ]] || fail "The deployer issues the assets and cannot hold them"
    case "$(account_status "$user")" in
        200) ;;
        404) create_account "$user"; echo "✓ created $user" ;;
        *) fail "Account lookup failed" ;;
    esac
    account=$(curl -fsS --max-time 15 ${rpc_options[@]+"${rpc_options[@]}"} "$horizon/accounts/$user")
    missing=""
    for code in USDC USDM1 WTGXX; do
        jq -e --arg code "$code" --arg issuer "$issuer" \
            'any(.balances[]; .asset_code == $code and .asset_issuer == $issuer)' <<<"$account" >/dev/null ||
            missing="$missing $code"
    done
    [[ -z $missing ]] || fail "The wallet must first add these assets, issued by $issuer:$missing"
    for code in USDC USDM1 WTGXX; do
        STELLAR_ACCOUNT=$issuer_key stellar tx new payment --quiet --destination "$user" \
            --asset "$code:$issuer" --amount 100000000000 >/dev/null
        echo "✓ sent 10000 $code"
    done
    # 만료 없는 담보 승인. 차입에만 필요함.
    STELLAR_ACCOUNT=$issuer_key stellar contract invoke --quiet --send=yes \
        --id "$(jq -er .contracts.permission_adapter "$state")" -- set_approval --participant "$user" \
        --asset "$(jq -er .contracts.collateral "$state")" --valid_until 18446744073709551615 >/dev/null
    echo "✓ approved to borrow against WTGXX"
    exit 0
fi

configure_code_admin
build_hashes
# 계약이 바뀌면 새 주소에 배포함. 자산은 발행자에만 묶이므로 재배포해도 잔액이 유지됨.
build_id="$hashes:$code_admin"
if [[ $assets_kind == wisdomtree ]]; then
    # 같은 키로 만든 모의 배포와 주소가 겹치지 않게 함.
    build_id="$build_id:$cash_issuer:$collateral_issuer:$usdm1_issuer"
fi
build=$(digest "$build_id")
salt_prefix="repo-testnet-v1:$build"
journal="$dir/steps-${build:0:12}.json"
predict_contracts
book=$(jq -cn --arg networkId "$(digest "$STELLAR_NETWORK_PASSPHRASE")" --arg cash "$cash_issuer" --arg usdm1 "$usdm1_issuer" \
    --arg collateral "$collateral_issuer" --argjson contracts "$contracts" --argjson hashes "$hashes" \
    '{version:2,network:"testnet",$networkId,ready:true,issuers:{$cash,$usdm1,$collateral},$contracts,$hashes}')

case "$(account_status "$issuer")" in
    200) ;;
    404)
        # 새 키이거나 Testnet이 초기화됨. 이전 원장의 기록은 쓸 수 없음.
        rm -f "$dir"/steps-*.json "$state"
        create_account "$issuer"
        echo "✓ issuer" ;;
    *) fail "Issuer lookup failed" ;;
esac
if [[ -f $state ]] && jq -e --argjson book "$book" '. == $book' "$state" >/dev/null; then
    echo "Reusing Stellar Testnet deployment $state"
    exit 0
fi
[[ -f $journal ]] || echo '{}' > "$journal"

for step in collateral cash usdm1; do
    # 이미 원장에 있는 자산 계약을 그대로 사용함.
    if stellar contract invoke --quiet --send=no --source-account "$issuer" --id "$(contract_id "$step")" \
        -- decimals >/dev/null 2>&1; then
        record "asset-$step" true
    fi
done
deploy_assets
deploy_protocol
approve_factory
jq . <<<"$book" > "$state.tmp"
mv "$state.tmp" "$state"
echo "Stellar Testnet ready $state"
