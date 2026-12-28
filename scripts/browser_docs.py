#!/usr/bin/env python3
"""Offline inventory for the two standalone Radius Stellar presentations."""
import argparse
import hashlib
import json
import os
import re
import subprocess
import sys
import tempfile
import time
from html import escape
from pathlib import Path

from oracle_profiles import contract_id, PASSES

ROOT = Path(__file__).resolve().parents[1]
PAGE = Path("visualizations/radius-stellar-browser.html")
EVIDENCE = Path("out/protocol-verification/protocol-validation.json")
BOOK = Path("config/testnet-integration.json")
PACKAGES = ("contracts", "crates", "mocks", "tests/integration")
TEST = re.compile(r"#\s*\[test\](?:\s*#\[[^\]]*\])*\s*(?:pub\s+)?(?:async\s+)?fn\s+(\w+)")
CLIENT = re.compile(r"\b((?:token::)?\w*Client)\s*::\s*new\s*\(")
CONTRACT = re.compile(r"#\[(?:soroban_sdk::)?contract\]\s*(?:pub\s+)?struct\s+(\w+)")
# The same client name can denote a different trait in a local contract.
TARGET = {
    "FactoryClient": "MarketFactory", "VaultFactoryClient": "CollateralVaultFactory",
    "MarketClient": "RepoMarket", "CollateralClient": "CollateralVault",
    "RegistryClient": "ParticipantRegistry", "LendingClient": "LendingVault",
    "LowerVaultClient": "LendingVault", "RouterLinksClient": "RepoRouter",
    "NavClient": "NAV 가격원 (정책에 따라 결정)", "AdapterClient": "가격 어댑터 (마켓별 설정)",
    "token::Client": "SEP-41 토큰", "token::StellarAssetClient": "SAC",
    "FeedClient": "SEP-40 가격원", "OracleClient": "외부 가격원",
}
LOCAL_TARGET = {
    ("collateral_vault", "MarketRegistryClient"): "MarketFactory",
    ("lending_vault", "RegistryClient"): "MarketFactory",
}
LABELS = {"cash": "USDC SAC", "collateral": "WTGXX SAC", "usdm1": "USDM1 SAC",
          "legacy_nav_oracle": "기존 NavOracle"}


def files(directory, suffixes):
    for base, dirs, names in os.walk(directory):
        dirs[:] = sorted(d for d in dirs if d not in {"target", "test_snapshots", ".git"})
        for name in sorted(names):
            if name.endswith(suffixes):
                yield Path(base) / name


def verification_inputs(root):
    for name in ("Cargo.toml", "Cargo.lock", "rust-toolchain.toml", "scripts/build_protocol.sh",
                 "scripts/stellar_cli.sh", "scripts/browser_docs.py", "scripts/verify_protocol.py", "scripts/oracle_profiles.py"):
        yield root / name
    for directory in (*PACKAGES, "vendor/openzeppelin", "vendor/pyth"):
        yield from files(root / directory, (".rs", "Cargo.toml", "Cargo.lock"))
    yield from sorted((root / "config").glob("oracles-*.json"))
    yield from files(root / "scripts/tests", ".py")


def source_hashes(root):
    return {p.relative_to(root).as_posix(): hashlib.sha256(p.read_bytes()).hexdigest()
            for p in sorted(verification_inputs(root))}


def packages(root):
    """Cargo resolves inherited dependencies and renames, including standalone mocks."""
    found = {}
    def load(manifest):
        result = subprocess.run(["cargo", "metadata", "--no-deps", "--offline", "--locked",
                                 "--format-version", "1", "--manifest-path", str(manifest)],
                                cwd=root, check=True, stdout=subprocess.PIPE, text=True)
        for pkg in json.loads(result.stdout)["packages"]:
            found[Path(pkg["manifest_path"])] = pkg

    load(root / "Cargo.toml")
    for folder in PACKAGES:
        pattern = "Cargo.toml" if folder == "tests/integration" else "*/Cargo.toml"
        for manifest in sorted((root / folder).glob(pattern)):
            if manifest not in found:
                load(manifest)
            pkg = found[manifest]
            deps = sorted({d["name"] + (" " + d["req"] if d["req"] != "*" else "")
                           for d in pkg["dependencies"] if d["kind"] is None})
            yield manifest.parent.relative_to(root).as_posix(), deps


def rust_code(text):
    # Preserve line numbers for links. Ignore comments and literal examples.
    return re.sub(r'//[^\n]*|/\*.*?\*/|r(\#+)".*?"\1|"(?:\\.|[^"\\])*"',
                  lambda m: "\n" * m[0].count("\n"), text, flags=re.S)


