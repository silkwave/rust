use crate::error::BsError;
use crate::types::{BsParams, BsResult, Greeks, OptionType};
use crate::math::{normal_cdf, normal_pdf};

/// # $d_1$ 및 $d_2$ 계산 함수
/// 
/// 블랙-숄즈 공식에서 정규분포의 경계값 변수로 사용되는 $d_1$과 $d_2$를 동시에 산출합니다.
/// 
/// ## 금융 공학적 의미
/// - **$d_1$**: 기초자산 가격의 로그 가치 비율을 무위험 수익률 및 변동성으로 조정한 값입니다. 
///            옵션의 복제 포트폴리오를 구성할 때 기초자산(주식)의 보유 비율(즉, 델타)과 밀접하게 연계됩니다.
/// - **$d_2$**: 옵션 만기 시점에 옵션이 내가격(ITM, 행사가능 상태)으로 종료되어 실제로 행사될 확률(위험중립 확률)인 $N(d_2)$의 기초 변수가 됩니다.
/// 
/// ## 계산 최적화
/// $\sqrt{T}$ 연산은 제곱근 연산이므로 계산 비용이 큽니다. 이 함수에서는 $\sigma \sqrt{T}$ 값을 사전에 변수로 만들어 
/// $d_1$의 분모 및 $d_2 = d_1 - \sigma \sqrt{T}$ 계산에 재사용함으로써 중복 제곱근 계산을 방지합니다.
#[inline]
pub fn compute_d1_d2(p: &BsParams) -> (f64, f64) {
    let sqrt_t       = p.maturity.sqrt();
    let sigma_sqrt_t = p.sigma * sqrt_t;

    // d1 = [ln(S/K) + (r + σ²/2) * T] / (σ * √T)
    let d1 = ((p.spot / p.strike).ln()
        + (p.rate + 0.5 * p.sigma * p.sigma) * p.maturity)
        / sigma_sqrt_t;

    // d2 = d1 - σ * √T
    let d2 = d1 - sigma_sqrt_t;

    (d1, d2)
}

/// # 블랙-숄즈 연산 엔진 (BlackScholes Engine)
/// 
/// 유럽형 콜 옵션 및 풋 옵션의 공정 가치 평가와 다양한 수치해석적 도구를 탑재한 싱글톤 스타일 구조체입니다.
pub struct BlackScholes;

impl BlackScholes {
    /// ## 유럽형 콜 옵션 가치 평가 (Call Option Pricing)
    /// 
    /// 콜 옵션의 이론 가격을 아래의 블랙-숄즈 공식에 의해 도출합니다.
    /// 
    /// $$ C = S \cdot N(d_1) - K \cdot e^{-rT} \cdot N(d_2) $$
    /// 
    /// ### 파라미터 및 반환값
    /// - `p`: 입력 변수 구조체 ([BsParams](file:///home/silkwave/apps/rust/Black_Scholes_equation/src/types.rs#L21))
    /// - 반환값: 정상 수행 시 가격 및 Greeks가 기입된 [BsResult](file:///home/silkwave/apps/rust/Black_Scholes_equation/src/types.rs#L85) 인스턴스, 실패 시 [BsError](file:///home/silkwave/apps/rust/Black_Scholes_equation/src/error.rs#L5)
    pub fn call(p: &BsParams) -> Result<BsResult, BsError> {
        // 1. 입력 변수 적합성 유효 검사
        p.validate()?;
        
        // 2. d1, d2 계산
        let (d1, d2) = compute_d1_d2(p);
        
        // 3. 무위험 이자율에 따른 만기 시점 할인계수 계산: e^(-rT)
        let discount  = (-p.rate * p.maturity).exp();

        // 4. 콜 옵션 최종 공식 대입
        let price = p.spot * normal_cdf(d1) - p.strike * discount * normal_cdf(d2);
        
        // 5. Greeks 리스크 지표 연산
        let greeks = Self::greeks(p, d1, d2, discount, OptionType::Call);

        // 6. 검산: 풋-콜 패리티(Put-Call Parity)에 의한 잔차 계산
        //    풋 옵션 이론가 = K * e^(-rT) * N(-d2) - S * N(-d1)
        let put   = p.strike * discount * normal_cdf(-d2) - p.spot * normal_cdf(-d1);
        
        //    패리티 공식: C - P = S - K * e^(-rT) 가 성립해야 함
        let parity_error = ((price - put) - (p.spot - p.strike * discount)).abs();

        Ok(BsResult { 
            option_type: OptionType::Call, 
            price, 
            d1, 
            d2, 
            greeks, 
            parity_error 
        })
    }

