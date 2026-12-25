//! CLI에서 지원하는 옵션과 기본값을 사용자에게 출력합니다.

use crate::lottery::{DEFAULT_CSV_PATH, DEFAULT_MAX_CONSECUTIVE_FAILURES};
use crate::lstm;

pub(super) fn print_usage() {
    println!(
        "사용법: cargo run --release -- [옵션]\n\
         \n\
         [수집 옵션]\n\
           --out <경로>           저장/학습할 CSV 파일 경로 (기본값: {DEFAULT_CSV_PATH})\n\
           --start <회차>         수집 시작 회차 (기본값: 기존 CSV 최신 회차 + 1, 없으면 1)\n\
           --end <회차>           수집 종료 회차 (기본값: API 최신 회차)\n\
           --delay-min <초>       요청 간 최소 대기 시간 (기본값: 0.5)\n\
           --delay-max <초>       요청 간 최대 대기 시간 (기본값: 1.2)\n\
           --overwrite            이미 CSV에 있는 회차도 다시 조회해 덮어쓰기\n\
           --fill-gaps            1회차부터 종료 회차까지 중간 누락 회차도 모두 채우기\n\
           --max-failures <횟수>  연속 실패 시 안전 중단할 횟수 (기본값: {DEFAULT_MAX_CONSECUTIVE_FAILURES})\n\
           --skip-fetch           수집을 건너뛰고 기존 CSV로 바로 학습·예측 실행\n\
         \n\
         [LSTM 학습·예측 옵션]\n\
           --seq-len <N>          입력으로 사용할 연속 회차 수 (기본값: {})\n\
           --epochs <N>           최대 학습 에포크 수 (기본값: {})\n\
           --batch-size <N>       미니배치 크기 (기본값: {})\n\
           --patience <N>         EarlyStopping 대기 에포크 수 (기본값: {})\n\
           --val-ratio <F>        검증 데이터 비율 (0.0~0.5, 기본값: {})\n\
           --lr <F>               초기 학습률 (> 0.0, 기본값: {})\n\
           --dropout <F>          드롭아웃 비율 (0.0 이상 1.0 미만, 기본값: {})\n\
           --weight-decay <F>     AdamW 가중치 감쇠 (0.0~1.0, 기본값: {})\n\
           --grad-clip <F>        기울기 L2 norm 클리핑 한도 (0=끔, 기본값: {})\n\
           --lr-patience <N>      ReduceLROnPlateau 대기 에포크 수 (0=끔, 기본값: {})\n\
           --cv-folds <N>         워크-포워드 교차검증 fold 수 (0=끔, 2 이상 권장, 기본값: {})\n\
           --ma-window <N>        이동평균 베이스라인 창 크기 (기본값: {})\n\
           --temperature <F>      가중치 샘플링 온도 (> 0.0, 기본값: {})\n\
           --sets <N>             가중치 추천 세트 수 (기본값: {})\n\
           --seed <N>             재현 가능한 학습/추론 난수 시드\n\
           --rich-features        확장 통계 피처(94차원: gap/홀짝/고저/합계/보너스) 사용\n\
           --save-model <경로>    학습 완료된 최적 가중치 및 메타데이터 저장\n\
           --load-model <경로>    저장된 모델 가중치 불러오기 (추가 학습 또는 추론)\n\
           --predict-only         학습 없이 --load-model 가중치로 다음 회차만 추론\n\
           --skip-train           수집만 하고 LSTM 학습·예측은 건너뛰기\n\
           -h, --help             도움말 출력",
        lstm::DEFAULT_SEQ_LEN,
        lstm::DEFAULT_EPOCHS,
        lstm::DEFAULT_BATCH_SIZE,
        lstm::DEFAULT_PATIENCE,
        lstm::DEFAULT_VAL_RATIO,
        lstm::LEARNING_RATE,
        lstm::DROPOUT_RATE,
        lstm::DEFAULT_WEIGHT_DECAY,
        lstm::DEFAULT_GRAD_CLIP,
        lstm::DEFAULT_LR_PATIENCE,
        lstm::DEFAULT_CV_FOLDS,
        lstm::DEFAULT_MA_WINDOW,
        lstm::DEFAULT_TEMPERATURE,
        lstm::DEFAULT_RECOMMEND_SETS,
    );
}
