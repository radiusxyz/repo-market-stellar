//! #86 · 테스트 호스트의 fn_call 기록을 읽어 피드를 수정하지 않고 호출별 비용과 횟수를 대조함
use super::*;
use soroban_sdk::xdr::{ContractEventBody, ContractId, ScAddress, ScVal};

fn measure<T>(f: &F, feed: &Address, depth: u32, action: &str, call: impl FnOnce() -> T) -> T {
    let e = &f.e;
    let ScAddress::Contract(ContractId(hash)) = ScAddress::from(feed) else {
        panic!("expected feed contract")
    };
    let result = call();
    check_repledge_cost(e, depth, action);
    // 별도 NAV 정책 검사는 담보만 조회함. base_ratio 한 번마다 두 자산을 각각 한 번씩 읽어야 함
    let mut counts = [0u32; 4];
    let mut conversions = 0;
    for entry in &e.host().get_diagnostic_events().unwrap().0 {
        let ContractEventBody::V0(v) = &entry.event.body;
        let [ScVal::Symbol(tag), ScVal::Bytes(target), ScVal::Symbol(name)] = v.topics.as_slice()
        else {
            continue;
        };
        if tag.0.as_slice() != b"fn_call" {
            continue;
        }
        if name.0.as_slice() == b"base_ratio" {
            conversions += 1;
        }
        if target.0.as_slice() != hash.0 {
            continue;
        }
        match name.0.as_slice() {
            b"base" => counts[2] += 1,
            b"decimals" => counts[3] += 1,
            b"lastprice" => {
                let ScVal::Vec(Some(args)) = &v.data else {
                    panic!("{:?}", v.data)
                };
                match args.as_slice() {
                    [_, ScVal::Address(a)] if *a == ScAddress::from(&f.coll) => counts[0] += 1,
                    [_, ScVal::Symbol(s)] if s.0.as_slice() == b"USDC" => counts[1] += 1,
                    _ => panic!("{:?}", v.data),
                }
            }
            _ => panic!("unexpected feed call"),
        }
    }
    std::println!("{action} depth={depth} WTGXX/USDC/base/decimals={counts:?}");
    let (pairs, nav) = match action {
        "open" => (depth, 1),
        // 같은 마켓에 두 번 차입해도 최종 환산은 한 세트이며 각 차입에는 별도 NAV 검사가 있음
        "batch" => (depth, 2),
        _ => (1, 0),
    };
    assert_eq!(conversions, pairs);
    let reads = 2 * pairs + nav;
    assert_eq!(counts, [pairs + nav, pairs, reads, reads]);
    result
}

#[test]
fn shared_feed_calls_and_resources_by_depth() {
    let f = F::managed_nav();
    let e = &f.e;
    let (mut id, mut lv, feed, _) = funded_market(&f, "USDC", 10_000);
    let mut markets = std::vec::Vec::new();
    let router = RepoRouterClient::new(e, &f.router);
    let fourth = Address::generate(e);
    let issuer = token::StellarAssetClient::new(e, &f.cash);
    issuer.set_authorized(&fourth, &true);
    issuer.mint(&fourth, &20_000);
    let mut terms = f.market_at(&id).config().params;
    terms.borrow_window = 0;
    terms.grace_period = 0;
    for (depth, holder, lender, ltv, draw) in [
        (1, &f.a, &f.b, 9200, 8000),
        (2, &f.b, &f.third, 8500, 7000),
        (3, &f.third, &fourth, 7800, 6000),
    ] {
        let mut amount = 10_000;
        if depth > 1 {
            terms.collateral_market = Some(id);
            terms.collateral = lv;
            terms.lender = lender.clone();
            terms.borrow_ltv = ltv;
            (id, lv) = f.create(&terms);
            LendingClient::new(e, &lv).deposit(&10_000, lender, lender, lender);
            f.share_vault(holder, &terms.collateral);
            amount *= SHARE_SCALE;
        }
        let m = f.market_at(&id);
        measure(&f, &feed, depth, "open", || {
            router.open(holder, &id, &amount, &amount, &draw, &terms.maturity)
        });
        let health = measure(&f, &feed, depth, "health", || m.position_health(holder));
        assert!(health.below_borrow_limit);
        let req = LiquidationRequest {
            holder: holder.clone(),
            liquidator: lender.clone(),
            // 네 번째 계정은 현금만 승인되어 C의 지분 수령은 승인된 계정으로 분리함
            recipient: if depth == 3 {
                f.a.clone()
            } else {
                lender.clone()
            },
            max_cash: 100_000,
            max_shares: 0,
            min_seized: 0,
        };
        let preview = measure(&f, &feed, depth, "precheck", || {
            router.liquidation_precheck(&id, &req)
        });
        assert!(matches!(
            preview,
            LiquidationPreview::Blocked(LiquidationBlocker::NotLiquidatable, _)
        ));
        markets.push((depth, id.clone(), req));
    }
    // 동작 두 개를 한 번에 처리할 때 같은 마켓의 마지막 상태만 검사하는지 확인함
    let draw = radius_repo_router::BatchAction::Open(id.clone(), 1, terms.maturity);
    let actions = soroban_sdk::vec![e, draw.clone(), draw];
    measure(&f, &feed, 3, "batch", || router.batch(&f.third, &actions));
    let prices = IntegrationPriceClient::new(e, &feed);
    let usdc = soroban_sdk::symbol_short!("USDC");
    prices.set_price(&8_300_000);
    // 기초 담보 손실이 상위 지분 가치에 전파되도록 하위 채무가 남은 C → B → A 순으로 실행함
    token::StellarAssetClient::new(e, &f.coll).clawback(&f.cv, &9_500);
    for (depth, market, req) in markets.iter().rev() {
        let quote = ready_quote(measure(&f, &feed, *depth, "ready", || {
            router.liquidation_precheck(market, req)
        }));
        assert_eq!(quote.trigger, Trigger::Margin);
        // Ready를 얻은 뒤 현금 가격이 범위를 벗어나면 이전 견적으로 실행할 수 없음
        prices.set_cash_price(&usdc, &9_799_999);
        assert_eq!(
            router.liquidation_precheck(market, req),
            LiquidationPreview::Rejected(LiquidationBlocker::CheckFailed)
        );
        assert!(router.try_liquidate(market, req).is_err());
        prices.set_cash_price(&usdc, &10_000_000);
        let settled = measure(&f, &feed, *depth, "liquidate", || {
            router.liquidate(market, req)
        });
        assert_eq!(settled, quote);
        assert!(f.market_at(market).position(&req.holder).is_none());
    }
}