    /// ## 유럽형 풋 옵션 가치 평가 (Put Option Pricing)
    /// 
    /// 풋 옵션의 이론 가격을 아래의 블랙-숄즈 공식에 의해 도출합니다.
    /// 
    /// $$ P = K \cdot e^{-rT} \cdot N(-d_2) - S \cdot N(-d_1) $$
    pub fn put(p: &BsParams) -> Result<BsResult, BsError> {
        // 1. 입력 변수 적합성 유효 검사
        p.validate()?;
        
        // 2. d1, d2 계산
        let (d1, d2) = compute_d1_d2(p);
        
        // 3. 할인계수 계산: e^(-rT)
        let discount  = (-p.rate * p.maturity).exp();

        // 4. 풋 옵션 최종 공식 대입
        let price = p.strike * discount * normal_cdf(-d2) - p.spot * normal_cdf(-d1);
        
        // 5. Greeks 리스크 지표 연산
        let greeks = Self::greeks(p, d1, d2, discount, OptionType::Put);

        // 6. 검산: 풋-콜 패리티(Put-Call Parity)에 의한 잔차 계산
        let call  = p.spot * normal_cdf(d1) - p.strike * discount * normal_cdf(d2);
        let parity_error = ((call - price) - (p.spot - p.strike * discount)).abs();

        Ok(BsResult { 
            option_type: OptionType::Put, 
            price, 
            d1, 
            d2, 
            greeks, 
            parity_error 
        })
    }

    /// ## Greeks 리스크 지표 공통 연산기
    /// 
    /// 콜/풋 옵션의 공통된 파라미터와 정규분포 함수를 기반으로 민감도를 산출합니다.
    fn greeks(
        p:           &BsParams,
        d1:          f64,
        d2:          f64,
        discount:    f64,      // e^(-rT)
        opt:         OptionType,
    ) -> Greeks {
        let pdf_d1 = normal_pdf(d1);
        let sqrt_t = p.maturity.sqrt();

        // 1. Delta (Δ): 기초자산 대비 옵션 가격 변화율
        //    콜: N(d1), 풋: N(d1) - 1
        let delta = match opt {
            OptionType::Call =>  normal_cdf(d1),
            OptionType::Put  =>  normal_cdf(d1) - 1.0,
        };

        // 2. Gamma (Γ): 델타의 변화율 (콜/풋 공식 동일)
        //    Γ = φ(d1) / (S * σ * √T)
        let gamma = pdf_d1 / (p.spot * p.sigma * sqrt_t);

        // 3. Theta (Θ): 시간 감소에 따른 가치 손실
        //    본 프로그램은 연간 수치를 365로 나누어 '하루당' 손실액을 산출합니다.
        let common = -(p.spot * pdf_d1 * p.sigma) / (2.0 * sqrt_t);
        let theta = match opt {
            OptionType::Call =>
                (common - p.rate * p.strike * discount * normal_cdf(d2))  / 365.0,
            OptionType::Put  =>
                (common + p.rate * p.strike * discount * normal_cdf(-d2)) / 365.0,
        };

        // 4. Vega (ν): 변동성 1% 변화당 옵션 가격 변화
        //    공식: S * φ(d1) * √T (1% 기준으로 산출하기 위해 0.01을 곱해줌)
        let vega = p.spot * pdf_d1 * sqrt_t * 0.01;

        // 5. Rho (ρ): 이자율 1% 변화당 옵션 가격 변화
        //    콜: K * T * e^(-rT) * N(d2) * 0.01
        //    풋: -K * T * e^(-rT) * N(-d2) * 0.01
        let rho = match opt {
            OptionType::Call =>  p.strike * p.maturity * discount * normal_cdf(d2)  * 0.01,
            OptionType::Put  => -p.strike * p.maturity * discount * normal_cdf(-d2) * 0.01,
        };

        Greeks { delta, gamma, theta, vega, rho }
    }

