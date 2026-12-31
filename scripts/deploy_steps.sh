# DEPLOY_LOCAL.sh와 DEPLOY_TESTNET.sh가 함께 쓰는 배포 단계. 직접 실행하지 않고 source로 불러옴.
# 자산 발행자는 기본으로 배포자이며, 외부 자산을 쓸 때만 호출하는 쪽에서 *_issuer를 설정함.
# 호출하는 쪽에서 issuer, issuer_key, salt_prefix, journal과 STELLAR_RPC_URL, STELLAR_NETWORK_PASSPHRASE를 설정함.

# shellcheck source=scripts/stellar_cli.sh
source "${BASH_SOURCE[0]%/*}/stellar_cli.sh"

modules=(collateral_vault collateral_vault_factory lending_vault permission_adapter
         participant_registry price_adapter repo_router repo_market market_factory
         protocol_config market_registry nav_oracle price_feed_adapter integration_price)
order=(market_registry protocol_config permission_adapter participant_registry repo_router
       collateral_vault_factory integration_price price_feed_adapter price_adapter
       nav_oracle market_factory)
# NAV와 담보 환산에 공통으로 적용할 유효 시간(초). PriceFeedAdapter가 허용하는 최댓값인 72시간.
# 만료된 관측값은 WTGXX의 set_price 또는 현금 코드별 set_cash_price로 갱신함.
nav_max_age=259200

fail() {
    echo "$*" >&2
    exit 1
}

wasm_path() {
    if [[ $1 == integration_price ]]; then
        echo "artifacts/integration_price.wasm"
    else
        echo "artifacts/radius_$1.wasm"
    fi
}

rpc_options=()
# 거래 확인을 1초 간격으로 시도하는 횟수
confirm_attempts=30

check_tools() {
    for tool in stellar jq curl shasum; do
        command -v "$tool" >/dev/null || fail "Missing $tool"
    done
    # 배포 중 integration_price를 빌드하므로 프로토콜 빌드와 같은 CLI 버전을 요구함.
    require_stellar_cli
    local name
    for name in "${modules[@]}"; do
        if [[ $name != integration_price && ! -s $(wasm_path "$name") ]]; then
            fail "Missing $(wasm_path "$name"). Run make build in radius-stellar."
        fi
    done
    # 구형 WASM은 프로필의 추가 필드를 무시하거나 마켓 요청에서 LLTV를 요구할 수 있음
    stellar contract info interface --quiet --wasm "$(wasm_path protocol_config)" --output json |
        jq -e 'any(.[].udt_struct_v0; .name == "CollateralProfile" and
            any(.fields[]; .name == "liquidation_ltv" and .type == "u32"))' >/dev/null ||
        fail "Expected an LLTV in CollateralProfile. Run make build."
    stellar contract info interface --quiet --wasm "$(wasm_path market_factory)" --output json |
        jq -e 'any(.[].udt_struct_v0; .name == "MarketParams" and
            all(.fields[]; .name != "liquidation_ltv"))' >/dev/null ||
        fail "Expected MarketParams without an LLTV. Run make build."
}

rpc() {
    local params=${2:-'{}'}
    curl -fsS --max-time 15 ${rpc_options[@]+"${rpc_options[@]}"} -H 'Content-Type: application/json' \
        --data "$(jq -cn --arg method "$1" --argjson params "$params" \
            '{jsonrpc:"2.0",id:1,$method,$params}')" "$STELLAR_RPC_URL" |
        jq -e '.result // error("Stellar RPC error")'
}

sha256() { shasum -a 256 | cut -d' ' -f1; }
digest() { printf '%s' "$1" | sha256; }
configure_code_admin() {
    code_admin=${STELLAR_CODE_ADMIN-$issuer}
    [[ $code_admin =~ ^[GC][A-Z2-7]{55}$ ]] && stellar strkey decode "$code_admin" >/dev/null ||
        fail "STELLAR_CODE_ADMIN must be a Stellar G or C address"
}

salt() { digest "$salt_prefix:$1"; }

# 발행자와 salt로 정해지는 주소를 배포 전에 계산함. 기존 v2 주소록의 순서를 보존함.
predict_contracts() {
    local name id
    contracts='{}'
    for name in "${order[@]}"; do
        id=$(stellar contract id wasm --source-account "$issuer" --salt "$(salt "$name")")
        contracts=$(jq -c --arg name "$name" --arg id "$id" '.[$name]=$id' <<<"$contracts")
    done
    cash_issuer=${cash_issuer:-$issuer}
    collateral_issuer=${collateral_issuer:-$issuer}
    usdm1_issuer=${usdm1_issuer:-$issuer}
    cash=$(stellar contract id asset --asset "USDC:$cash_issuer")
    collateral=$(stellar contract id asset --asset "WTGXX:$collateral_issuer")
    usdm1=$(stellar contract id asset --asset "USDM1:$usdm1_issuer")
    contracts=$(jq -c --arg collateral "$collateral" --arg cash "$cash" --arg usdm1 "$usdm1" \
        '. + {$collateral,$cash,$usdm1}' <<<"$contracts")
}

