use std::f64::consts::PI;

/// # 표준정규분포의 누적분포함수 (Cumulative Distribution Function - CDF)
/// 
/// 이 함수는 표준정규분포 $N(0, 1)$ 상에서 랜덤 변수가 특정 값 $x$ 이하일 확률인 $\Phi(x)$를 구합니다.
/// 
/// ## 수치 해석적 구현 상세
/// 표준정규분포의 CDF는 초월함수로 닫힌 형식(Closed-form)의 원시함수가 존재하지 않으므로 컴퓨터로 계산하기 위해 
/// **Abramowitz & Stegun 26.2.17 근사 공식**을 사용합니다. 이 공식의 최대 절대 오차는 $7.5 \times 10^{-8}$ 미만입니다.
/// 
/// $$ \Phi(x) \approx 1 - \phi(x) \cdot (a_1 t + a_2 t^2 + a_3 t^3 + a_4 t^4 + a_5 t^5) $$
/// 단, $t = \frac{1}{1 + p \cdot |x|}$ 이며, $\phi(x)$는 정규분포의 확률밀도함수(PDF)입니다.
/// 
/// ## 수치적 안정성 확보 (Horner's Method)
/// 다항식 $c_1 t + c_2 t^2 + c_3 t^3 ...$ 과 같은 형태는 $t$의 거듭제곱을 직접 연산할 경우 부동소수점 오차가 누적되기 쉽습니다.
/// 따라서 본 구현에서는 곱셈과 덧셈을 번갈아 중첩하는 **호너의 법칙(Horner's Method)**을 적용하여 계산 속도 향상과 수치적 정확성을 보장합니다.
/// 예: $t \cdot (a_1 + t \cdot (a_2 + t \cdot (a_3 ...)))$
#[inline]
pub fn normal_cdf(x: f64) -> f64 {
    let abs_x = x.abs();
    
    // 근사 공식 상수 $p$ = 0.2316419
    let t = 1.0 / (1.0 + 0.2316419 * abs_x);

    // Horner's method를 활용한 5차 다항식 연산
    // 각 계수들은 Abramowitz & Stegun 테이블에 명시된 최적화된 근사 상수들입니다.
    let poly = t * (0.319_381_530
        + t * (-0.356_563_782
        + t * (1.781_477_937
        + t * (-1.821_255_978
        + t * 1.330_274_429))));

    // 표준정규분포의 확률밀도함수(PDF) 값 계산: φ(x) = (1 / √(2π)) * e^(-x²/2)
    let pdf_val = (-0.5 * abs_x * abs_x).exp() / (2.0 * PI).sqrt();
    
    // 양수 영역에서의 CDF 값 계산
    let cdf_pos = 1.0 - pdf_val * poly;

    // 표준정규분포의 대칭성을 이용한 음수 처리: Φ(-x) = 1 - Φ(x)
    if x >= 0.0 { 
        cdf_pos 
    } else { 
        1.0 - cdf_pos 
    }
}

/// # 표준정규분포의 확률밀도함수 (Probability Density Function - PDF)
/// 
/// 이 함수는 평균이 0이고 표준편차가 1인 정규분포의 특정 지점 $x$에서의 종 모양 확률 밀도를 계산합니다.
/// 공식: $\phi(x) = \frac{1}{\sqrt{2\pi}} e^{-\frac{x^2}{2}}$
/// 
/// 옵션 이론가 계산에서는 직접 사용되지 않으나, 민감도 지표인 Gamma, Vega, Theta 등을 구할 때 필수적인 도함수 역할을 합니다.
#[inline]
pub fn normal_pdf(x: f64) -> f64 {
    (-0.5 * x * x).exp() / (2.0 * PI).sqrt()
}
