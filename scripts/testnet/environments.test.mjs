import assert from 'node:assert/strict';
import test from 'node:test';
import * as S from '@stellar/stellar-sdk';
import {Engine} from '../console/engine.mjs';
import {bindBook,checkOpening} from './bind.mjs';
import {checkIsolation,loadBook,integrationFile,validateBook,prices} from './environments.mjs';

const book=await loadBook(integrationFile);
const c=book.contracts;

test('통합 주소록의 Testnet 식별자와 발행자별 SAC를 검증함',()=>{
  validateBook(book);
  assert.throws(()=>validateBook({...book,network:'mainnet'}));
  assert.throws(()=>validateBook({...book,networkId:'other'}));
  assert.throws(()=>validateBook({...book,contracts:{...c,cash:c.usdm1,usdm1:c.cash}}));
  assert.throws(()=>validateBook({...book,contracts:{...c,repo_router:c.market_factory}}));
});
test('공유 앱과 발행자 또는 컨트랙트 주소가 겹치면 차단함',()=>{
  const other={issuers:{cash:'separate'},contracts:{repo_router:'other'}};
  checkIsolation(other,book);
  assert.throws(()=>checkIsolation({...other,contracts:{market_factory:c.market_factory}},book));
  assert.throws(()=>checkIsolation({...other,issuers:book.issuers},book));
});
test('통합 실행기는 다른 배포자나 이전 배포 상태를 거절함',()=>{
  const engine=new Engine();
  const keys={issuer:S.Keypair.fromPublicKey(book.issuers.cash),borrower:S.Keypair.random(),lender:S.Keypair.random()};
  assert.throws(()=>bindBook(engine,book,{...keys,issuer:keys.lender}));
  bindBook(engine,book,keys);
  assert.equal(engine.state.contracts.repo_router,c.repo_router);
  assert.equal(engine.state.contracts.market_factory,c.market_factory);
  engine.state.contracts={...c,market_factory:'previous'};
  assert.throws(()=>bindBook(engine,book,keys));
});
test('가격 실패 또는 자격 미달이면 거래를 제출하기 전에 거절함',async()=>{
  const e=new Engine();
  const results={base_ratio:[10000000n,10000000n],is_lender_eligible:true,
    is_eligible:true,openings_paused:false,nav_policy:{floor:9500000n},is_above_floor:true};
  e.read=async(id,method)=>results[method];
  await checkOpening(e,book);
  for(const field of ['is_eligible','is_lender_eligible','is_above_floor','openings_paused']){
    results[field]=!results[field];
    await assert.rejects(checkOpening(e,book));
    results[field]=!results[field];
  }
  results.base_ratio=[8300000n,10000000n];
  await assert.rejects(checkOpening(e,book));
  results.base_ratio=undefined;
  await assert.rejects(prices(e,book));
});