build_hashes() {
    local name hash
    # 기존 빌드 디렉터리에서도 배포할 수 있도록 모의 가격 피드를 같은 캐시로 다시 빌드함
    CARGO_TARGET_DIR="$root/target/protocol" stellar contract build \
        --manifest-path mocks/integration_price/Cargo.toml --out-dir artifacts
    hashes='{}'
    for name in "${modules[@]}"; do
        hash=$(sha256 < "$(wasm_path "$name")")
        hashes=$(jq -c --arg name "$name" --arg hash "$hash" '.[$name]=$hash' <<<"$hashes")
    done
}

record() {
    jq --arg step "$1" --argjson value "$2" '.[$step]=$value' "$journal" > "$journal.tmp"
    mv "$journal.tmp" "$journal"
}

# 전송 직전에 서명한 XDR과 해시를 보관함. 재시작 시 같은 거래만 재전송함.
submit() {
    local step=$1 signer=$2 previous tx signed hash status
    shift 2
    previous=$(jq -c --arg step "$step" '.[$step]' "$journal")
    if [[ $previous == true ]]; then return; fi
    if [[ $previous == null ]]; then
        tx=$(STELLAR_ACCOUNT="$signer" stellar "$@")
        if [[ $1 == contract ]]; then
            tx=$(STELLAR_ACCOUNT="$signer" stellar tx simulate <<<"$tx")
        fi
        signed=$(STELLAR_SIGN_WITH_KEY="$signer" stellar tx sign --quiet <<<"$tx")
        hash=$(stellar tx hash <<<"$signed")
        record "$step" "$(jq -cn --arg hash "$hash" --arg signed "$signed" '{$hash,$signed}')"
    else
        # 이전 JS 배포기가 남긴 미확정 단계에는 해시만 있음.
        hash=$(jq -r 'if type=="string" then . else .hash end' <<<"$previous")
        signed=$(jq -r 'if type=="object" then .signed else "" end' <<<"$previous")
    fi
    local attempt
    for ((attempt = 1; attempt <= confirm_attempts; attempt++)); do
        status=$(rpc getTransaction "$(jq -cn --arg hash "$hash" '{$hash}')" | jq -r .status)
        case "$status" in
            SUCCESS) record "$step" true; echo "✓ $step"; return ;;
            FAILED) record "$step" null; fail "$step failed: $hash" ;;
            NOT_FOUND)
                if [[ $attempt == 1 && -n $signed ]]; then
                    stellar tx send --quiet <<<"$signed" >/dev/null || echo "Checking $step ($hash)" >&2
                fi ;;
            *) fail "$step: unexpected transaction status $status" ;;
        esac
        sleep 1
    done
    fail "$step pending: $hash"
}

contract_id() { jq -er --arg name "$1" '.[$name]' <<<"$contracts"; }
wasm_hash() { jq -er --arg name "$1" '.[$name]' <<<"$hashes"; }
deploy() {
    local name=$1
    shift
    submit "deploy-$name" "$issuer_key" contract deploy --build-only \
        --wasm "$(wasm_path "$name")" --optimize=false --salt "$(salt "$name")" -- "$@"
}

invoke() {
    local step=$1 name=$2
    shift 2
    submit "$step" "$issuer_key" contract invoke --build-only --id "$(contract_id "$name")" -- "$@"
}
deploy_assets() {
    submit asset-collateral "$issuer_key" contract asset deploy --build-only --asset "WTGXX:$collateral_issuer"
    submit asset-cash "$issuer_key" contract asset deploy --build-only --asset "USDC:$cash_issuer"
    submit asset-usdm1 "$issuer_key" contract asset deploy --build-only --asset "USDM1:$usdm1_issuer"
}

# 신규 배포는 ACT/365 Fixed로 시작함. 관리자는 자산별로 ACT/360을 선택할 수 있음
configure_lending_assets() {
    local policy='{"min_debt":"1000000","day_count_basis":365}'
    invoke policy-lending protocol_config set_lending_asset --asset "$cash" --policy "$policy"
    invoke policy-lending-usdm1 protocol_config set_lending_asset --asset "$usdm1" --policy "$policy"
}

