// 통합 검증은 이 주소록에만 연결함. 재실행 시 기존 키와 배포를 덮어쓰지 않음
import assert from 'node:assert/strict';
import {readFile} from 'node:fs/promises';
import {join} from 'node:path';
import * as S from '@stellar/stellar-sdk';
import {Engine} from '../console/engine.mjs';
import {checkIntegration,environments,prices} from './environments.mjs';

export function bindBook(engine,book,keys) {
  assert.equal(engine.state.network,'testnet');
  assert.equal(keys.issuer.publicKey(),book.issuers.collateral,'통합 검증 배포자 키 필요');
  const accounts=Object.fromEntries(Object.entries(keys).map(([name,key])=>[name,key.publicKey()]));
  assert.equal(new Set(Object.values(accounts)).size,3,'서로 다른 발행자·대여자·차입자 계정 필요');
  if (Object.keys(engine.state.contracts).length || engine.state.markets.length || engine.state.transactions.length) {
    assert.deepEqual(engine.state.contracts,book.contracts,'기존 실행과 다른 배포');
    assert.deepEqual(engine.state.accounts,accounts,'기존 실행과 다른 지갑');
    assert.deepEqual(engine.state.hashes,book.hashes,'기존 실행과 다른 WASM');
  }
  engine.keys=keys;
  Object.assign(engine.state,{contracts:book.contracts,hashes:book.hashes,accounts,ready:true});
}

export async function connectIntegration(engine) {
  const {integration}=await environments();
  const dir=process.env.RADIUS_INTEGRATION_KEYS_DIR;
  assert.ok(dir,'RADIUS_INTEGRATION_KEYS_DIR에 통합 검증 전용 키 디렉터리 지정 필요');
  const keys={};
  for (const name of ['issuer','borrower','lender']) {
    keys[name]=S.Keypair.fromSecret((await readFile(join(dir,name),'utf8')).trim());
  }
  await checkIntegration(new Engine(),integration);
  bindBook(engine,integration,keys);
  return integration;
}

// 만기·동결 시나리오의 신규 마켓 생성 전에만 검사함. 상환·인출은 별도 경로로 처리함
export async function checkOpening(engine,book) {
  const {lender,borrower}=engine.state.accounts;
  const c=book.contracts;
  const pair=await prices(engine,book);
  assert.equal(pair.USDC[0],pair.USDC[1],'만기 시나리오는 모의 WTGXX 가격 1 USD 필요');
  assert.equal(await engine.read(c.participant_registry,'is_lender_eligible',{lender,cash:c.cash}),true,'대여자 USDC 승인 필요');
  assert.equal(await engine.read(c.participant_registry,'is_eligible',{who:borrower,asset:c.collateral}),true,'차입자 WTGXX 승인 및 모의 KYC 확인 필요');
  assert.equal(await engine.read(c.participant_registry,'openings_paused'),false,'신규 개설 중지됨');
  const nav=await engine.read(c.protocol_config,'nav_policy',{asset:c.collateral});
  assert.equal(await engine.read(c.nav_oracle,'is_above_floor',{floor:nav.floor}),true,'NAV 하한 미달');
}
