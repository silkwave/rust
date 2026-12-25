//! 블랙-숄즈 옵션 가격 계산기 (Black-Scholes Option Pricer)
//!
//! Black-Scholes PDE:
//!   ∂V/∂t + rS·∂V/∂S + (1/2)σ²S²·∂²V/∂S² - rV = 0
//!
//! 해석해(Closed-form solution):
//!   콜 옵션: C = S·N(d1) - K·e^(-rT)·N(d2)
//!   풋 옵션: P = K·e^(-rT)·N(-d2) - S·N(-d1)
//!
//!   d1 = [ln(S/K) + (r + σ²/2)·T] / (σ·√T)
//!   d2 = d1 - σ·√T

use std::f64::consts::PI;

const TRACE: bool = true;

macro_rules! trace {
    ($($arg:tt)*) => {
        if TRACE {
            println!("[TRACE] {}", format!($($arg)*));
        }
    };
}

// ━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━
//  오류 타입
// ━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━

#[derive(Debug)]
pub enum BsError {
    ExpiredOption,    // 만기가 0 이하
    ZeroVolatility,   // 변동성이 0 이하
    NonPositivePrice, // 주가 또는 행사가격이 0 이하
}

impl std::fmt::Display for BsError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::ExpiredOption     => write!(f, "만기가 0 이하입니다 (이미 만료된 옵션)"),
            Self::ZeroVolatility    => write!(f, "변동성(σ)이 0 이하입니다"),
            Self::NonPositivePrice  => write!(f, "주가 또는 행사가격이 0 이하입니다"),
        }
    }
}

// ━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━
//  옵션 종류
// ━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum OptionType {
    Call, // 매수 권리
    Put,  // 매도 권리
}

impl std::fmt::Display for OptionType {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Call => write!(f, "콜(Call)"),
            Self::Put  => write!(f, "풋(Put) "),
        }
    }
}

// ━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━
//  입력 파라미터
// ━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━

#[derive(Debug, Clone)]
pub struct BsParams {
    pub spot:     f64, // S: 현재 주가 (원)
    pub strike:   f64, // K: 행사가격 (원)
    pub rate:     f64, // r: 무위험 이자율 (연율, 예: 0.035 = 3.5%)
    pub sigma:    f64, // σ: 내재 변동성 (연율, 예: 0.25 = 25%)
    pub maturity: f64, // T: 만기까지 시간 (년, 예: 0.25 = 3개월)
}

