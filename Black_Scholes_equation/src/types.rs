use crate::error::BsError;

/// # 옵션 유형 (Option Type)
/// 
/// 옵션이 매수 권리인지 매도 권리인지를 구분하는 열거형 타입입니다.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OptionType {
    /// 콜 옵션 (Call Option): 미래에 정해진 가격(K)으로 기초자산을 살 수 있는 권리
    Call,
    /// 풋 옵션 (Put Option): 미래에 정해진 가격(K)으로 기초자산을 팔 수 있는 권리
    Put,
}

impl std::fmt::Display for OptionType {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Call => write!(f, "콜(Call)"),
            Self::Put  => write!(f, "풋(Put) "),
        }
    }
}

/// # 블랙-숄즈 모형 입력 파라미터 (Black-Scholes Parameters)
/// 
/// 블랙-숄즈 공식에 투입되는 5대 주요 독립 변수들을 모아둔 구조체입니다.
#[derive(Debug, Clone)]
pub struct BsParams {
    /// spot (S): 기초자산(예: 주식)의 현재 시장 가격 (원/달러 등)
    pub spot:     f64,
    /// strike (K): 계약에 정해진 옵션의 행사가격 (원/달러 등)
    pub strike:   f64,
    /// rate (r): 연간 무위험 이자율 (연 복리 기준 소수점 표현, 예: 0.035는 3.5%)
    pub rate:     f64,
    /// sigma (σ): 기초자산 수익률의 연간 내재 변동성 (소수점 표현, 예: 0.25는 25%)
    pub sigma:    f64,
    /// maturity (T): 만기까지 남은 잔존 시간 (연 단위 표현, 예: 3개월은 0.25년, 1년은 1.0)
    pub maturity: f64,
}

impl BsParams {
    /// 입력값들이 블랙-숄즈 모델 계산 규칙에 맞는지 사전 유효성 검사를 수행합니다.
    /// 
    /// # 에러 조건
    /// - 기초자산 또는 행사가격 <= 0: 로그 정규분포 가정을 바탕으로 하므로 0 이하의 값은 대수(ln) 연산이 불가능합니다.
    /// - 변동성 <= 0: 수학적 분모 및 변동 폭 계산이 불가능합니다.
    /// - 잔존 만기 <= 0: 이미 만기가 도래한 잔존일수 계산은 처리하지 않습니다.
    pub fn validate(&self) -> Result<(), BsError> {
        if self.spot <= 0.0 || self.strike <= 0.0 {
            return Err(BsError::NonPositivePrice);
        }
        if self.sigma <= 0.0 {
            return Err(BsError::ZeroVolatility);
        }
        if self.maturity <= 0.0 {
            return Err(BsError::ExpiredOption);
        }
        Ok(())
    }
}

/// # 옵션 민감도 지표 (Greeks)
/// 
/// 옵션의 가격이 시장 변수 변화에 대해 반응하는 민감도를 나타내는 지표들입니다.
/// 리스크 헷징 및 트레이딩 전략 수립에 필수적으로 사용됩니다.
#[derive(Debug, Clone)]
pub struct Greeks {
    /// ## Delta (Δ)
    /// 기초자산 가격(S)이 1단위 변할 때 옵션 가격(V)이 변하는 1차 미분 비율입니다. (∂V/∂S)
    /// - 콜 옵션 델타: 0에서 1 사이의 값 (주가 상승 시 가치 상승)
    /// - 풋 옵션 델타: -1에서 0 사이의 값 (주가 하락 시 가치 상승)
    pub delta: f64,

    /// ## Gamma (Γ)
    /// 기초자산 가격(S)의 변화에 대한 델타(Delta)의 변화율로, 2차 미분 값입니다. (∂²V/∂S²)
    /// 델타 헷징을 유지하기 위해 포트폴리오를 얼마나 자주 조정해야 하는지 나타내는 척도입니다.
    /// 콜과 풋의 감마는 수학적으로 동일한 양수 값을 가집니다.
    pub gamma: f64,

    /// ## Theta (Θ)
    /// 시간 경과에 따른 옵션 가치의 감소율(시간 가치 잠식)을 의미합니다. (∂V/∂t)
    /// 본 프로그램에서는 편의를 위해 '연간' 감소율을 1일 기준으로 나누어 하루가 지날 때 손실되는 원화 금액으로 반환합니다.
    pub theta: f64,

    /// ## Vega (ν)
    /// 기초자산의 내재 변동성(σ)이 1% 변화할 때 옵션 가격이 변하는 금액 크기입니다. (∂V/∂σ × 0.01)
    /// 시장의 변동성 변화 위험을 측정합니다.
    pub vega:  f64,

    /// ## Rho (ρ)
    /// 무위험 이자율(r)이 1% 변화할 때 옵션 가격이 변하는 금액 크기입니다. (∂V/∂r × 0.01)
    /// 이자율 변화가 옵션 가격에 미치는 영향을 의미합니다.
    pub rho:   f64,
}

/// # 계산 최종 결과 데이터셋 (Black-Scholes Result)
/// 
/// 블랙-숄즈 수식을 통과하고 난 최종 연산물들을 종합하여 사용자에게 제공하는 구조체입니다.
#[derive(Debug, Clone)]
pub struct BsResult {
    /// 옵션 유형 (Call / Put)
    pub option_type:  OptionType,
    /// 산출된 옵션의 공정 이론 가치 (원 단위 가격)
    pub price:        f64,
    /// 정규분포의 확률 위치 변수인 d1 값
    pub d1:           f64,
    /// d1에서 변동성을 반영하여 만기 시점의 확률적 행사가능 영역을 정의하는 d2 값
    pub d2:           f64,
    /// 계산된 5대 리스크 민감도 지표 (Delta, Gamma, Theta, Vega, Rho)
    pub greeks:       Greeks,
    /// 차금 검증: 풋-콜 패리티(Put-Call Parity) 항등식을 이용해 이론가의 정밀도를 재검토한 오차 잔차
    pub parity_error: f64,
}
