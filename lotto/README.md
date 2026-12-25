# lotto

동행복권 로또 6/45 당첨 데이터를 누적 수집해 CSV로 저장한 뒤, 순수 Rust 기반 멀티 타임스텝 LSTM(BPTT) 모델로 다음 회차 당첨 번호를 학습·예측하는 CLI 프로그램입니다.

- TensorFlow / LibTorch / Python 의존성 없이 CPU 환경에서 동작합니다.
- 수집 → 학습 → 예측이 단일 실행 흐름으로 통합되어 있습니다.
- 기존 CSV 파일이 있으면 중복 없이 회차 오름차순으로 병합하고, 누락된 다음 회차부터 자동으로 이어서 수집합니다.

## 프로젝트 구조

```text
.
├── Cargo.toml
├── src/
│   ├── main.rs          # 프로그램 실행 흐름
│   ├── cli/
│   │   ├── mod.rs           # CLI 기능 공개 인터페이스
│   │   ├── config.rs        # 통합 CLI 설정과 기본값
│   │   ├── parse.rs         # 인자 순회와 공통 검증
│   │   ├── fetch_options.rs # 수집 옵션 파싱
│   │   ├── lstm_options.rs  # LSTM 옵션 파싱
│   │   └── help.rs          # 도움말 출력
│   ├── lottery/
│   │   ├── mod.rs       # 기능 공개 인터페이스
│   │   ├── api.rs       # 동행복권 API 요청과 응답 파싱
│   │   ├── csv.rs       # 기존 데이터 읽기와 원자적 저장
│   │   └── collect.rs   # 수집 범위 결정과 수집 흐름
│   └── lstm/
│       ├── mod.rs        # 학습·추론 파이프라인 조정
│       ├── data.rs       # CSV 전처리와 시계열 데이터셋 구성
│       ├── model.rs      # LSTM 순전파·역전파와 최적화
│       ├── model_io.rs   # 가중치 파일 저장·로드
│       ├── evaluation.rs # 평가 지표와 기준선
│       ├── training.rs   # 학습 루프와 워크포워드 CV
│       └── predict.rs    # 추천 번호 샘플링과 출력
└── lotto.csv            # 실행 시 생성/누적되는 로또 이력 CSV (기본 경로)
```

## 요구 사항

- Rust (Edition 2024 지원 최신 버전 권장)
- 시스템 OpenSSL 개발 라이브러리 (`reqwest` native-tls 빌드용)

## 빌드 및 확인

```bash
# 릴리스 빌드
cargo build --release

# 타입 및 빌드 확인
cargo check

# 도움말 출력
cargo run --release -- --help
```

## 실행 방법

명령은 저장소 루트에서 실행합니다. `cargo run` 뒤의 `--`는 Cargo 옵션과 프로그램 옵션을 구분합니다.

### 1. 도움말 및 기본 실행

```bash
# 도움말 출력
cargo run --release -- --help

# 최신 회차 수집 후 바로 학습·예측
cargo run --release
```

CSV가 없으면 1회부터 API 최신 회차까지 수집합니다. CSV가 있으면 저장된 가장 큰 회차 다음부터 이어서 수집한 뒤 학습하고 다음 회차 번호를 출력합니다. 전체 회차를 처음 받으면 기본 요청 간격만으로도 시간이 오래 걸릴 수 있습니다.

### 2. 데이터 수집

```bash
# 최신 회차까지 이어서 수집만
cargo run --release -- --skip-train

# 1회차부터 종료 회차까지 중간 누락 회차 모두 채우기
cargo run --release -- --fill-gaps --skip-train

# 별도 파일에 지정 구간만 수집 (양 끝 회차 포함)
cargo run --release -- --out ./sample.csv --start 1200 --end 1210 --skip-train

# 특정 구간의 기존 데이터를 다시 조회해 덮어쓰기
cargo run --release -- --start 1200 --end 1250 --overwrite --skip-train
```

- 기본 동작은 기존 회차를 건너뛰며, `--overwrite`를 줄 때만 다시 조회해 교체합니다.
- 학습 시에는 연속 회차 구간만 윈도우로 사용하므로 누락 회차가 많다면 먼저 `--fill-gaps`로 채우는 것을 권장합니다.

### 3. 빠른 테스트 실행 (일부 회차 + 짧은 학습)

