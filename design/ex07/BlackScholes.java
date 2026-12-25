/**
 * 블랙-숄즈 옵션 가격 계산기
 *
 * Black-Scholes PDE:
 *   ∂V/∂t + rS·∂V/∂S + (1/2)σ²S²·∂²V/∂S² - rV = 0
 *
 * 해석해(Closed-form solution):
 *   콜 옵션: C = S·N(d1) - K·e^(-rT)·N(d2)
 *   풋 옵션: P = K·e^(-rT)·N(-d2) - S·N(-d1)
 *
 *   d1 = [ln(S/K) + (r + σ²/2)·T] / (σ·√T)
 *   d2 = d1 - σ·√T
 */
public class BlackScholes {

    private static final boolean TRACE = true;

    private static void trace(String format, Object... args) {
        if (!TRACE) return;
        System.out.printf("[TRACE] " + format + "%n", args);
    }

    // ── 표준정규분포 CDF (Abramowitz & Stegun 근사, 오차 < 7.5e-8) ──
    private static double normalCDF(double x) {
        // 음수면 대칭성 이용
        if (x < 0) return 1.0 - normalCDF(-x);

        final double t = 1.0 / (1.0 + 0.2316419 * x);
        final double poly = t * (0.319381530
                + t * (-0.356563782
                + t * (1.781477937
                + t * (-1.821255978
                + t * 1.330274429))));

        // 표준정규 PDF: φ(x) = e^(-x²/2) / √(2π)
        final double pdf = Math.exp(-0.5 * x * x) / Math.sqrt(2.0 * Math.PI);
        double result = 1.0 - pdf * poly;
        trace("표준정규분포 CDF normalCDF(x=%.6f) => %.12f", x, result);
        return result;
    }

    /**
     * d1, d2 계산
     *
     * @param S 현재 주가
     * @param K 행사가격 (Strike)
     * @param r 무위험 이자율 (연율, 예: 0.05 = 5%)
     * @param sigma 변동성 σ (연율, 예: 0.20 = 20%)
     * @param T 만기까지 시간 (년, 예: 0.5 = 6개월)
     */
    private static double[] computeD(double S, double K, double r, double sigma, double T) {
        trace("d1/d2 계산 computeD: S=%.2f, K=%.2f, r=%.4f, sigma=%.4f, T=%.4f", S, K, r, sigma, T);
        double d1 = (Math.log(S / K) + (r + 0.5 * sigma * sigma) * T)
                  / (sigma * Math.sqrt(T));
        double d2 = d1 - sigma * Math.sqrt(T);
        trace("computeD 결과 => d1=%.6f, d2=%.6f", d1, d2);
        return new double[]{d1, d2};
    }

    /** 유럽형 콜 옵션 가격 */
    public static double callPrice(double S, double K, double r, double sigma, double T) {
        trace("콜 가격 계산 callPrice: S=%.2f, K=%.2f, r=%.4f, sigma=%.4f, T=%.4f", S, K, r, sigma, T);
        double[] d = computeD(S, K, r, sigma, T);
        double result = S * normalCDF(d[0]) - K * Math.exp(-r * T) * normalCDF(d[1]);
        trace("콜 가격 결과 => %.6f", result);
        return result;
    }

    /** 유럽형 풋 옵션 가격 */
    public static double putPrice(double S, double K, double r, double sigma, double T) {
        trace("풋 가격 계산 putPrice: S=%.2f, K=%.2f, r=%.4f, sigma=%.4f, T=%.4f", S, K, r, sigma, T);
        double[] d = computeD(S, K, r, sigma, T);
        double result = K * Math.exp(-r * T) * normalCDF(-d[1]) - S * normalCDF(-d[0]);
        trace("풋 가격 결과 => %.6f", result);
        return result;
    }

    // ── Greeks (민감도 지표) ──────────────────────────────────────────

    /** Delta: 주가 변화에 대한 옵션가격 민감도 ∂V/∂S */
    public static double callDelta(double S, double K, double r, double sigma, double T) {
        return normalCDF(computeD(S, K, r, sigma, T)[0]);
    }

    public static double putDelta(double S, double K, double r, double sigma, double T) {
        return callDelta(S, K, r, sigma, T) - 1.0;
    }

    /** Gamma: Delta의 변화율 ∂²V/∂S² */
    public static double gamma(double S, double K, double r, double sigma, double T) {
        double d1 = computeD(S, K, r, sigma, T)[0];
        double pdf = Math.exp(-0.5 * d1 * d1) / Math.sqrt(2.0 * Math.PI);
        return pdf / (S * sigma * Math.sqrt(T));
    }