def inventory(root):
    rows, tests = [], []
    for directory, deps in packages(root):
        calls = {}
        name = directory.split("/")[-1]
        for path in files(root / directory / "src", ".rs"):
            rel = path.relative_to(root).as_posix()
            if directory == "tests/integration":
                src = rust_code(path.read_text())
                for match in TEST.finditer(src):
                    tests.append([rel, src.count("\n", 0, match.start()) + 1, match[1]])
                continue
            if not directory.startswith(("contracts/", "mocks/")) or any(
                part in {"test", "tests", "test.rs", "tests.rs"} or part.endswith(("_test.rs", "_tests.rs"))
                for part in path.relative_to(root / directory / "src").parts
            ):
                continue
            src = rust_code(path.read_text())
            src = re.sub(r"#\[cfg\(test\)\]\s*mod\s+\w+\s*\{.*?^\}", "", src, flags=re.M | re.S)
            definition = CONTRACT.search(src)
            if definition:
                name = definition[1]
            if directory.startswith("mocks/"):
                continue
            for m in CLIENT.finditer(src):
                target = LOCAL_TARGET.get((directory.split("/")[-1], m[1]), TARGET.get(m[1], m[1][:-6] or m[1]))
                calls.setdefault(m[1], [target, rel, src.count("\n", 0, m.start()) + 1])
        rows.append(dict(path=directory, name=name, deps=deps, calls=calls))
    return rows, tests


def address_book(path):
    book = json.loads(path.read_text())
    if (book["network"] != "testnet" or book["networkId"] != hashlib.sha256(PASSES["testnet"].encode()).hexdigest()
            or book["version"] != 2 or book["ready"] is not True):
        raise ValueError(f"잘못된 Testnet 주소록: {path.name}")
    ids = book["contracts"]
    if not isinstance(ids, dict) or not {"market_factory", "repo_router", "market_registry"} <= ids.keys():
        raise ValueError(f"필수 주소 누락: {path.name}")
    for key, value in ids.items():
        if not re.fullmatch("[a-z][a-z0-9_]*", key) or not isinstance(value, str) or not contract_id(value):
            raise ValueError(f"컨트랙트 주소 형식 오류: {path.name}")
    if len(set(ids.values())) != len(ids):
        raise ValueError(f"중복 주소: {path.name}")
    return dict(sorted(ids.items()))


def test_summary(root):
    if not (root / EVIDENCE).exists():
        return None
    data = json.loads((root / EVIDENCE).read_text())
    suites = [[s["name"], s["passed"], s["failed"]] for s in data["suites"]]
    if not suites or any(not isinstance(name, str) or type(p) != int or type(f) != int or min(p, f) < 0
                         for name, p, f in suites) or sum(p for _, p, _ in suites) != data["total_passed"]:
        raise ValueError("검증 결과의 집계가 올바르지 않음")
    return dict(suites=suites, skip_build=data.get("skip_build", False), verified=fingerprint(data.get("source_sha256", {})),
                passed=data["total_passed"], failed=sum(f for _, _, f in suites))


def fingerprint(hashes):
    return hashlib.sha256(json.dumps(hashes, sort_keys=True).encode()).hexdigest()


def replace(text, key, value):
    start, end = f"<!-- AUTO {key} -->", f"<!-- END {key} -->"
    if text.count(start) != 1 or text.count(end) != 1 or text.index(start) > text.index(end):
        raise ValueError(f"자동 생성 구간 확인 필요: {key}")
    return text.split(start)[0] + start + value + end + text.split(end)[1]


def book_slots(text, key, ids):
    def label(name):
        return LABELS.get(name, "".join(word.title() for word in name.split("_")))
    for field in ("repo_router", "market_factory"):
        addr = ids[field]
        text = replace(text, key+"-"+field, addr[:4]+"…"+addr[-4:])
    text = replace(text, key+"-count", str(len(ids)))
    if key == "shared":
        addr = ids["repo_router"]
        text = replace(text, "shared-example", addr[:4]+"…"+addr[-4:])
        text = replace(text, "registry", ids["market_registry"])
    lines = [f'<dl class="tn-ids" aria-label="Testnet 컨트랙트 주소 {len(ids)}개">']
    lines.extend(f'  <div><dt>{escape(label(k))}</dt><dd>{v}</dd></div>' for k,v in ids.items())
    lines.append("</dl>")
    return replace(text, key+"-ids", "\n              ".join(lines))


