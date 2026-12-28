# build_protocol.sh와 deploy_steps.sh가 함께 쓰는 Stellar CLI 버전 검사. 직접 실행하지 않고 source로 불러옴.
# CLI가 자기 버전을 WASM 메타데이터(cliver)에 기록하므로 버전이 다르면 같은 소스에서도 모든 WASM 해시가 달라짐.
# 버전을 올릴 때는 .github/workflows/rust.yml과 README.md의 버전도 함께 바꿈.
required_stellar_cli=30.0.1

require_stellar_cli() {
    local found
    # CLI가 없으면 빈 값으로 두고 아래에서 같은 안내를 출력함.
    found=$(stellar --version 2>/dev/null | awk 'NR == 1 { print $2 }') || true
    if [[ $found != "$required_stellar_cli" ]]; then
        echo "Stellar CLI $required_stellar_cli required, found ${found:-none}." >&2
        exit 1
    fi
}