impl BsParams {
    fn validate(&self) -> Result<(), BsError> {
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

// ━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━
//  Greeks 구조체
// ━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━

#[derive(Debug, Clone)]
pub struct Greeks {
    pub delta: f64, // ∂V/∂S
    pub gamma: f64, // ∂²V/∂S²
    pub theta: f64, // ∂V/∂t (1일 기준, 원)
    pub vega:  f64, // ∂V/∂σ (변동성 1% 변화당, 원)
    pub rho:   f64, // ∂V/∂r (이자율 1% 변화당, 원)
}

// ━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━
//  계산 결과
// ━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━

#[derive(Debug, Clone)]
pub struct BsResult {
    pub option_type:  OptionType,
    pub price:        f64,    // 옵션 이론가격 (원)
    pub d1:           f64,
    pub d2:           f64,
    pub greeks:       Greeks,
    pub parity_error: f64,    // 풋-콜 패리티 잔차
}

// ━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━
//  수학 유틸리티
// ━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━

/// 표준정규분포 CDF
/// Abramowitz & Stegun 26.2.17 근사 (오차 < 7.5e-8)
#[inline]
fn normal_cdf(x: f64) -> f64 {
    let abs_x = x.abs();
    let t = 1.0 / (1.0 + 0.2316419 * abs_x);

    // Horner's method — 수치 안정성 확보
    let poly = t * (0.319_381_530
        + t * (-0.356_563_782
        + t * (1.781_477_937
        + t * (-1.821_255_978
        + t * 1.330_274_429))));

    // 표준정규 PDF: φ(x) = e^(-x²/2) / √(2π)
    let pdf_val = (-0.5 * abs_x * abs_x).exp() / (2.0 * PI).sqrt();
    let cdf_pos = 1.0 - pdf_val * poly;

    // 음수 대칭: Φ(-x) = 1 - Φ(x)
    let result = if x >= 0.0 { cdf_pos } else { 1.0 - cdf_pos };
    trace!("표준정규분포 CDF normal_cdf(x={:.6}) => {:.12}", x, result);
    result
}

/// 표준정규분포 PDF
#[inline]
fn normal_pdf(x: f64) -> f64 {
    (-0.5 * x * x).exp() / (2.0 * PI).sqrt()
}

/// d1, d2 동시 계산 (√T 중복 계산 방지)
#[inline]
fn compute_d1_d2(p: &BsParams) -> (f64, f64) {
    let sqrt_t       = p.maturity.sqrt();
    let sigma_sqrt_t = p.sigma * sqrt_t;

    // d1 = [ln(S/K) + (r + σ²/2)·T] / (σ·√T)
    let d1 = ((p.spot / p.strike).ln()
        + (p.rate + 0.5 * p.sigma * p.sigma) * p.maturity)
        / sigma_sqrt_t;

    // d2 = d1 - σ·√T
    let d2 = d1 - sigma_sqrt_t;
    trace!(
        "d1/d2 계산 compute_d1_d2: S={:.2}, K={:.2}, r={:.4}, sigma={:.4}, T={:.4} => d1={:.6}, d2={:.6}",
        p.spot, p.strike, p.rate, p.sigma, p.maturity, d1, d2
    );

    (d1, d2)
}

// ━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━
//  핵심 계산 엔진
// ━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━

pub struct BlackScholes;

impl BlackScholes {
    /// 콜 옵션: C = S·N(d1) - K·e^(-rT)·N(d2)
    pub fn call(p: &BsParams) -> Result<BsResult, BsError> {
        p.validate()?;
        let (d1, d2) = compute_d1_d2(p);
        let discount  = (-p.rate * p.maturity).exp(); // e^(-rT)

        let price = p.spot * normal_cdf(d1) - p.strike * discount * normal_cdf(d2);
        trace!("콜 가격 계산 call: price={:.6}", price);
        let greeks = Self::greeks(p, d1, d2, discount, OptionType::Call);

        // 풋-콜 패리티 잔차: |C - P - (S - K·e^(-rT))| ≈ 0
        let put   = p.strike * discount * normal_cdf(-d2) - p.spot * normal_cdf(-d1);
        let parity_error = ((price - put) - (p.spot - p.strike * discount)).abs();

        Ok(BsResult { option_type: OptionType::Call, price, d1, d2, greeks, parity_error })
    }

    /// 풋 옵션: P = K·e^(-rT)·N(-d2) - S·N(-d1)
    pub fn put(p: &BsParams) -> Result<BsResult, BsError> {
        p.validate()?;
        let (d1, d2) = compute_d1_d2(p);
        let discount  = (-p.rate * p.maturity).exp();

        let price = p.strike * discount * normal_cdf(-d2) - p.spot * normal_cdf(-d1);
        trace!("풋 가격 계산 put: price={:.6}", price);
        let greeks = Self::greeks(p, d1, d2, discount, OptionType::Put);

        let call  = p.spot * normal_cdf(d1) - p.strike * discount * normal_cdf(d2);
        let parity_error = ((call - price) - (p.spot - p.strike * discount)).abs();

        Ok(BsResult { option_type: OptionType::Put, price, d1, d2, greeks, parity_error })
    }

    /// Greeks 계산 (콜/풋 공통 로직)
    fn greeks(
        p:           &BsParams,
        d1:          f64,
        d2:          f64,
        discount:    f64,      // e^(-rT)
        opt:         OptionType,
    ) -> Greeks {
        let pdf_d1 = normal_pdf(d1);
        let sqrt_t = p.maturity.sqrt();

        // Delta: 콜=N(d1), 풋=N(d1)-1
        let delta = match opt {
            OptionType::Call =>  normal_cdf(d1),
            OptionType::Put  =>  normal_cdf(d1) - 1.0,
        };

        // Gamma (콜/풋 동일): φ(d1) / (S·σ·√T)
        let gamma = pdf_d1 / (p.spot * p.sigma * sqrt_t);

        // Theta (1일 기준)
        let common = -(p.spot * pdf_d1 * p.sigma) / (2.0 * sqrt_t);
        let theta = match opt {
            OptionType::Call =>
                (common - p.rate * p.strike * discount * normal_cdf(d2))  / 365.0,
            OptionType::Put  =>
                (common + p.rate * p.strike * discount * normal_cdf(-d2)) / 365.0,
        };

        // Vega: S·φ(d1)·√T × 0.01 (변동성 1% 기준)
        let vega = p.spot * pdf_d1 * sqrt_t * 0.01;

        // Rho: K·T·e^(-rT)·N(±d2) × 0.01 (이자율 1% 기준)
        let rho = match opt {
            OptionType::Call =>  p.strike * p.maturity * discount * normal_cdf(d2)  * 0.01,
            OptionType::Put  => -p.strike * p.maturity * discount * normal_cdf(-d2) * 0.01,
        };

        trace!(
            "Greeks 계산 {}: delta={:.6}, gamma={:.6}, theta={:.6}, vega={:.6}, rho={:.6}",
            opt, delta, gamma, theta, vega, rho
        );

        Greeks { delta, gamma, theta, vega, rho }
    }

    /// 내재 변동성(IV) 역산 — Newton-Raphson 반복법
    ///
    /// 시장 가격 → σ 역산  (f(σ) = BS가격 - 시장가격 = 0 의 근)
    pub fn implied_vol(
        p:            &BsParams,   // sigma 필드 = 초기 추정값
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

            let res = match opt {
                OptionType::Call => Self::call(&params)?,
                OptionType::Put  => Self::put(&params)?,
            };

            let diff = res.price - market_price;
            trace!(
                "IV 역산 step: sigma={:.6}, 시장가격={:.2}, 모델가격={:.6}, diff={:.6}",
                sigma, market_price, res.price, diff
            );
            if diff.abs() < tol {
                return Ok(sigma);
            }

            // Newton 갱신: σ_{n+1} = σ_n - (BS가격 - 시장가격) / Vega
            let vega_raw = res.greeks.vega / 0.01; // 0.01 제거해 원래 Vega 복원
            if vega_raw.abs() < 1e-10 {
                break; // Vega ≈ 0 → 발산 위험, 중단
            }
            sigma = (sigma - diff / vega_raw).max(1e-6); // σ > 0 보장
        }

        Ok(sigma)
    }
}

// ━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━
//  출력 헬퍼
// ━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━

fn print_result(res: &BsResult, p: &BsParams) {
    let g = &res.greeks;
    println!("┌─────────────────────────────────────────────┐");
    println!("│  블랙-숄즈 {} 옵션 계산 결과        │", res.option_type);
    println!("├─────────────────────────────────────────────┤");
    println!("│  현재주가(S)  : {:>10.0} 원               │", p.spot);
    println!("│  행사가격(K)  : {:>10.0} 원               │", p.strike);
    println!("│  이자율(r)    : {:>10.1} %                 │", p.rate   * 100.0);
    println!("│  변동성(σ)   : {:>10.1} %                 │", p.sigma  * 100.0);
    println!("│  만기(T)      : {:>7.2} 년 ({:.0}개월)        │", p.maturity, p.maturity * 12.0);
    println!("├─────────────────────────────────────────────┤");
    println!("│  d1 = {:>+12.6}                          │", res.d1);
    println!("│  d2 = {:>+12.6}                          │", res.d2);
    println!("├─────────────────────────────────────────────┤");
    println!("│  옵션 이론가격 : {:>10.2} 원              │", res.price);
    println!("├─────────────────────────────────────────────┤");
    println!("│  ■ Greeks                                   │");
    println!("│  Delta  : {:>+12.6}                       │", g.delta);
    println!("│  Gamma  : {:>+12.6}                       │", g.gamma);
    println!("│  Theta  : {:>+10.2} 원/일                 │", g.theta);
    println!("│  Vega   : {:>+10.2} 원/1%                 │", g.vega);
    println!("│  Rho    : {:>+10.2} 원/1%                 │", g.rho);
    println!("├─────────────────────────────────────────────┤");
    let ok = res.parity_error < 0.01;
    println!("│  풋-콜 패리티 잔차 : {:.2e}  {}            │",
             res.parity_error, if ok { "✅" } else { "❌" });
    println!("└─────────────────────────────────────────────┘");
}

// ━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━
//  main
// ━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━

fn main() {
    // ── 예시 1: 삼성전자 ATM 옵션 ───────────────────
    let params = BsParams {
        spot:     75_000.0, // 현재 주가 75,000원
        strike:   75_000.0, // ATM (등가격)
        rate:     0.035,    // 한국 국채 기준 3.5%
        sigma:    0.25,     // 내재 변동성 25%
        maturity: 0.25,     // 만기 3개월 (0.25년)
    };

    println!("\n▶ 예시 1: 삼성전자 ATM 옵션 (3개월 만기)\n");

    match BlackScholes::call(&params) {
        Ok(res) => print_result(&res, &params),
        Err(e)  => eprintln!("오류: {e}"),
    }
    println!();
    match BlackScholes::put(&params) {
        Ok(res) => print_result(&res, &params),
        Err(e)  => eprintln!("오류: {e}"),
    }

    // ── 예시 2: 내재 변동성 역산 ────────────────────
    println!("\n▶ 예시 2: 내재 변동성(IV) 역산\n");
    let market_price = 5_000.0_f64; // 시장에서 관측된 콜 가격
    let iv_params = BsParams { sigma: 0.30, ..params.clone() }; // 초기 추정 30%

    match BlackScholes::implied_vol(&iv_params, market_price, OptionType::Call, 100, 0.01) {
        Ok(iv) => println!(
            "  시장 콜 가격 {:.0}원 → 내재 변동성(IV) = {:.4}%",
            market_price, iv * 100.0
        ),
        Err(e) => eprintln!("IV 계산 오류: {e}"),
    }

    // ── 예시 3: 변동성 스마일 (행사가격별 가격표) ───
    println!("\n▶ 예시 3: 행사가격별 옵션 가격 (변동성 스마일)\n");
    println!("  {:>9}  {:>13}  {:>13}  {:>10}",
             "행사가(K)", "콜 가격(원)", "풋 가격(원)", "콜 Delta");

    for &ratio in &[0.85_f64, 0.90, 0.95, 1.00, 1.05, 1.10, 1.15] {
        let k = params.spot * ratio;
        let p = BsParams { strike: k, ..params.clone() };
        if let (Ok(c), Ok(pt)) = (BlackScholes::call(&p), BlackScholes::put(&p)) {
            println!("  {:>9.0}  {:>13.2}  {:>13.2}  {:>10.4}",
                     k, c.price, pt.price, c.greeks.delta);
        }
    }

    println!();
}

// ━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━
//  단위 테스트
// ━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> BsParams {
        // Hull 교재 표준 예제: S=100, K=100, r=5%, σ=20%, T=1년
        BsParams { spot: 100.0, strike: 100.0, rate: 0.05, sigma: 0.20, maturity: 1.0 }
    }

    #[test]
    fn 콜_가격_검증() {
        // 참값 ≈ 10.4506
        let res = BlackScholes::call(&sample()).unwrap();
        assert!((res.price - 10.4506).abs() < 0.01, "콜 가격 오차: {:.4}", res.price);
    }

    #[test]
    fn 풋_가격_검증() {
        // 참값 ≈ 5.5735
        let res = BlackScholes::put(&sample()).unwrap();
        assert!((res.price - 5.5735).abs() < 0.01, "풋 가격 오차: {:.4}", res.price);
    }

    #[test]
    fn 풋콜_패리티() {
        let res = BlackScholes::call(&sample()).unwrap();
        assert!(res.parity_error < 1e-6, "패리티 잔차: {:.2e}", res.parity_error);
    }

    #[test]
    fn atm_델타_약_05() {
        // ATM 콜 Delta ≈ 0.5 (정확히는 약 0.5398)
        let res = BlackScholes::call(&sample()).unwrap();
        assert!((res.greeks.delta - 0.5).abs() < 0.2, "Delta: {:.4}", res.greeks.delta);
    }

    #[test]
    fn iv_역산_정확도() {
        let p = sample();
        let call_price = BlackScholes::call(&p).unwrap().price;
        // 이론가격으로 역산하면 σ = 0.20 복원
        let iv = BlackScholes::implied_vol(
            &BsParams { sigma: 0.30, ..p }, call_price, OptionType::Call, 100, 1e-8
        ).unwrap();
        assert!((iv - 0.20).abs() < 1e-5, "IV 역산 오차: {:.8}", iv);
    }

    #[test]
    fn 만기_0_오류() {
        let p = BsParams { maturity: 0.0, ..sample() };
        assert!(BlackScholes::call(&p).is_err());
    }

    #[test]
    fn 변동성_0_오류() {
        let p = BsParams { sigma: 0.0, ..sample() };
        assert!(BlackScholes::call(&p).is_err());
    }

    #[test]
    fn 음수_주가_오류() {
        let p = BsParams { spot: -100.0, ..sample() };
        assert!(BlackScholes::call(&p).is_err());
    }
}