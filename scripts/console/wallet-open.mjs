import {Networks} from '@stellar/stellar-sdk';

// 지갑 연결 권한과 거래 서명을 구분함. 서명 거절 시 재시도하거나 로컬 키로 전환하지 않음
export async function signOpen(wallet, prepare, input, holder, onRequest) {
  const networkPassphrase = Networks.TESTNET;
  const access = await wallet.requestAccess();
  if (access.error || !access.address) throw Error(access.error?.message || '지갑 연결을 확인하세요.');
  if (access.address !== holder) throw Error('마켓 보유자 계정으로 지갑을 연결하세요.');
  const network = await wallet.getNetwork();
  if (network.error || network.networkPassphrase !== networkPassphrase) throw Error('지갑에서 Testnet을 선택하세요.');
  const draft = await prepare({...input,address:holder});
  if (draft.address !== holder || draft.networkPassphrase !== networkPassphrase) throw Error('서명 대상 계정 또는 네트워크가 다릅니다.');
  onRequest();
  const result = await wallet.signTransaction(draft.xdr,{networkPassphrase,address:holder});
  if (result.error || !result.signedTxXdr || result.signerAddress !== holder)
    throw Error(result.error?.message || '보유자의 서명을 확인할 수 없습니다.');
  return {id:draft.id,signedXdr:result.signedTxXdr};
}
