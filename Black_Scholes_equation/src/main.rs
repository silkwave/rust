//! # 블랙-숄즈 옵션 가격 계산기 진입점 (main.rs)
//!
//! 이 프로그램은 블랙-숄즈 수식을 사용하여 옵션 가격 계산, 리스크 지표 연산(Greeks), 
//! 그리고 Newton-Raphson 기법을 통한 내재 변동성(Implied Volatility) 역산을 수행하는 실행파일입니다.
//! 
//! ## 리팩토링 사항
//! 1. 기존의 단일 파일 소스를 `error`, `types`, `math`, `engine` 등의 모듈 파일로 나누어 구조화했습니다.
//! 2. `main` 함수 내부의 명령형 루프를 Rust의 선언적 이터레이터 체인 기법으로 변경했습니다.

pub mod error;
pub mod types;
pub mod math;
pub mod engine;

use types::{BsParams, OptionType, BsResult};
use engine::BlackScholes;

// ━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━
//  출력 헬퍼 함수
// ━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━

/// 연산 결과 데이터를 받아 정돈된 테이블 형태로 터미널 콘솔에 출력하는 서브루틴입니다.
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
    println!("│  ■ Greeks (민감도 지표)                    │");
    println!("│  Delta (주가 민감도)  : {:>+12.6}          │", g.delta);
    println!("│  Gamma (델타 민감도)  : {:>+12.6}          │", g.gamma);
    println!("│  Theta (시간 가치감소): {:>+10.2} 원/일    │", g.theta);
    println!("│  Vega  (변동성 민감도): {:>+10.2} 원/1%    │", g.vega);
    println!("│  Rho   (이자율 민감도): {:>+10.2} 원/1%    │", g.rho);
    println!("├─────────────────────────────────────────────┤");
    // 검산 결과 출력
    let ok = res.parity_error < 0.01;
    println!("│  풋-콜 패리티 잔차 : {:.2e}  {}            │",
             res.parity_error, if ok { "✅" } else { "❌" });
    println!("└─────────────────────────────────────────────┘");
}

// ━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━
//  Main 함수
// ━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━

fn main() {
    // ── 예시 1: 삼성전자 ATM(등가격) 옵션 가격 결정 ───────────────────
    // 기초자산 매개변수를 초기화합니다.
    let params = BsParams {
        spot:     75_000.0, // 현재 주가 75,000원
        strike:   75_000.0, // 등가격 (At-The-Money) 조건
        rate:     0.035,    // 무위험 이자율 3.5%
        sigma:    0.25,     // 기초자산의 내재 변동성 25%
        maturity: 0.25,     // 잔존만기 3개월 (0.25년)
    };

    println!("\n▶ 예시 1: 삼성전자 ATM 옵션 (3개월 만기)\n");

    // 콜 옵션 가격 계산 및 출력
    match BlackScholes::call(&params) {
        Ok(res) => print_result(&res, &params),
        Err(e)  => eprintln!("콜 옵션 오류: {e}"),
    }
    println!();
    // 풋 옵션 가격 계산 및 출력
    match BlackScholes::put(&params) {
        Ok(res) => print_result(&res, &params),
        Err(e)  => eprintln!("풋 옵션 오류: {e}"),
    }

    // ── 예시 2: 내재 변동성(IV) 역산 ────────────────────
    // 시장에서 관측된 옵션의 가격이 이론가와 상이할 때 역으로 계산되는 내재 변동성을 검출합니다.
    println!("\n▶ 예시 2: 내재 변동성(IV) 역산\n");
    let market_price = 5_000.0_f64; // 시장에서 거래 중인 실제 콜 가격 (5,000원)
    
    // 초기 변동성 추정치로 30%를 넣은 매개변수 생성
    let iv_params = BsParams { sigma: 0.30, ..params.clone() }; 

    // Newton-Raphson 법을 통해 역산 수행 (오차범위 0.01원 미만으로 수렴 시 반환)
    match BlackScholes::implied_vol(&iv_params, market_price, OptionType::Call, 100, 0.01) {
        Ok(iv) => println!(
            "  시장 콜 가격 {:.0}원 → 역산된 내재 변동성(IV) = {:.4}%",
            market_price, iv * 100.0
        ),
        Err(e) => eprintln!("IV 계산 오류: {e}"),
    }

    // ── 예시 3: 변동성 스마일 계산 [리팩토링: 이터레이터 활용 패턴] ───
    // 명령형 `for` 루프 구조 대신 선언적 함수형 프로그래밍 스타일인 Rust 이터레이터를 도입해 연산을 체이닝했습니다.
    println!("\n▶ 예시 3: 행사가격별 옵션 가격 (변동성 스마일 - 이터레이터 패턴)\n");
    println!("  {:>9}  {:>13}  {:>13}  {:>10}",
             "행사가(K)", "콜 가격(원)", "풋 가격(원)", "콜 Delta");

    // 1. 행사가 비율(비율에 주가를 곱해 행사가 계산) 슬라이스로부터 이터레이터 생성
    [0.85_f64, 0.90, 0.95, 1.00, 1.05, 1.10, 1.15]
        .into_iter()
        // 2. map 어댑터: 각 비율에 대응하는 행사가격(k) 및 이에 맞는 BsParams 계산 매개변수를 매핑 생성
        .map(|ratio| {
            let k = params.spot * ratio;
            let p = BsParams { strike: k, ..params.clone() };
            (k, p)
        })
        // 3. filter_map 어댑터: 콜 옵션과 풋 옵션 가격 연산이 모두 성공(Ok)한 데이터 셋만 안전하게 필터링해 구조화
        .filter_map(|(k, p)| {
            match (BlackScholes::call(&p), BlackScholes::put(&p)) {
                (Ok(c), Ok(pt)) => Some((k, c, pt)),
                _ => None, // 에러 발생 시 스트림에서 자동 제거
            }
        })
        // 4. for_each 소비자 어댑터: 가공된 각 요소를 콘솔에 순차적으로 포맷팅하여 출력 (최종 연산 트리거)
        .for_each(|(k, c, pt)| {
            println!("  {:>9.0}  {:>13.2}  {:>13.2}  {:>10.4}",
                     k, c.price, pt.price, c.greeks.delta);
        });

    println!();
    
    // 추가: Rust 이터레이터 교육용 데모 함수 호출 (규칙 준수)
    run_iterator_educational_demo();
}

