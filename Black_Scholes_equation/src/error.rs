/// # 블랙-숄즈 옵션 계산 오류 정의 모듈 (error.rs)
/// 
/// 이 모듈은 옵션 가격을 연산하기 전에 입력값의 타당성(Validation)을 검증할 때
/// 발생할 수 있는 주요 에러 조건들을 정의합니다.
#[derive(Debug)]
pub enum BsError {
    /// 만기(T)가 0 이하일 때 발생합니다.
    /// 이미 만기 시점을 지났거나 오늘이 만기 당일인 경우 분모가 0이 되어 수식이 발산할 수 있습니다.
    ExpiredOption,
    
    /// 변동성(σ)이 0 이하일 때 발생합니다.
    /// 변동성이 전혀 없거나 음수인 상황은 블랙-숄즈 기하 브라운 운동 가정에 부합하지 않으며,
    /// 수식 연산 중 0으로 나누기 오류가 발생할 수 있습니다.
    ZeroVolatility,
    
    /// 기초자산 가격(S) 또는 행사가격(K)이 0 이하일 때 발생합니다.
    /// 주가 및 행사가격은 자산 가치이므로 반드시 양수여야 합니다. ln(S/K) 연산을 처리하기 위해 0보다 커야 합니다.
    NonPositivePrice,
}

/// 에러 메시지를 사용자가 쉽게 읽을 수 있도록 디스플레이 트레이트(Display Trait)를 구현합니다.
impl std::fmt::Display for BsError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::ExpiredOption     => write!(f, "입력 오류: 만기(T)가 0 이하입니다. (이미 만료된 옵션이거나 만기 당일입니다.)"),
            Self::ZeroVolatility    => write!(f, "입력 오류: 내재 변동성(σ)이 0 이하입니다. (변동성은 반드시 양수여야 합니다.)"),
            Self::NonPositivePrice  => write!(f, "입력 오류: 현재 주가(S) 또는 행사가격(K)이 0 이하입니다. (양수 자산 가격 필요)"),
        }
    }
}

/// Rust 표준 라이브러리의 Error 트레이트 구현을 통해 표준 에러 생태계와 연동되도록 지원합니다.
impl std::error::Error for BsError {}