```bash
cargo run --release -- --out ./sample.csv --start 1200 --end 1210 --seq-len 5 --epochs 20
```

`--seq-len`이 5이면 학습에는 최소 6개 연속 회차가 필요합니다.

### 4. 기존 CSV로 학습·예측

```bash
# 기본 설정으로 바로 학습·예측 (수집 생략)
cargo run --release -- --skip-fetch

# 주요 하이퍼파라미터 지정
cargo run --release -- --skip-fetch --out ./lotto.csv \
  --seq-len 5 --epochs 100 --batch-size 16 --patience 20 \
  --val-ratio 0.15 --lr 0.001 --dropout 0.2 --weight-decay 0.0001 \
  --grad-clip 1.0 --lr-patience 5 --seed 42
```

`--skip-fetch`를 사용할 때 지정한 CSV 파일이 있어야 합니다. 검증 번호 적중률은 TOP 6이 실제 당첨 번호 6개 중 맞힌 비율이며, 훈련 데이터(`y_train`) 기준 빈출 상위 4개 합계 부합률과 추천 세트의 실제 합계 일치율도 함께 표시합니다.

### 5. 모델 저장 · 추론 단독 실행 · 추가 학습

```bash
# 학습 완료된 최적 가중치 저장
cargo run --release -- --skip-fetch --seq-len 5 --seed 42 \
  --grad-clip 1.0 --lr-patience 5 --save-model ./model.bin

# 학습 없이 저장된 모델로 다음 회차 번호만 추론
cargo run --release -- --skip-fetch --load-model ./model.bin \
  --predict-only --seed 42 --sets 5 --temperature 1.0

# 저장된 모델에서 이어서 추가 학습 후 별도 저장
cargo run --release -- --skip-fetch --seq-len 5 --load-model ./model.bin \
  --lr 0.0005 --epochs 50 --save-model ./model_ft.bin
```

- `--predict-only`는 `--load-model`과 함께 사용해야 하며, 저장된 모델 메타데이터(`seq_len`, `rich_features`) 기준으로 자동 인코딩·추론합니다.
- `--predict-only`와 `--skip-train`은 동시에 사용할 수 없습니다.

### 6. 확장 피처 · 워크-포워드 교차검증 비교 실험

```bash
# 기본 피처(45차원) + 4-fold Expanding Window 교차검증
cargo run --release -- --skip-fetch --seq-len 5 --cv-folds 4 --ma-window 20 --seed 42

# 확장 통계 피처(94차원: gap·홀짝·고저·합계·보너스) + 교차검증 + 모델 저장
cargo run --release -- --skip-fetch --seq-len 5 --rich-features \
  --weight-decay 0.001 --cv-folds 4 --seed 42 --save-model ./model_rich.bin
```

교차검증 결과는 fold별 LSTM · 전체 출현 빈도 · 최근 `ma-window`회 이동평균 TOP 6 적중률과 최종 평균 ± 표준편차로 출력됩니다.

## CLI 옵션

### 수집 옵션

| 옵션 | 기본값 | 설명 |
| --- | --- | --- |
| `--out <경로>` | `lotto.csv` | 저장 및 학습에 사용할 CSV 파일 경로 |
| `--start <회차>` | 기존 CSV 최신 회차 + 1 (없으면 `1`) | 수집 시작 회차 |
| `--end <회차>` | API 최신 회차 | 수집 종료 회차 |
| `--delay-min <초>` | `0.5` | 요청 간 최소 대기 시간 |
| `--delay-max <초>` | `1.2` | 요청 간 최대 대기 시간 |
| `--overwrite` | 꺼짐 | 이미 CSV에 존재하는 회차도 다시 조회해 덮어쓰기 |
| `--fill-gaps` | 꺼짐 | 1회차부터 종료 회차까지 중간 누락 회차도 모두 채우기 |
| `--max-failures <횟수>` | `5` | 연속 실패 시 안전 중단할 횟수 |
| `--skip-fetch` | 꺼짐 | 수집을 건너뛰고 기존 CSV로 바로 학습·예측 실행 |

### LSTM 학습·예측 옵션

