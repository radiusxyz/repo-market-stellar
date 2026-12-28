// 통합 검증용 신규 마켓에만 공통 피드를 연결함. 기존 마켓의 NavOracle은 유지함
import assert from 'node:assert/strict';
import {readFile} from 'node:fs/promises';
import * as S from '@stellar/stellar-sdk';
import {Engine,ROOT,predictAddress} from '../console/engine.mjs';
import {environments,checkLedger,checkIntegration,checkFeed,feedConfig,prices} from './environments.mjs';

const {integration:book}=await environments();
const c=book.contracts;
const issuer=book.issuers.collateral;
const directory=ROOT+'out/testnet-integration/shared-feed';
const engine=new Engine({directory});
const read=engine.read.bind(engine);
const policy=await read(c.protocol_config,'nav_policy',{asset:c.collateral});
if(policy.adapter===c.nav_oracle) {
  await checkIntegration(engine,book);
  console.log('이미 연결된 통합 검증 배포를 사용함');
  process.exit(0);
}
assert.equal(policy.adapter,c.legacy_nav_oracle);
assert.equal(policy.floor,9500000n);
const base={...book,contracts:{...c}};
for(const name of ['integration_price','price_adapter','price_feed_adapter','nav_oracle'])delete base.contracts[name];
const {profile}=await checkLedger(engine,base,c.legacy_nav_oracle);
assert.ok([c.fixed_price_adapter,c.price_adapter].includes(profile.price_adapter));
assert.equal(await read(c.collateral,'admin'),issuer);
assert.equal(await read(c.legacy_nav_oracle,'owner'),issuer);
assert.equal(await read(c.legacy_nav_oracle,'active_source'),c.local_nav);
const delay=await read(c.legacy_nav_oracle,'source_delay');
assert.ok(process.env.STELLAR_INTEGRATION_KEY || process.env.RADIUS_INTEGRATION_KEYS_DIR,
  '통합 검증 전용 배포자 키 또는 키 디렉터리 필요');
const seed=process.env.STELLAR_INTEGRATION_KEY ||
  (await readFile(process.env.RADIUS_INTEGRATION_KEYS_DIR+'/issuer','utf8')).trim();
const key=S.Keypair.fromSecret(seed);
assert.equal(key.publicKey(),issuer);
await engine.load();
engine.keys.issuer=key;
engine.state.accounts.issuer=issuer;
const symbol=code=>({tag:'Other',values:[code]});
const {network_id,feed,feed_asset,decimals,max_age}=feedConfig(c);
const config={factory:c.market_factory,mode:{tag:'Oracle',values:[{
  backend:{tag:'Sep40',values:[]},network_id,feed,base:symbol('USD'),decimals,max_age,
  bindings:[{asset:c.collateral,feed_asset},
    {asset:c.cash,feed_asset:symbol('USDC')},{asset:c.usdm1,feed_asset:symbol('USDM1')}]
}]}};
async function install(name,file,args) {
  const found=await engine.rpc.getLedgerEntries(new S.Contract(c[name]).getFootprint());
  if(found.entries.length) {
    const code=found.entries[0].val.contractData().val().instance().executable();
    assert.equal(code.wasmHash().toString('hex'),book.hashes[name],name);
    return;
  }
  const wasm=await readFile(ROOT+'artifacts/'+file);
  const wasmHash=S.hash(wasm);
  assert.equal(wasmHash.toString('hex'),book.hashes[name]);
  const salt=S.hash(Buffer.from('radius-integration:'+c.market_factory+':'+name+':'+book.hashes[name]));
  assert.equal(predictAddress(issuer,salt),c[name]);

  const spec=await S.contract.Spec.fromWasm(wasm);
  const constructorArgs=spec.funcArgsToScVals('__constructor',args);
  const code=await engine.rpc.getLedgerEntries(S.xdr.LedgerKey.contractCode(new S.xdr.LedgerKeyContractCode({hash:wasmHash})));
  if(!code.entries.length) await engine.transact('upload '+name,'issuer',[S.Operation.uploadContractWasm({wasm})]);
  await engine.transact('deploy '+name,'issuer',[S.Operation.createCustomContract({
    address:new S.Address(issuer),salt,wasmHash,constructorArgs
  })]);
  console.log(name,c[name],engine.state.transactions[0].hash);
}
await install('integration_price','integration_price.wasm',{admin:issuer,collateral:c.collateral});
await install('price_adapter','radius_price_adapter.wasm',{config});
await install('price_feed_adapter','radius_price_feed_adapter.wasm',{config:feedConfig(c)});
await install('nav_oracle','radius_nav_oracle.wasm',{
  owner:issuer,collateral:c.collateral,initial_source:c.price_feed_adapter,source_delay:delay
});
const current=await checkLedger(engine,book,c.legacy_nav_oracle);
assert.deepEqual(current.profile,profile);
assert.deepEqual(current.nav,policy);
assert.equal(await read(c.nav_oracle,'owner'),issuer);
assert.equal(await read(c.nav_oracle,'source_delay'),delay);
await checkFeed(engine,c);
await prices(engine,book);
assert.equal(await read(c.nav_oracle,'is_above_floor',{floor:policy.floor}),true);
if(profile.price_adapter!==c.price_adapter) {
  await engine.invoke(c.protocol_config,'set_collateral',{asset:c.collateral,profile:{...profile,price_adapter:c.price_adapter}},'issuer');
  console.log('set_collateral',engine.state.transactions[0].hash);
}
await engine.invoke(c.protocol_config,'set_nav_policy',{asset:c.collateral,policy:{...policy,adapter:c.nav_oracle}},'issuer');
console.log('set_nav_policy',engine.state.transactions[0].hash);
await checkIntegration(engine,book);
