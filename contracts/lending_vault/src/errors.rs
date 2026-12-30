use soroban_sdk::contracterror;

#[contracterror]
#[derive(Copy, Clone, Debug, Eq, PartialEq)]
#[repr(u32)]
pub enum Error {
    InvalidAmount = 1,
    InvalidContract = 2,
    UnsupportedAsset = 3,
    Ineligible = 4,
    // 예치 자금 출처와 지분 수령자는 모두 고정 대여자여야 한다.
    NotLenderAccount = 5,
    InsufficientCash = 6,
    Overflow = 7,
    MissingAccounting = 8,
    // 제거된 오류 코드 9는 재사용하지 않는다.
    UnknownPosition = 10,
    TransferMismatch = 11,
    InvalidSettlement = 12,
    // 만기 도달 후 신규 현금 공급은 허용하지 않음.
    Matured = 13,
    // NAV 조회 실패·오래된 가격·하한 미달로 신규 예치를 거부한다.
    NavUnavailable = 14,
    // 배포 시 금리·일수 기준·수수료 정책이 유효하지 않다.
    InvalidTerms = 15,
    // Market이 전달한 채권과 볼트의 원금·시간 장부가 일치하지 않는다.
    AccountingMismatch = 16,
}
