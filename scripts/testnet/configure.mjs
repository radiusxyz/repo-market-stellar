// 기존 검증 배포에서 신규 마켓의 담보 환산만 변경함. 공유 주소록과 기존 마켓은 수정하지 않음.
import assert from 'node:assert/strict';
import {mkdir,readFile} from 'node:fs/promises';
import * as S from '@stellar/stellar-sdk';
import {Engine,ROOT,predictAddress} from '../console/engine.mjs';
import {environments,checkLedger,checkIntegration} from './environments.mjs';

const {integration:book}=await environments();
const c=book.contracts;
const issuer=book.issuers.collateral;
const directory=ROOT+'out/testnet-integration/setup';
const engine=new Engine({directory});
const read=engine.read.bind(engine);
const base={...book,contracts:{...c}};
delete base.contracts.integration_price;
delete base.contracts.price_adapter;
const {profile}=await checkLedger(engine,base);
if (profile.price_adapter===c.price_adapter) {
  await checkIntegration(engine,book);
  console.log('이미 연결된 통합 검증 배포를 사용함');
  process.exit(0);
}
assert.equal(profile.price_adapter,c.fixed_price_adapter);
assert.equal(await read(c.collateral,'admin'),issuer);
const key=S.Keypair.fromSecret(process.env.STELLAR_INTEGRATION_KEY);
assert.equal(key.publicKey(),issuer);
await mkdir(directory,{recursive:true,mode:0o700});
engine.keys.issuer=key;
engine.state.accounts.issuer=issuer;
const symbol=code=>({tag:'Other',values:[code]});
const config={factory:c.market_factory,mode:{tag:'Oracle',values:[{
  backend:{tag:'Sep40',values:[]},network_id:S.hash(Buffer.from(S.Networks.TESTNET)),
  feed:c.integration_price,base:symbol('USD'),decimals:7,max_age:86400n,
  bindings:[{asset:c.collateral,feed_asset:{tag:'Stellar',values:[c.collateral]}},
    {asset:c.cash,feed_asset:symbol('USDC')},{asset:c.usdm1,feed_asset:symbol('USDM1')}]
}]}};
async function install(name,file,args) {
  const wasm=await readFile(ROOT+'artifacts/'+file);
  const wasmHash=S.hash(wasm);
  assert.equal(wasmHash.toString('hex'),book.hashes[name]);
  const salt=S.hash(Buffer.from('radius-integration:'+c.market_factory+':'+name+':'+book.hashes[name]));
  assert.equal(predictAddress(issuer,salt),c[name]);
  const found=await engine.rpc.getLedgerEntries(new S.Contract(c[name]).getFootprint());
  if(found.entries.length) return;
  const spec=await S.contract.Spec.fromWasm(wasm);
  const constructorArgs=spec.funcArgsToScVals('__constructor',args);
  await engine.transact('upload '+name,'issuer',[S.Operation.uploadContractWasm({wasm})]);
  await engine.transact('deploy '+name,'issuer',[S.Operation.createCustomContract({
    address:new S.Address(issuer),salt,wasmHash,constructorArgs
  })]);
  console.log(name,c[name],engine.state.transactions[0].hash);
}
await install('integration_price','integration_price.wasm',{admin:issuer,collateral:c.collateral});
await install('price_adapter','radius_price_adapter.wasm',{config});
const {profile:current}=await checkLedger(engine,book);
assert.deepEqual(current,profile);
assert.equal((await read(c.price_adapter,'config')).factory,c.market_factory);
for(const cash of [c.cash,c.usdm1]){
  assert.deepEqual(await read(c.price_adapter,'base_ratio',{asset:c.collateral,cash}),[10000000n,10000000n]);
}
await engine.invoke(c.protocol_config,'set_collateral',{asset:c.collateral,profile:{...profile,price_adapter:c.price_adapter}},'issuer');
console.log('set_collateral',engine.state.transactions[0].hash);
await checkIntegration(engine,book);