    /// ## 내재 변동성 역산 (Implied Volatility - IV)
    /// 
    /// 시장에서 실제 거래되는 옵션의 가격(`market_price`)과 기타 파라미터가 주어졌을 때,
    /// 블랙-숄즈 수식 모델이 그 시장 가격을 일치시키기 위해 필요한 변동성($\sigma$)을 역산합니다.
    /// 
    /// ### 수치 해석법: Newton-Raphson 반복법
    /// 해를 분석적으로 풀 수 없기 때문에 수치적 탐색 기법을 이용합니다.
    /// 함수 $f(\sigma) = \text{BS\_Price}(\sigma) - \text{Market\_Price} = 0$ 의 근을 찾기 위해
    /// 도함수 $f'(\sigma) = \text{Vega}(\sigma)$ 를 사용하여 아래의 갱신 규칙으로 근에 수렴해 나갑니다.
    /// 
    /// $$ \sigma_{n+1} = \sigma_n - \frac{f(\sigma_n)}{f'(\sigma_n)} = \sigma_n - \frac{\text{BS\_Price}(\sigma_n) - \text{Market\_Price}}{\text{Vega}(\sigma_n)} $$
    /// 
    /// ### 파라미터
    /// - `p`: 기초자산 매개변수 구조체 (여기에 포함된 `p.sigma` 값은 최초 수치 탐색을 시작할 초기 추정값으로 사용됨)
    /// - `market_price`: 시장에서 실제 관측된 옵션의 거래가
    /// - `opt`: 계산 대상 옵션 종류 (Call / Put)
    /// - `max_iter`: 최대 탐색 반복 횟수 (예: 100회)
    /// - `tol`: 허용 오차 한계 (이 차이 미만으로 좁혀지면 계산 완료로 간주, 예: 0.01원)
    pub fn implied_vol(
        p:            &BsParams,
        market_price: f64,
        opt:          OptionType,
        max_iter:     u32,
        tol:          f64,
    ) -> Result<f64, BsError> {
        p.validate()?;
        let mut sigma  = p.sigma;
        let mut params = p.clone();

        for _ in 0..max_iter {
            params.sigma = sigma;

            // 현재 추정 변동성(sigma) 하에서의 이론 옵션 가격을 구함
            let res = match opt {
                OptionType::Call => Self::call(&params)?,
                OptionType::Put  => Self::put(&params)?,
            };

            // 차이 비교
            let diff = res.price - market_price;
            if diff.abs() < tol {
                return Ok(sigma); // 오차 한계 미만이면 현재 변동성을 반환
            }

            // 1% 변화율 기준의 Vega를 원본 비율의 Vega로 환원 (0.01로 나눔)
            let vega_raw = res.greeks.vega / 0.01;
            
            // 만약 Vega가 0에 가깝다면 기울기가 완만하여 계산이 발산할 위험이 있으므로 반복을 종료합니다.
            if vega_raw.abs() < 1e-10 {
                break;
            }
            
            // Newton 갱신 식 수행 및 변동성이 음수가 되지 않도록 최소 하한선(1e-6)을 보장
            sigma = (sigma - diff / vega_raw).max(1e-6);
        }

        // 수렴하지 못하거나 중단될 시 마지막 수렴 시도 시점의 변동성을 반환합니다.
        Ok(sigma)
    }
}