def render(text, data, books, results):
    for key, ids in books.items():
        text = book_slots(text, key, ids)
    text = replace(text, "contracts", str(sum(r["path"].startswith("contracts/") for r in data["packages"])))
    text = replace(text, "tests", str(len(data["tests"])))
    text = replace(text, "svgs", str(data["diagrams"]))
    # Last successful evidence travels with the offline file when out/ is absent.
    if results is None:
        old = text.partition("<!-- AUTO inventory -->")[2].partition("<!-- END inventory -->")[0]
        results = json.loads(old.strip() or "{}").get("results")
    status = "저장된 검증 결과 없음"
    if results:
        match = results["verified"] == data["digest"]
        state = "검증한 소스와 일치" if match else "소스 변경 · 재검증 필요"
        if results.get("skip_build"):
            state += " · 기존 WASM 재사용"
        status = f'최근 로컬 검증 기록 · 통과 {results["passed"]}건 · 실패 {results["failed"]}건 · {state}'
    text = replace(text, "status", escape(status))
    encoded = json.dumps(dict(data, results=results), ensure_ascii=False, separators=(",", ":"))
    return replace(text, "inventory", encoded.replace("&", r"\u0026").replace("<", r"\u003c").replace(">", r"\u003e"))


def write(path, content):
    path.parent.mkdir(parents=True, exist_ok=True)
    with tempfile.NamedTemporaryFile(dir=path.parent, mode="w", delete=False) as stream:
        stream.write(content)
    tmp = Path(stream.name)
    tmp.chmod(path.stat().st_mode & 0o777 if path.exists() else 0o644)
    tmp.replace(path)


def shared_book(root):
    return Path(os.environ.get("RADIUS_SHARED_BOOK") or root.parent/"repo-market-sandbox/deployments/stellar-testnet.json")


def generate(root, check=False):
    rows, tests = inventory(root)
    digest = fingerprint(source_hashes(root))
    data = dict(packages=rows, tests=tests, digest=digest, diagrams=len(list((root/"docs/diagrams").glob("*.svg"))))
    results = test_summary(root)
    books = {"integration": address_book(root / BOOK)}
    shared = shared_book(root)
    if shared.is_file():
        books["shared"] = address_book(shared)
        if set(books["shared"].values()) & set(books["integration"].values()):
            raise ValueError("공유 앱과 통합 검증 계약 주소가 겹침")
    elif os.environ.get("RADIUS_SHARED_BOOK"):
        raise ValueError("RADIUS_SHARED_BOOK 파일을 찾을 수 없음")
    else:
        print("Sandbox 주소록이 없어 HTML에 저장된 공유 주소를 유지함")
    source = root / "docs" / PAGE
    names = {r["path"].split("/")[-1]: r["name"] for r in rows if r["path"].startswith("contracts/")}
    template = (root / "scripts/contract-overview.html").read_text().strip()
    overview = re.sub(r"{{([a-z_]+)}}", lambda m: escape(names[m[1]]), template)
    changes = {}
    for path in (source, root / "out" / PAGE):
        if not path.exists() and path != source:
            if check:
                continue
            text = source.read_text().replace('href="../protocol-implementation.ko.html',
                                              'href="../../docs/protocol-implementation.ko.html')
        else:
            text = path.read_text()
        link = "../protocol-implementation.ko.html" if path == source else "../../docs/protocol-implementation.ko.html"
        diagram = overview.replace("__OPEN_FLOW__", link + "#open-flow").replace(
            "__STORAGE_PROOF__", "../../docs/testnet-records/storage-testnet.ko.md")
        updated = replace(render(text, data, books, results), "overview", "\n" + diagram + "\n")
        if updated != text or not path.exists():
            changes[path] = updated
    for path, updated in changes.items():
        if not check:
            write(path, updated)
        print("갱신 필요" if check else "갱신 완료", path.relative_to(root))
    print(f"Cargo 패키지 {len(rows)}개 · 통합 테스트 정의 {len(tests)}건 · 통합 주소 {len(books['integration'])}개", flush=True)
    return not changes


def watch_inputs(root):
    paths = [*verification_inputs(root), root / BOOK, shared_book(root), root / EVIDENCE,
             root / "docs" / PAGE, root / "out" / PAGE, root / "scripts/contract-overview.html"]
    paths.extend((root / "docs/diagrams").glob("*.svg"))
    return {p: (p.stat().st_mtime_ns, p.stat().st_size) for p in paths if p.is_file()}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    mode = parser.add_mutually_exclusive_group()
    mode.add_argument("--check", action="store_true")
    mode.add_argument("--watch", action="store_true")
    args = parser.parse_args()
    previous = None
    while True:
        try:
            if not args.watch or watch_inputs(ROOT) != previous:
                clean = generate(ROOT, args.check)
                if not args.watch:
                    return int(args.check and not clean)
                previous = watch_inputs(ROOT)
        except (OSError, ValueError, KeyError, TypeError, AttributeError, subprocess.CalledProcessError) as exc:
            print(f"문서 갱신 실패 · {exc}", file=sys.stderr)
            if not args.watch:
                return 1
            previous = watch_inputs(ROOT)
        time.sleep(1)


if __name__ == "__main__":
    try:
        sys.exit(main())
    except KeyboardInterrupt:
        pass