| 옵션 | 기본값 | 설명 |
| --- | --- | --- |
| `--seq-len <N>` | `1` | 입력으로 사용할 연속 회차 수 (타임스텝, 최소 `N + 1`회차 데이터 필요) |
| `--epochs <N>` | `100` | 최대 학습 에포크 수 |
| `--batch-size <N>` | `16` | 미니배치 크기 |
| `--patience <N>` | `20` | `val_loss` 개선 없을 시 EarlyStopping 대기 에포크 수 |
| `--val-ratio <F>` | `0.15` | 검증 데이터 비율 (`0.0` ~ `0.5`, 시계열 순서 보존 분할) |
| `--lr <F>` | `0.001` | 초기 학습률 (`> 0.0`) |
| `--dropout <F>` | `0.2` | 드롭아웃 비율 (`0.0` 이상 `1.0` 미만) |
| `--weight-decay <F>` | `0.0001` | AdamW 가중치 감쇠 (`0.0` ~ `1.0`) |
| `--grad-clip <F>` | `0.0` | 기울기 L2 norm 클리핑 한도 (`0`=끔) |
| `--lr-patience <N>` | `0` | ReduceLROnPlateau 대기 에포크 수 (`0`=끔) |
| `--cv-folds <N>` | `0` | Expanding Window 워크-포워드 교차검증 fold 수 (`0`=끔, `2` 이상) |
| `--ma-window <N>` | `20` | 이동평균 베이스라인 창 크기 |
| `--temperature <F>` | `1.0` | 가중치 비복원 샘플링 온도 (`> 0.0`) |
| `--sets <N>` | `5` | 가중치 추천 세트 수 |
| `--seed <N>` | 미지정 | 재현 가능한 난수 시드 |
| `--rich-features` | 꺼짐 | 확장 통계 피처(94차원: gap·홀짝·고저·합계·보너스) 사용 |
| `--save-model <경로>` | 미지정 | 최적 가중치·메타데이터 바이너리 저장 |
| `--load-model <경로>` | 미지정 | 저장된 모델 가중치 불러오기 |
| `--predict-only` | 꺼짐 | 학습 없이 `--load-model`로 다음 회차만 추론 |
| `--skip-train` | 꺼짐 | 수집만 하고 LSTM 학습·예측을 건너뛰기 |
| `-h`, `--help` | - | 도움말 출력 |

## 출력 결과

1. **CSV 데이터 (`lotto.csv`)**: UTF-8, 회차 오름차순 정렬, 중복 제거
   - 컬럼: `회차,1등번호,2등번호,3등번호,4등번호,5등번호,6등번호,보너스,1등당첨금액,2등당첨금액,3등당첨금액,4등당첨금액,5등당첨금액`
   - 10건 수집마다 및 종료 시 `.tmp` 임시 파일에 쓴 뒤 `sync_all` 후 원자적으로 교체 저장합니다.
2. **모델 파일 (`--save-model <경로>`)**: 매직 헤더(`LOTTO_LSTM_V1`) + 메타데이터 + 리틀엔디언 `f32` 가중치 바이너리 (원자적 저장).
3. **검증 성능 및 비교 기준**:
   - 균등 무작위, 인과적 전체 출현 빈도, 최근 `--ma-window`회 이동평균 베이스라인
   - TOP 6 평균 적중 개수·적중률·합계 정확도·훈련 빈출 상위 4개 합계 부합률
   - 가중치 기반 추천 `--sets`세트의 평균 적중 개수·실제 합계 일치율·빈출 합계 부합률
   - `--cv-folds >= 2` 지정 시 Expanding Window 교차검증 평균 ± 표준편차
4. **콘솔 예측 결과**:
   - 최신 회차 실제 당첨 번호·합계 및 참고 빈출 합계(상위 4개)
   - 다음 회차 가중치 확률 기반 비복원 추천 번호 `--sets`세트 (`--temperature` 적용)
   - 모델 예측 확률 상위 **TOP 6** 번호와 합계

## 참고 사항

- 동행복권 서버가 짧은 시간 반복 요청을 차단(`errorPage`)할 경우 지수 백오프로 최대 4회 재시도하며, 연속 `--max-failures`회 실패하면 지금까지 수집한 데이터를 안전하게 저장하고 중단합니다. 이후 같은 명령을 다시 실행하면 누락 회차부터 이어서 수집합니다.
- 이미 최신 회차까지 모두 저장되어 있거나 중단 시점에 `seq_len + 1`개 이상의 회차가 확보되어 있으면 바로 LSTM 학습·예측을 진행합니다.
- 본 프로그램의 예측 결과는 학습 예제 및 참고용이며 당첨을 보장하지 않습니다.
