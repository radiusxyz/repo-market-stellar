// 공유 앱은 Sandbox의 원본을 읽음. 검증 명령은 별도 주소록만 사용함.
import assert from 'node:assert/strict';
import {readFile} from 'node:fs/promises';
import * as S from '@stellar/stellar-sdk';
import {ROOT} from '../console/engine.mjs';

const assets = {cash:'USDC', usdm1:'USDM1', collateral:'WTGXX'};
export const integrationFile = ROOT+'config/testnet-integration.json';
const sharedFile = ROOT+'../repo-market-sandbox/deployments/stellar-testnet.json';
export const loadBook = async file => JSON.parse(await readFile(file, 'utf8'));

export function validateBook(book) {
  assert.equal(book.version, 2);
  assert.equal(book.network, 'testnet');
  assert.equal(book.networkId, S.hash(Buffer.from(S.Networks.TESTNET)).toString('hex'));
  assert.equal(book.ready, true);
  const ids = Object.values(book.contracts);
  assert.equal(new Set(ids).size, ids.length);
  for (const field of ['market_factory','repo_router','market_registry','collateral_vault_factory',
                       'protocol_config','participant_registry','permission_adapter','nav_oracle','local_nav','fixed_price_adapter']) {
    assert.ok(S.StrKey.isValidContract(book.contracts[field]), field);
  }
  for (const [k,code] of Object.entries(assets)) {
    assert.equal(book.contracts[k],new S.Asset(code,book.issuers[k]).contractId(S.Networks.TESTNET),code);
  }
  for (const [name,id] of Object.entries(book.contracts)) {
    assert.ok(S.StrKey.isValidContract(id),name);
    if (!Object.hasOwn(assets,name)) assert.match(book.hashes[name],/^[0-9a-f]{64}$/);
  }
  return book;
}

export function checkIsolation(shared, integration) {
  const used = new Set([...Object.values(shared.issuers),...Object.values(shared.contracts)]);
  for (const id of [...Object.values(integration.issuers),...Object.values(integration.contracts)]) {
    assert(!used.has(id),'공유 앱과 검증 주소가 겹침 '+id);
  }
}

export async function environments() {
  const shared=validateBook(await loadBook(process.env.RADIUS_SHARED_BOOK || sharedFile));
  const integration=validateBook(await loadBook(integrationFile));
  checkIsolation(shared,integration);
  return {shared,integration};
}

export async function checkLedger(engine, book) {
  const c=book.contracts;
  const network=await engine.rpc.getNetwork();
  assert.equal(network.passphrase,S.Networks.TESTNET);
  const names=Object.keys(c);
  const keys=names.map(k=>new S.Contract(c[k]).getFootprint());
  const {entries,latestLedger}=await engine.rpc.getLedgerEntries(...keys);
  const rows=new Map(entries.map(r=>[r.key.toXDR('base64'),r.val.contractData().val().instance().executable()]));
  for (const [i,name] of names.entries()) {
    const code=rows.get(keys[i].toXDR('base64'));
    assert.ok(code,'원장에 없는 컨트랙트 '+name);
    if (Object.hasOwn(assets,name)) assert.equal(code.switch().name,'contractExecutableStellarAsset');
    else assert.equal(code.wasmHash().toString('hex'),book.hashes[name],name);
  }
  const [router,factory,profile,nav]=await Promise.all([
    engine.read(c.repo_router,'router_links'),engine.read(c.market_factory,'market_links'),
    engine.read(c.protocol_config,'collateral_profile',{asset:c.collateral}),
    engine.read(c.protocol_config,'nav_policy',{asset:c.collateral})
  ]);
  assert.equal(router.market_factory,c.market_factory);
  assert.equal(factory.router,c.repo_router);
  assert.equal(factory.market_registry,c.market_registry);
  for(const links of [factory,router]){
    assert.equal(links.vault_factory,c.collateral_vault_factory);
    assert.equal(links.participants,c.participant_registry);
  }
  assert.equal(profile.collateral_vault_factory,c.collateral_vault_factory);
  assert.equal(profile.participants,c.participant_registry);
  assert.equal(nav.adapter,c.nav_oracle);
  return {ledger:latestLedger,count:rows.size,router:c.repo_router,factory:c.market_factory,profile};
}

export async function checkIntegration(engine,book) {
  const c=book.contracts;
  const result=await checkLedger(engine,book);
  assert.ok(c.integration_price && c.price_adapter);
  assert.equal(result.profile.price_adapter,c.price_adapter);
  const [config,source,code,permissions]=await Promise.all([
    engine.read(c.price_adapter,'config'),engine.read(c.nav_oracle,'active_source'),
    engine.read(c.market_factory,'active_code'),engine.read(c.participant_registry,'permission_adapter')
  ]);
  assert.equal(permissions,c.permission_adapter);
  assert.equal(config.factory,c.market_factory);
  assert.equal(config.mode.tag,'Oracle');
  assert.equal(config.mode.values[0].max_age,86400n);
  assert.equal(config.mode.values[0].feed,c.integration_price);
  assert.equal(source,c.local_nav);
  assert.equal(code.market_hash.toString('hex'),book.hashes.repo_market);
  assert.equal(code.vault_hash.toString('hex'),book.hashes.lending_vault);
  return result;
}

export async function prices(engine,book) {
  const c=book.contracts;
  const results={};
  for (const name of ['cash','usdm1']) {
    const pair=await engine.read(c.price_adapter,'base_ratio',{asset:c.collateral,cash:c[name]});
    assert.ok(Array.isArray(pair) && pair.length===2 && pair.every(n=>n>0n),
      assets[name]+' 환산 실패 · 모의 피드의 가격 및 갱신 시각 확인 필요');
    results[assets[name]]=pair;
  }
  return results;
}
