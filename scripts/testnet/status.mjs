import assert from 'node:assert/strict';
import {Engine} from '../console/engine.mjs';
import {environments,checkLedger,checkIntegration,priceSnapshot} from './environments.mjs';

const {shared,integration}=await environments();
const engine=new Engine();
const app=await checkLedger(engine,shared);
assert.equal(app.profile.price_adapter,shared.contracts.fixed_price_adapter);
const tests=await checkIntegration(engine,integration);
const c=integration.contracts;
const {lender,borrower}=integration.sampleAccounts;
const [usdc,usdm1,wtgxx,kyc]=await Promise.all([
  engine.read(c.participant_registry,'is_lender_eligible',{lender,cash:c.cash}),
  engine.read(c.participant_registry,'is_lender_eligible',{lender,cash:c.usdm1}),
  engine.read(c.collateral,'authorized',{id:borrower}),
  engine.read(c.permission_adapter,'is_approved',{participant:borrower,asset:c.collateral})
]);
const {nav,ratios}=await priceSnapshot(engine,integration);
const aboveFloor=await engine.read(c.nav_oracle,'is_above_floor',{floor:tests.nav.floor});
assert.equal(aboveFloor,nav>=tests.nav.floor);
const summary={
  sampleAccounts:{lender:{usdc,usdm1},borrower:{wtgxx,kyc}},
  shared:{...app,markets:await engine.read(shared.contracts.market_registry,'market_count')},
  integration:{...tests,markets:await engine.read(c.market_registry,'market_count')},
  feed:{id:c.integration_price,navAdapter:c.price_feed_adapter,valuationAdapter:c.price_adapter},
  nav,aboveFloor,ratios
};
console.log(JSON.stringify(summary,(_,v)=>typeof v==='bigint'?v.toString():v,2));