// ━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━
//  Rust 이터레이터(Iterator) 교육용 추가 예제 (규칙 준수)
// ━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━

/// Rust 언어의 이터레이터(Iterator)가 갖는 유연함과 성능상의 장점을 설명하기 위한 예제 코드입니다.
/// 이터레이터는 기본적으로 **지연 연산(Lazy Evaluation)**으로 동작하며, 가독성 높고 성능 효율적인 연산 체인을 제공합니다.
fn run_iterator_educational_demo() {
    println!("▶ [규칙 예제] Rust 이터레이터 체이닝 학습 데모");

    let original_data = vec![1, 2, 3, 4, 5, 6, 7, 8, 9, 10];

    // 1. filter(필터링) & map(변환) & collect(수집) 패턴
    // 데이터 중 홀수만 선택해서 각각에 10을 곱한 뒤 새로운 백터(Vec)로 취합합니다.
    let processed_vec: Vec<i32> = original_data
        .iter()                        // 이터레이터 생성 (불변 참조 &i32 형태)
        .filter(|&&val| val % 2 != 0)  // 홀수만 추출 (참조의 참조 해제를 위해 && 사용)
        .map(|&val| val * 10)          // 각 요소에 10을 곱함
        .collect();                    // 최종 수집 연산 수행

    println!("  - 홀수 필터링 후 10배 곱하기 결과: {:?}", processed_vec); // [10, 30, 50, 70, 90]

    // 2. fold(축적/차감) 패턴
    // 요소들을 순회하며 누적 합(Sum)을 구합니다. fold는 초기값과 누적 연산 클로저를 입력받습니다.
    let sum_of_elements = original_data
        .iter()
        .fold(0, |accumulator, &current_val| accumulator + current_val);

    println!("  - fold를 이용한 1부터 10까지 누적합: {}", sum_of_elements); // 55

    // 3. zip(병합) 패턴
    // 서로 다른 크기나 형태의 두 시퀀스를 동일 인덱스로 매칭하여 튜플(Tuple) 형태로 가공합니다.
    let grades = vec!["A+", "B", "A0"];
    let scores = vec![98, 85, 92];

    let combined_report: Vec<(&str, i32)> = grades
        .into_iter()                  // 소유권을 이동하는 이터레이터
        .zip(scores.into_iter())      // 두 시퀀스 병합
        .collect();

    println!("  - zip을 이용한 성적-점수 쌍 구성: {:?}", combined_report); // [("A+", 98), ("B", 85), ("A0", 92)]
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