# 계약을 배포하고 두 네트워크에 같은 정책을 설정함. 팩토리 승인은 호출하는 쪽에서 마지막에 실행함.
deploy_protocol() {
    local name factory vault participants router assets profile nav feed pricing depth limit
    for name in "${modules[@]}"; do
        submit "upload-$name" "$issuer_key" contract upload --build-only --optimize=false --wasm "$(wasm_path "$name")"
    done

    factory=$(contract_id market_factory)
    vault=$(contract_id collateral_vault_factory)
    participants=$(contract_id participant_registry)
    router=$(contract_id repo_router)
    assets=$(jq -cn --arg w "$collateral" --arg c "$cash" --arg u "$usdm1" '[$w,$c,$u]')
    deploy market_registry --admin_address "$issuer" --factory_delay 60
    deploy protocol_config --admin_address "$issuer" --max_depth 3
    deploy permission_adapter --updater "$issuer" --upgrade_admin "$code_admin"
    deploy participant_registry --admin "$issuer" --factory "$factory" --permission_adapter "$(contract_id permission_adapter)"
    deploy repo_router --factory "$factory" --registry "$participants" --vault_factory "$vault"
    deploy collateral_vault_factory --wasm_hash "$(wasm_hash collateral_vault)" --router "$router" --market_factory "$factory"
    # NAV와 담보 평가에 같은 SEP-40 피드, WTGXX 식별자, 네트워크와 만료 기준을 전달함.
    deploy integration_price --admin "$issuer" --collateral "$collateral"
    feed=$(jq -cn --arg collateral "$collateral" --arg feed "$(contract_id integration_price)" \
        --arg network_id "$(digest "$STELLAR_NETWORK_PASSPHRASE")" --argjson max_age "$nav_max_age" \
        '{$collateral,$feed,feed_asset:{Stellar:$collateral},$network_id,decimals:7,$max_age}')
    deploy price_feed_adapter --config "$feed"
    # WTGXX는 SAC 주소로 조회하고 두 현금 자산은 IntegrationPrice의 모의 USD 가격을 사용함.
    pricing=$(jq -cn --arg factory "$factory" --argjson nav "$feed" --arg cash "$cash" --arg usdm1 "$usdm1" '
        {factory:$factory, mode:{Oracle:(
            ($nav | {feed,network_id,decimals,max_age}) +
            {backend:"Sep40", base:{Other:"USD"}, bindings:[
                {asset:$nav.collateral, feed_asset:$nav.feed_asset, min_price:"8000000", max_price:"10200000"},
                {asset:$cash, feed_asset:{Other:"USDC"}, min_price:"9800000", max_price:"10200000"},
                {asset:$usdm1, feed_asset:{Other:"USDM1"}, min_price:"9800000", max_price:"10200000"}
            ]}
        )}}')
    deploy price_adapter --config "$pricing"
    deploy nav_oracle --owner "$code_admin" --collateral "$collateral" \
        --initial_source "$(contract_id price_feed_adapter)" --source_delay 60
    deploy market_factory --router "$router" --registry "$participants" --vault_factory "$vault" \
        --protocol_config "$(contract_id protocol_config)" --market_registry "$(contract_id market_registry)" \
        --market_hash "$(wasm_hash repo_market)" --vault_hash "$(wasm_hash lending_vault)" --base_assets "$assets" --code_admin "$code_admin"

    invoke policy-max-term protocol_config set_max_term --max_term 31536000
    invoke policy-max-apr protocol_config set_max_apr --max_apr 10000
    # 기초 마켓의 유예 기간 범위 10분~30일, 대여자 우선 기간 1일
    invoke policy-grace protocol_config set_grace_period_bounds --min 600 --max 2592000
    invoke policy-lender-priority protocol_config set_lender_priority_period --period 86400
    configure_lending_assets
    profile=$(jq -cn --arg collateral_vault_factory "$vault" --arg price_adapter "$(contract_id price_adapter)" \
        --arg participants "$participants" '{$collateral_vault_factory,$price_adapter,$participants,liquidation_ltv:9500,liquidation_discount_bps:200}')
    invoke policy-collateral protocol_config set_collateral --asset "$collateral" --profile "$profile"
    nav=$(jq -cn --arg adapter "$(contract_id nav_oracle)" '{$adapter,floor:"9500000",ceiling:"10200000"}')
    invoke policy-nav protocol_config set_nav_policy --asset "$collateral" --policy "$nav"
    depth=1
    for limit in 9200 8500 7800; do
        invoke "policy-ltv-$depth" protocol_config set_borrow_ltv --asset "$collateral" --depth "$depth" --ltv_bps "$limit"
        depth=$((depth+1))
    done
}

approve_factory() {
    invoke approve-factory market_registry bootstrap_factory --factory "$(contract_id market_factory)"
}