    /** Theta: 시간 감소에 따른 옵션가격 변화 ∂V/∂t (1일 기준) */
    public static double callTheta(double S, double K, double r, double sigma, double T) {
        double[] d = computeD(S, K, r, sigma, T);
        double pdf = Math.exp(-0.5 * d[0] * d[0]) / Math.sqrt(2.0 * Math.PI);
        return (-(S * pdf * sigma) / (2.0 * Math.sqrt(T))
                - r * K * Math.exp(-r * T) * normalCDF(d[1])) / 365.0;
    }

    /** Vega: 변동성 변화에 대한 민감도 ∂V/∂σ (1% 기준) */
    public static double vega(double S, double K, double r, double sigma, double T) {
        double d1 = computeD(S, K, r, sigma, T)[0];
        double pdf = Math.exp(-0.5 * d1 * d1) / Math.sqrt(2.0 * Math.PI);
        return S * pdf * Math.sqrt(T) * 0.01; // 1% 변동성 변화당
    }

    /** Rho: 이자율 변화에 대한 민감도 ∂V/∂r (1% 기준) */
    public static double callRho(double S, double K, double r, double sigma, double T) {
        double d2 = computeD(S, K, r, sigma, T)[1];
        return K * T * Math.exp(-r * T) * normalCDF(d2) * 0.01;
    }

    // ── 검증: 풋-콜 패리티 확인 ──────────────────────────────────────
    // C - P = S - K·e^(-rT)
    public static boolean verifyPutCallParity(double S, double K, double r,
                                               double sigma, double T,
                                               double tolerance) {
        double lhs = callPrice(S, K, r, sigma, T) - putPrice(S, K, r, sigma, T);
        double rhs = S - K * Math.exp(-r * T);
        trace("풋-콜 패리티 검증 => lhs=%.6f rhs=%.6f diff=%.6f tolerance=%.6f",
                lhs, rhs, Math.abs(lhs - rhs), tolerance);
        return Math.abs(lhs - rhs) < tolerance;
    }

    // ── 메인: 삼성전자 옵션 예시 ─────────────────────────────────────
    public static void main(String[] args) {
        // 예시 파라미터 (삼성전자 스타일)
        double S     = 75000;  // 현재 주가 (원)
        double K     = 75000;  // 행사가격 (ATM)
        double r     = 0.035;  // 무위험 이자율 3.5% (한국 국채 기준)
        double sigma = 0.25;   // 내재 변동성 25%
        double T     = 0.25;   // 만기 3개월 (0.25년)

        System.out.println("=================================================");
        System.out.println("  블랙-숄즈 옵션 가격 계산기");
        System.out.println("=================================================");
        System.out.printf("  현재주가(S)  : %,8.0f 원%n", S);
        System.out.printf("  행사가격(K)  : %,8.0f 원%n", K);
        System.out.printf("  이자율(r)    : %8.1f %%%n", r * 100);
        System.out.printf("  변동성(σ)   : %8.1f %%%n", sigma * 100);
        System.out.printf("  만기(T)      : %8.2f 년 (%.0f개월)%n", T, T * 12);
        System.out.println("-------------------------------------------------");

        trace("메인 입력: S=%.2f, K=%.2f, r=%.4f, sigma=%.4f, T=%.4f", S, K, r, sigma, T);
        double call = callPrice(S, K, r, sigma, T);
        double put  = putPrice(S, K, r, sigma, T);

        System.out.printf("  콜 옵션 가격 : %,10.2f 원%n", call);
        System.out.printf("  풋 옵션 가격 : %,10.2f 원%n", put);
        System.out.println("-------------------------------------------------");
        System.out.println("  Greeks");
        System.out.printf("  Delta (콜)  : %10.4f%n", callDelta(S, K, r, sigma, T));
        System.out.printf("  Delta (풋)  : %10.4f%n", putDelta(S, K, r, sigma, T));
        System.out.printf("  Gamma       : %10.6f%n", gamma(S, K, r, sigma, T));
        System.out.printf("  Theta (콜)  : %10.2f 원/일%n", callTheta(S, K, r, sigma, T));
        System.out.printf("  Vega        : %10.2f 원/1%%%n", vega(S, K, r, sigma, T));
        System.out.printf("  Rho  (콜)   : %10.2f 원/1%%%n", callRho(S, K, r, sigma, T));
        System.out.println("-------------------------------------------------");
        System.out.printf("  풋-콜 패리티 검증: %s%n",
                verifyPutCallParity(S, K, r, sigma, T, 0.01) ? "✅ 통과" : "❌ 실패");
        System.out.println("=================================================");
    }
}